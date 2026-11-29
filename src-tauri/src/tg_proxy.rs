//! Telegram-only MTProto/WSS bridge, backed by tg-ws-proxy-rs (MIT).
//! A dedicated runtime ensures stopping also aborts upstream connection tasks.
use serde::Serialize;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use std::thread::{self, JoinHandle};
use tauri::{AppHandle, Emitter, State};
use tg_ws_proxy_rs::{config::Config, pool::WsPool, proxy, runtime::Runtime, server};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tracing::instrument::WithSubscriber;
use tokio::sync::oneshot;

#[derive(Clone, Serialize)]
pub struct TgProxyStatus {
    pub active: bool,
    pub host: String,
    pub port: Option<u16>,
    pub secret: Option<String>,
    pub link: Option<String>,
}
struct Running {
    stop: Option<oneshot::Sender<()>>,
    thread: JoinHandle<()>,
    status: TgProxyStatus,
}
#[derive(Default)]
pub struct TgProxyState(Mutex<Option<Running>>);
fn stopped() -> TgProxyStatus {
    TgProxyStatus { active: false, host: "127.0.0.1".into(), port: None, secret: None, link: None }
}
fn status(guard: &Option<Running>) -> TgProxyStatus {
    guard.as_ref().filter(|r| !r.thread.is_finished()).map(|r| r.status.clone()).unwrap_or_else(stopped)
}

#[tauri::command]
pub fn get_tg_proxy_status(state: State<'_, TgProxyState>) -> TgProxyStatus {
    status(&state.0.lock().unwrap_or_else(|e| e.into_inner()))
}

#[tauri::command]
pub fn start_tg_proxy(app: AppHandle, state: State<'_, TgProxyState>, port: Option<u16>) -> Result<TgProxyStatus, String> {
    let mut guard = state.0.lock().map_err(|e| e.to_string())?;
    if guard.as_ref().is_some_and(|r| !r.thread.is_finished()) { return Ok(status(&guard)); }
    if let Some(old) = guard.take() { let _ = old.thread.join(); }
    let port = port.unwrap_or(1443);
    // CLI args are fixed, never supplied by the frontend. Force security-relevant
    // fields after parsing because the upstream parser also reads TG_* env vars.
    // A fresh, OS-random 128-bit key per start; the library derives the dd link.
    let secret: [u8; 16] = rand::random();
    let secret_hex: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
    let mut config = Config::try_from_cli_line(&format!("--host 127.0.0.1 --port {port} --secret dd{secret_hex} --no-outbound-proxy"))?;
    config.host = Some("127.0.0.1".into());
    config.port = port;
    config.skip_tls_verify = false;
    config.no_outbound_proxy = true;
    config.outbound_proxy = None;
    config.default_domains = false;
    config.check = false;
    config.check_listener = false;
    // No user-controlled domains, proxies, or DC overrides.
    config.cf_domains.clear();
    config.cf_worker_domains.clear();
    config.mtproto_proxies.clear();
    // Keep the library's direct WS defaults; clearing these would disable WS
    // routing and cause every DC to go directly to TCP fallback.
    config.dc_ip = vec![(2, "149.154.167.220".into()), (4, "149.154.167.220".into())];
    config.pinned_upstreams.clear();
    config.pinned_media_upstreams.clear();
    config.fronting_domain = None;
    // Connect on demand so every WS attempt belongs to a traced client task.
    config.pool_size = 0;
    config.link_ip = Some("127.0.0.1".into());
    let link_secret = config.link_secret();
    let (stop_tx, stop_rx) = oneshot::channel::<()>();
    let (ready_tx, ready_rx) = mpsc::sync_channel(1);
    let thread = thread::Builder::new().name("telegram-proxy".into()).spawn(move || {
        let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
            Ok(rt) => rt,
            Err(e) => { let _ = ready_tx.send(Err(e.to_string())); return; }
        };
        let dispatch = crate::tg_logging::dispatch(app.clone());
        let _guard = tracing::dispatcher::set_default(&dispatch);
        let task_dispatch = dispatch.clone();
        let result: Result<(), String> = runtime.block_on(async {
            server::install_crypto_provider();
            let listener = TcpListener::bind(("127.0.0.1", port)).await.map_err(|e| format!("Не удалось открыть 127.0.0.1:{port}: {e}"))?;
            let actual_port = listener.local_addr().map_err(|e| e.to_string())?.port();
            let link = format!("tg://proxy?server=127.0.0.1&port={actual_port}&secret={link_secret}");
            let s = TgProxyStatus { active: true, host: "127.0.0.1".into(), port: Some(actual_port), secret: Some(link_secret), link: Some(link) };
            let outbound = config.outbound_connector()?;
            let upstream_runtime = Arc::new(Runtime::new(outbound));
            let pool = Arc::new(WsPool::with_runtime(config.pool_size, Duration::from_secs(config.pool_max_age), upstream_runtime.clone()));
            let config = Arc::new(config);
            let limit = Arc::new(Semaphore::new(config.max_connections.unwrap_or(128).clamp(1, 512)));
            let _ = ready_tx.send(Ok(s.clone()));
            let _ = app.emit("terminal-log", serde_json::json!({"message": format!("Telegram MTProto WS-прокси слушает 127.0.0.1:{actual_port}"), "level": "ok"}));
            let _ = app.emit("tg-proxy-status", s);
            tokio::pin!(stop_rx);
            loop {
                let permit = tokio::select! {
                    _ = &mut stop_rx => break,
                    permit = limit.clone().acquire_owned() => permit.map_err(|e| e.to_string())?,
                };
                tokio::select! {
                    _ = &mut stop_rx => break,
                    result = listener.accept() => {
                        match result {
                            Ok((stream, peer)) => {
                                let _ = app.emit("terminal-log", serde_json::json!({"message": format!("Telegram: входящее TCP-подключение {peer} → 127.0.0.1:{actual_port}"), "level": "info"}));
                                let (cfg, pool, runtime) = (config.clone(), pool.clone(), upstream_runtime.clone());
                                let dispatch = task_dispatch.clone();
                                tokio::spawn(async move {
                                    let _permit = permit;
                                    proxy::handle_client_with_runtime(stream, peer, cfg, pool, runtime).await;
                                }.with_subscriber(dispatch));
                            }
                            Err(e) => {
                                let _ = app.emit("terminal-log", serde_json::json!({"message": format!("Ошибка приёма Telegram TCP: {e}"), "level": "warn"}));
                                tokio::time::sleep(Duration::from_millis(100)).await;
                            }
                        }
                    }
                }
            }
            Ok(())
        });
        // All connection tasks are stopped by dropping this dedicated runtime.
        drop(runtime);
        let message = result.err().map(|e| e.to_string());
        if let Some(ref error) = message { let _ = ready_tx.try_send(Err(error.clone())); }
        let _ = app.emit("tg-proxy-status", stopped());
        if let Some(error) = message { let _ = app.emit("terminal-log", serde_json::json!({"message": format!("Ошибка Telegram-прокси: {error}"), "level": "warn"})); let _ = app.emit("tg-proxy-error", error); }
        else { let _ = app.emit("terminal-log", serde_json::json!({"message":"Telegram-прокси остановлен", "level":"info"})); }
    }).map_err(|e| e.to_string())?;
    match ready_rx.recv() {
        Ok(Ok(s)) => { *guard = Some(Running { stop: Some(stop_tx), thread, status: s.clone() }); Ok(s) }
        Ok(Err(e)) => { let _ = thread.join(); Err(e) }
        Err(_) => { let _ = thread.join(); Err("Telegram proxy stopped before binding".into()) }
    }
}

pub fn shutdown(state: &TgProxyState) {
    let mut guard = state.0.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(mut running) = guard.take() {
        if let Some(stop) = running.stop.take() { let _ = stop.send(()); }
        let _ = running.thread.join();
    }
}
#[tauri::command]
pub fn stop_tg_proxy(state: State<'_, TgProxyState>) -> TgProxyStatus {
    shutdown(&state);
    stopped()
}
#[cfg(test)]
mod tests {
    use tg_ws_proxy_rs::{config::Config, crypto::{generate_client_handshake, parse_handshake, ProtoTag}};

    #[test]
    fn generated_dd_secret_is_accepted_by_proxy_handshake() {
        let key: [u8; 16] = rand::random();
        let hex: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
        let config = Config::try_from_cli_line(&format!("--secret dd{hex}")).unwrap();
        assert_eq!(config.link_secret(), format!("dd{hex}"));
        assert_eq!(config.secret_bytes(), key);
        let (handshake, _, _) = generate_client_handshake(&key, 2, ProtoTag::PaddedIntermediate);
        let decoded = parse_handshake(&handshake, &config.secret_bytes()).expect("server must accept its own secret");
        assert_eq!(decoded.dc_id, 2);
    }
}

#[tauri::command]
pub fn open_tg_proxy_link(state: State<'_, TgProxyState>) -> Result<(), String> {
    let guard = state.0.lock().map_err(|e| e.to_string())?;
    let s = status(&guard);
    let link = s.link.ok_or("Telegram proxy is not running")?;
    open::that(link).map_err(|e| e.to_string())
}
