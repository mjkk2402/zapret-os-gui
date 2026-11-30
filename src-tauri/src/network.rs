//! Windows maintenance and connectivity commands. Register these commands in lib.rs.
use crate::zapret::{self, ZapretState};
use serde::Serialize;
use std::{
    fs,
    io::Read,
    net::{IpAddr, ToSocketAddrs, TcpStream},
    path::{Component, Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, State};

const IPSET_URL: &str = "https://raw.githubusercontent.com/Flowseal/zapret-discord-youtube/refs/heads/main/.service/ipset-service.txt";
const MAX_IPSET_SIZE: u64 = 16 * 1024 * 1024;
const SERVICE: &str = "zapret";

#[tauri::command]
pub fn ping_host(host: String) -> Result<u64, String> {
    let addr = if host.contains(':') { host } else { format!("{host}:443") };
    let start = Instant::now();
    TcpStream::connect_timeout(&addr.to_socket_addrs().map_err(|e| e.to_string())?.next().ok_or("Хост не найден")?, Duration::from_secs(2)).map_err(|e| e.to_string())?;
    Ok(start.elapsed().as_millis() as u64)
}

pub fn start_ping_monitor(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
        match ping_host("1.1.1.1".into()) { Ok(ms) => { let _ = app.emit("ping-update", ms); }, Err(_) => { let _ = app.emit("ping-update", serde_json::Value::Null); } }
    });
}

#[derive(Serialize)]
pub struct PingResult {
    pub target: String,
    pub url: String,
    pub reachable: bool,
    pub latency_ms: Option<u64>,
    pub status: Option<u16>,
    pub error: Option<String>,
}
#[derive(Serialize)]
pub struct ServiceStatus {
    pub installed: bool,
    pub state: String,
}

fn log(app: &AppHandle, message: impl Into<String>, level: &str) {
    let _ = app.emit(
        "terminal-log",
        serde_json::json!({"message": message.into(), "level": level}),
    );
}
fn client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::limited(5))
        .user_agent("ZapretControl/0.1")
        .build()
        .map_err(|e| e.to_string())
}

#[derive(Serialize)]
pub struct DiagnoseResult {
    pub host: String,
    pub port: u16,
    pub dns_ok: bool,
    pub dns_error: Option<String>,
    pub tcp_ok: bool,
    pub tcp_error: Option<String>,
    pub tls_ok: bool,
    pub tls_error: Option<String>,
    pub verdict: String,
}

fn valid_host(host: &str) -> bool {
    !host.is_empty() && host.len() <= 253 && !host.contains(|c: char| c.is_whitespace() || r"/\@:?#%".contains(c))
        && host.split('.').all(|part| !part.is_empty() && part.len() <= 63 && !part.starts_with('-') && !part.ends_with('-'))
}

/// Runs the complete chain off the UI thread. TCP tries every resolved address within one 5s budget.
#[tauri::command]
pub async fn diagnose_chain(host: String, port: u16) -> Result<DiagnoseResult, String> {
    if !valid_host(&host) { return Err("Некорректное имя узла: URL и управляющие символы запрещены".into()); }
    if port == 0 { return Err("Порт должен быть от 1 до 65535".into()); }
    tauri::async_runtime::spawn_blocking(move || {
        let budget = Duration::from_secs(5);
        let addresses: Vec<_> = match (host.as_str(), port).to_socket_addrs() {
            Ok(addrs) => addrs.collect(),
            Err(e) => return Ok(DiagnoseResult { host, port, dns_ok: false, dns_error: Some(e.to_string()), tcp_ok: false, tcp_error: Some("Пропущено: DNS не пройден".into()), tls_ok: false, tls_error: Some("Пропущено: DNS не пройден".into()), verdict: "Вероятна проблема DNS; TCP и TLS не проверялись.".into() }),
        };
        if addresses.is_empty() { return Ok(DiagnoseResult { host, port, dns_ok: false, dns_error: Some("DNS не вернул адресов".into()), tcp_ok: false, tcp_error: Some("Пропущено: DNS не вернул адресов".into()), tls_ok: false, tls_error: Some("Пропущено: DNS не вернул адресов".into()), verdict: "Вероятна проблема DNS; TCP и TLS не проверялись.".into() }); }
        let started = Instant::now();
        let mut tcp_error = None; let mut tcp_ok = false;
        for address in addresses { let remaining = budget.saturating_sub(started.elapsed()); if remaining.is_zero() { tcp_error=Some("Истёк общий таймаут 5 секунд".into()); break; } match TcpStream::connect_timeout(&address, remaining) { Ok(_) => { tcp_ok=true; break; }, Err(e) => tcp_error=Some(format!("{address}: {e}")) } }
        if !tcp_ok { let error=tcp_error.unwrap_or_else(|| "TCP не установлено".into()); return Ok(DiagnoseResult { host, port, dns_ok: true, dns_error: None, tcp_ok: false, tcp_error: Some(error), tls_ok: false, tls_error: Some("Пропущено: TCP не пройден".into()), verdict: "Вероятна проблема TCP/маршрута; TLS не проверялся.".into() }); }
        let tls = reqwest::blocking::Client::builder().no_proxy().timeout(Duration::from_secs(12)).redirect(reqwest::redirect::Policy::none()).user_agent("ZapretControl/0.1").build().and_then(|client| client.get(format!("https://{host}:{port}/")).send());
        match tls { Ok(response) => Ok(DiagnoseResult { host, port, dns_ok: true, dns_error: None, tcp_ok: true, tcp_error: None, tls_ok: true, tls_error: None, verdict: format!("Цепочка DNS → TCP → TLS прошла; HTTP {} получен без follow redirect.", response.status()) }), Err(e) => Ok(DiagnoseResult { host, port, dns_ok: true, dns_error: None, tcp_ok: true, tcp_error: None, tls_ok: false, tls_error: Some(e.to_string()), verdict: "DNS и TCP успешны; ошибка TLS/HTTP не доказывает блокировку.".into() }) }
    }).await.map_err(|e| e.to_string())?
}

/// HTTPS handshake and HTTP response time, not ICMP. An HTTP error is not success.
#[tauri::command]
pub async fn measure_ping() -> Result<Vec<PingResult>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let client = client()?;
        Ok([
            ("Discord", "https://discord.com/"),
            ("YouTube", "https://www.youtube.com/"),
        ]
        .into_iter()
        .map(|(name, url)| {
            let start = Instant::now();
            match client.get(url).send() {
                Ok(response) => PingResult {
                    target: name.into(),
                    url: url.into(),
                    reachable: response.status().is_success(),
                    latency_ms: Some(start.elapsed().as_millis().min(u64::MAX as u128) as u64),
                    status: Some(response.status().as_u16()),
                    error: None,
                },
                Err(e) => PingResult {
                    target: name.into(),
                    url: url.into(),
                    reachable: false,
                    latency_ms: None,
                    status: None,
                    error: Some(e.to_string()),
                },
            }
        })
        .collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

fn valid_ipset(text: &str) -> bool {
    let mut count = 0usize;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (ip, prefix) = match line.split_once('/') {
            Some((ip, p)) => (ip, Some(p)),
            None => (line, None),
        };
        let ip: IpAddr = match ip.parse() {
            Ok(ip) => ip,
            Err(_) => return false,
        };
        if let Some(p) = prefix {
            if p.parse::<u8>()
                .ok()
                .filter(|n| *n <= if ip.is_ipv4() { 32 } else { 128 })
                .is_none()
            {
                return false;
            }
        }
        count += 1;
    }
    count > 0
}

/// Downloads the same source used by Flowseal service.bat; rejects empty/invalid lists.
#[tauri::command]
pub async fn update_ipset(app: AppHandle) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || {
        use tauri::Manager;
        let state = app.state::<ZapretState>();
        let _operation = state.operation.try_lock().map_err(|_| "Другая операция ядра уже выполняется".to_string())?;
        let response = client()?
            .get(IPSET_URL)
            .send()
            .map_err(|e| format!("Ошибка загрузки ipset: {e}"))?
            .error_for_status()
            .map_err(|e| e.to_string())?;
        if response.content_length().unwrap_or(0) > MAX_IPSET_SIZE {
            return Err("Слишком большой ipset".into());
        }
        let mut bytes = Vec::new();
        response
            .take(MAX_IPSET_SIZE + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_IPSET_SIZE {
            return Err("Слишком большой ipset".into());
        }
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| "Список ipset не является UTF-8".to_string())?;
        if !valid_ipset(text) {
            return Err(
                "Источник вернул пустой или некорректный список IP/CIDR; прежний файл сохранён"
                    .into(),
            );
        }
        let count = text
            .lines()
            .filter(|s| !s.trim().is_empty() && !s.trim().starts_with('#'))
            .count();
        let dir = crate::commands::core_path(&app).join("lists");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let dest = dir.join("ipset-all.txt");
        let temp = dir.join("ipset-all.txt.download");
        let backup = dir.join("ipset-all.txt.backup");
        fs::write(&temp, &bytes).map_err(|e| e.to_string())?;
        // A backup may contain the user's original list while dest contains a none/any
        // sentinel. Never rotate or overwrite that backup during a refresh.
        if !backup.exists() && dest.exists() {
            let current = fs::read_to_string(&dest).unwrap_or_default();
            let sentinel = current
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .collect::<Vec<_>>();
            let is_sentinel = sentinel.len() == 1
                && (sentinel[0] == "0.0.0.0/0" || sentinel[0] == "203.0.113.113/32");
            if !is_sentinel {
                fs::copy(&dest, &backup)
                    .map_err(|e| format!("Не удалось сохранить резервную копию ipset: {e}"))?;
            }
        }
        crate::zapret::atomic_write(&dest, &bytes)?;
        let _ = fs::remove_file(&temp);
        log(
            &app,
            format!("Обновлён ipset-all.txt: {count} записей"),
            "ok",
        );
        Ok(count)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(windows)]
fn run(program: &str, args: &[&str]) -> Result<std::process::Output, String> {
    use std::os::windows::process::CommandExt;
    Command::new(program)
        .args(args)
        .creation_flags(0x08000000)
        .output()
        .map_err(|e| format!("{program}: {e}"))
}
#[cfg(not(windows))]
fn run(_program: &str, _args: &[&str]) -> Result<std::process::Output, String> {
    Err("Команда поддерживается только в Windows".into())
}
fn decode_output(bytes: &[u8]) -> String {
    encoding_rs::WINDOWS_1251.decode(bytes).0.into_owned()
}

fn command_error(program: &str, output: &std::process::Output) -> String {
    format!(
        "{program} завершился с кодом {:?}: {} {}",
        output.status.code(),
        decode_output(&output.stdout).trim(),
        decode_output(&output.stderr).trim()
    )
}

fn checked(program: &str, args: &[&str]) -> Result<(), String> {
    let output = run(program, args)?;
    if output.status.success() { Ok(()) } else { Err(command_error(program, &output)) }
}

#[tauri::command]
pub fn flush_dns(app: AppHandle) -> Result<(), String> {
    checked("ipconfig.exe", &["/flushdns"])?;
    log(&app, "Кэш DNS очищен", "ok");
    Ok(())
}

fn is_safe_directory(meta: &fs::Metadata) -> bool {
    if !meta.is_dir() || meta.file_type().is_symlink() { return false; }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Includes directory junctions and other reparse points, not only symlinks.
        if meta.file_attributes() & 0x400 != 0 { return false; }
    }
    true
}

/// Removes only known cache directories under Discord installations in APPDATA.
#[tauri::command]
pub fn clear_discord_cache(app: AppHandle) -> Result<usize, String> {
    if !cfg!(windows) {
        return Err("Команда поддерживается только в Windows".into());
    }
    let appdata = std::env::var_os("APPDATA").ok_or_else(|| "APPDATA не задан".to_string())?;
    let mut removed = 0;
    let mut warnings = Vec::new();
    for variant in [
        "discord",
        "discordcanary",
        "discordptb",
        "discorddevelopment",
    ] {
        let base = PathBuf::from(&appdata).join(variant);
        // Never follow junctions/symlinks at the installation or cache directory boundary.
        match fs::symlink_metadata(&base) {
            Ok(meta) if is_safe_directory(&meta) => {}
            Ok(_) => { warnings.push(format!("Небезопасный путь: {}", base.display())); continue; }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => { warnings.push(format!("{}: {e}", base.display())); continue; }
        }
        for name in ["Cache", "Code Cache", "GPUCache"] {
            let path = base.join(name);
            match fs::symlink_metadata(&path) {
                Ok(meta) if is_safe_directory(&meta) => {
                    match fs::remove_dir_all(&path) {
                        Ok(()) => removed += 1,
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                        Err(e) => warnings.push(format!("{}: {e}", path.display())),
                    }
                }
                Ok(_) => warnings.push(format!("Небезопасный путь к кэшу: {}", path.display())),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => warnings.push(format!("{}: {e}", path.display())),
            }
        }
    }
    for warning in &warnings {
        log(&app, format!("Кэш Discord пропущен: {warning}. Закройте Discord и повторите."), "warn");
    }
    if removed == 0 && !warnings.is_empty() {
        return Err(format!("Не удалось очистить кэш Discord: {}", warnings.join("; ")));
    }
    log(
        &app,
        format!("Удалено каталогов кэша Discord: {removed}"),
        "ok",
    );
    Ok(removed)
}

// Windows command line quoting, including trailing backslashes and embedded quotes.
fn quote_arg(value: &str) -> String {
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in value.chars() {
        if c == '\\' {
            slashes += 1;
        } else if c == '"' {
            out.push_str(&"\\".repeat(slashes * 2 + 1));
            out.push('"');
            slashes = 0;
        } else {
            out.push_str(&"\\".repeat(slashes));
            slashes = 0;
            out.push(c);
        }
    }
    out.push_str(&"\\".repeat(slashes * 2));
    out.push('"');
    out
}

#[tauri::command]
pub fn get_service_status() -> Result<ServiceStatus, String> {
    let output = run("sc.exe", &["query", SERVICE])?;
    if !output.status.success() {
        // sc returns 1060 when the service does not exist. Other errors must not be hidden.
        if output.status.code() == Some(1060) {
            return Ok(ServiceStatus {
                installed: false,
                state: "not_installed".into(),
            });
        }
        return Err(command_error("sc query", &output));
    }
    let text = decode_output(&output.stdout);
    // State numbers are invariant across localized Windows installations.
    let state = text
        .lines()
        .find_map(|line| {
            let (_, rhs) = line.split_once(':')?;
            let n = rhs.split_whitespace().next()?;
            match n {
                "1" => Some("stopped"),
                "2" => Some("start_pending"),
                "3" => Some("stop_pending"),
                "4" => Some("running"),
                "5" => Some("continue_pending"),
                "6" => Some("pause_pending"),
                "7" => Some("paused"),
                _ => None,
            }
        })
        .unwrap_or("unknown");
    Ok(ServiceStatus {
        installed: true,
        state: state.into(),
    })
}

#[tauri::command]
pub fn install_service(
    app: AppHandle,
    state: State<'_, ZapretState>,
    strategy: String,
) -> Result<(), String> {
    let _operation = state.operation.try_lock().map_err(|_| "Другая операция ядра уже выполняется".to_string())?;
    let path = Path::new(&strategy);
    if path.components().count() != 1
        || !matches!(path.components().next(), Some(Component::Normal(_)))
        || !strategy.to_ascii_lowercase().ends_with(".bat")
    {
        return Err("Стратегия должна быть именем BAT-файла в корне ядра".into());
    }
    let root = crate::commands::core_path(&app);
    let lists = root.join("lists");
    zapret::ensure_user_lists(&lists)?;
    if !lists.join("ipset-all.txt").exists() { zapret::create_missing_list(&lists.join("ipset-all.txt"), true)?; }
    let file = root.join(path);
    let mode = zapret::filters(&root, &state);
    let args = zapret::parse_strategy_args(&file, &root, &mode.game_filter, &mode.ipset_filter)?;
    zapret::ensure_argument_lists(&lists, &args)?;
    if args.is_empty() || args.iter().any(|a| a.contains('%') || a == "^") {
        return Err("Не удалось безопасно разобрать аргументы стратегии".into());
    }
    let exe = root.join("bin").join("winws.exe");
    if !exe.is_file() {
        return Err(format!("winws.exe не найден: {}", exe.display()));
    }
    let command_line = std::iter::once(quote_arg(&exe.to_string_lossy()))
        .chain(args.iter().map(|a| quote_arg(a)))
        .collect::<Vec<_>>()
        .join(" ");
    let create_args = ["create", SERVICE, "binPath=", &command_line, "DisplayName=", "zapret", "start=", "auto"];
    let output = run("sc.exe", &create_args)?;
    if !output.status.success() {
        if output.status.code() != Some(1073) {
            return Err(command_error("sc create", &output));
        }
        // Updating the existing definition avoids the destructive delete/create gap.
        // Stop first so the new strategy will be used on the next service start.
        stop_service_and_wait()?;
        checked("sc.exe", &["config", SERVICE, "binPath=", &command_line, "DisplayName=", "zapret", "start=", "auto"])?;
        log(&app, "Существующая служба остановлена и перенастроена", "ok");
    }
    log(
        &app,
        format!("Служба zapret установлена со стратегией {strategy}"),
        "ok",
    );
    Ok(())
}

pub(crate) fn stop_service_and_wait() -> Result<(), String> {
    let status = get_service_status()?;
    if !status.installed {
        return Err("Служба zapret не установлена".into());
    }
    if status.state != "stopped" && status.state != "stop_pending" {
        checked("sc.exe", &["stop", SERVICE])?;
    }
    // SCM may take time to terminate the process; never delete before it has stopped.
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let status = get_service_status()?;
        if !status.installed {
            return Err("Служба исчезла во время остановки".into());
        }
        if status.state == "stopped" {
            break;
        }
        if Instant::now() >= deadline {
            return Err("Служба не остановилась за 15 секунд; удаление не выполнено".into());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Ok(())
}

#[tauri::command]
pub fn delete_service(app: AppHandle, state: State<'_, ZapretState>) -> Result<(), String> {
    let _operation = state.operation.try_lock().map_err(|_| "Другая операция ядра уже выполняется".to_string())?;
    stop_service_and_wait()?;
    checked("sc.exe", &["delete", SERVICE])?;
    log(
        &app,
        "Служба zapret остановлена и помечена для удаления",
        "ok",
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ipset_validation() {
        assert!(valid_ipset("1.2.3.4/24\n2001:db8::/32\n"));
        assert!(!valid_ipset("<html>bad</html>"));
        assert!(!valid_ipset("1.2.3.4/33"));
        assert!(!valid_ipset("# empty\n"));
    }
    #[test]
    fn cp866_output_decoding() {
        assert_eq!(decode_output(&[0x8e, 0xe8, 0xa8, 0xa1, 0xaa, 0xa0]), "Ошибка");
    }
    #[test]
    fn windows_quoting() {
        assert_eq!(quote_arg("a b"), "\"a b\"");
        assert_eq!(quote_arg("C:\\foo\\"), "\"C:\\foo\\\\\"");
    }
}
