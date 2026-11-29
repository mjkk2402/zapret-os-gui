//! Sequential, bounded strategy probing. Register `auto_select_strategy` in lib.rs.
use crate::{
    commands, github,
    zapret::{self, ZapretState},
};
use serde::Serialize;
use std::{
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager};

const MAX_STRATEGIES: usize = 20;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const STARTUP_DELAY: Duration = Duration::from_secs(1);
const TARGETS: [(&str, &str); 2] = [
    ("Discord", "https://discord.com/"),
    ("YouTube", "https://www.youtube.com/"),
];

#[derive(Debug, Serialize)]
pub struct AutoSelectResult {
    pub strategy: Option<String>,
    pub pid: Option<u32>,
    pub tested: usize,
    pub available: usize,
    pub truncated: bool,
}

fn log(app: &AppHandle, message: impl Into<String>, level: &str) {
    let _ = app.emit(
        "terminal-log",
        serde_json::json!({"message": message.into(), "level": level}),
    );
}

// Own each test process until it is either reaped or transferred to ZapretState.
struct TestChild(Option<Child>);
impl Drop for TestChild {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            if matches!(child.try_wait(), Ok(None) | Err(_)) {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
    }
}

fn run(app: AppHandle) -> Result<AutoSelectResult, String> {
    let state = app.state::<ZapretState>();
    // Shared with start/stop: never replace an existing process or race another operation.
    let _operation = state
        .operation
        .try_lock()
        .map_err(|_| "Управление процессом уже занято".to_string())?;
    {
        let mut guard = state
            .child
            .lock()
            .map_err(|_| "Ошибка состояния процесса".to_string())?;
        if let Some(child) = guard.as_mut() {
            if child.try_wait().map_err(|e| e.to_string())?.is_none() {
                return Err("Остановите активный процесс перед автоподбором".into());
            }
            guard.take();
        }
    }
    *state.watchdog_spec.lock().map_err(|_| "Ошибка состояния watchdog".to_string())? = None;
    let root = commands::core_path(&app);
    let lists = root.join("lists");
    zapret::ensure_user_lists(&lists)?;
    if !lists.join("ipset-all.txt").exists() { zapret::create_missing_list(&lists.join("ipset-all.txt"), true)?; }
    let mode = zapret::filters(&root, &state);
    let strategies = github::list_bat_files(&root)?;
    let available = strategies.len();
    if available == 0 {
        return Err("Стратегии не найдены".into());
    }
    let bin_dir = zapret::ensure_bin_dependencies(&root)?;
    let exe = bin_dir.join("winws.exe");
    let client = reqwest::blocking::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .connect_timeout(REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .map_err(|e| format!("Ошибка HTTP-клиента: {e}"))?;
    let mut tested = 0;
    log(
        &app,
        format!("Автоподбор: проверяется до {MAX_STRATEGIES} из {available} стратегий"),
        "info",
    );
    for strategy in strategies.iter().take(MAX_STRATEGIES) {
        tested += 1;
        log(&app, format!("Проверка стратегии {strategy}"), "info");
        let args = match zapret::parse_strategy_args(
            &root.join(strategy),
            &root,
            &mode.game_filter,
            &mode.ipset_filter,
        ) {
            Ok(args) => args,
            Err(e) => {
                log(&app, format!("{strategy}: {e}"), "warn");
                continue;
            }
        };
        if let Err(error) = zapret::ensure_argument_lists(&lists, &args) {
            log(&app, format!("{strategy}: ошибка подготовки списков: {error}"), "warn");
            continue;
        }
        let mut command = Command::new(&exe);
        command
            .args(&args)
            .current_dir(&bin_dir)
            .env("PATH", format!("{};{}", bin_dir.display(), std::env::var("PATH").unwrap_or_default()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let child = match command.spawn() {
            Ok(child) => child,
            Err(e) => {
                log(&app, format!("{strategy}: ошибка запуска: {e}"), "warn");
                continue;
            }
        };
        let mut test = TestChild(Some(child));
        thread::sleep(STARTUP_DELAY);
        let mut success = true;
        for (name, url) in TARGETS {
            let alive = test
                .0
                .as_mut()
                .unwrap()
                .try_wait()
                .map_err(|e| e.to_string())?
                .is_none();
            if !alive {
                log(&app, format!("{strategy}: winws завершился"), "warn");
                success = false;
                break;
            }
            let reachable = client
                .get(url)
                .send()
                .map(|r| r.status().is_success() || r.status().is_redirection())
                .unwrap_or(false);
            log(
                &app,
                format!(
                    "{strategy}: {name} {}",
                    if reachable {
                        "доступен"
                    } else {
                        "недоступен"
                    }
                ),
                if reachable { "ok" } else { "warn" },
            );
            if !reachable {
                success = false;
                break;
            }
        }
        if success
            && test
                .0
                .as_mut()
                .unwrap()
                .try_wait()
                .map_err(|e| e.to_string())?
                .is_none()
        {
            let mut guard = state
                .child
                .lock()
                .map_err(|_| "Ошибка состояния процесса".to_string())?;
            let child = test.0.take().unwrap();
            let pid = child.id();
            *guard = Some(child);
            crate::tray::update_tray_icon(&app, true);
            *state.watchdog_spec.lock().map_err(|_| "Ошибка состояния watchdog".to_string())? = Some(zapret::WatchdogSpec { bin_dir: bin_dir.clone(), args: args.clone(), strategy: strategy.clone() });
            log(
                &app,
                format!("Выбрана стратегия {strategy}, PID {pid}"),
                "ok",
            );
            return Ok(AutoSelectResult {
                strategy: Some(strategy.clone()),
                pid: Some(pid),
                tested,
                available,
                truncated: available > MAX_STRATEGIES,
            });
        }
        // Drop and reap the previous candidate before the next spawn.
        drop(test);
    }
    log(&app, "Рабочая стратегия не найдена", "warn");
    Ok(AutoSelectResult {
        strategy: None,
        pid: None,
        tested,
        available,
        truncated: available > MAX_STRATEGIES,
    })
}

/// Runs on a blocking worker; dropping the invoking frontend does not cancel the scan.
#[tauri::command]
pub async fn auto_select_strategy(app: AppHandle) -> Result<AutoSelectResult, String> {
    tauri::async_runtime::spawn_blocking(move || run(app))
        .await
        .map_err(|e| format!("Ошибка задачи автоподбора: {e}"))?
}
