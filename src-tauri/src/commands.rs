use crate::github;
use serde::Serialize;
use std::{env, fs, path::PathBuf, sync::Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Default)]
pub struct CoreState(pub Mutex<Option<String>>);

#[derive(Debug, Serialize)]
pub struct CoreStatus {
    pub installed: bool,
    pub version: Option<String>,
    pub is_admin: bool,
    pub path: String,
}

fn emit_log(app: &AppHandle, message: impl Into<String>, level: &str) {
    let _ = app.emit(
        "terminal-log",
        serde_json::json!({ "message": message.into(), "level": level }),
    );
}
pub fn core_path(app: &AppHandle) -> PathBuf {
    if let Ok(exe) = env::current_exe() {
        if let Some(parent) = exe.parent() {
            let beside = parent.join("zapret-core");
            if beside.exists() {
                return beside;
            }
        }
    }
    let local = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            app.path()
                .app_data_dir()
                .unwrap_or_else(|_| PathBuf::from("."))
        });
    local.join("ZapretControl").join("zapret-core")
}
#[cfg(windows)]
fn admin_status() -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("net")
        .args(["session"])
        .creation_flags(0x08000000)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}
#[cfg(not(windows))]
fn admin_status() -> bool {
    false
}

#[tauri::command]
pub fn check_core_status(app: AppHandle) -> Result<CoreStatus, String> {
    let root = core_path(&app);
    let installed = root.exists();
    let version = if installed {
        fs::read_to_string(root.join("version.txt"))
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    } else {
        None
    };
    Ok(CoreStatus {
        installed,
        version,
        is_admin: admin_status(),
        path: root.to_string_lossy().to_string(),
    })
}

#[tauri::command]
pub fn get_strategies(app: AppHandle) -> Result<Vec<String>, String> {
    github::list_bat_files(&core_path(&app))
}

#[tauri::command]
pub fn download_or_update_core(
    app: AppHandle,
    state: State<'_, CoreState>,
    zapret: State<'_, crate::zapret::ZapretState>,
) -> Result<CoreStatus, String> {
    let result = (|| {
        let _operation = zapret.operation.try_lock().map_err(|_| "Другая операция ядра уже выполняется".to_string())?;
        emit_log(&app, "Запрашиваю последний релиз Flowseal на GitHub...", "info");
        let root = core_path(&app);
        let parent = root.parent().ok_or_else(|| format!("Нет родительской папки для {}", root.display()))?;
        fs::create_dir_all(parent).map_err(|e| format!("Не удалось создать {}: {e}", parent.display()))?;
        let (version, bytes) = github::release_download(&root)?;
        emit_log(&app, format!("Релиз {version} загружен ({} КБ).", bytes.len() / 1024), "info");

        *zapret.watchdog_spec.lock().map_err(|_| "Watchdog state lock failed".to_string())? = None;
        // Do not hold the child mutex while waiting for the SCM.
        {
            let mut guard = zapret.child.lock().map_err(|_| "Ошибка состояния процесса".to_string())?;
            if let Some(child) = guard.as_mut() {
                let pid = child.id();
                if child.try_wait().map_err(|e| format!("Не удалось проверить winws PID {pid}: {e}"))?.is_none() {
                    child.kill().map_err(|e| format!("Не удалось остановить winws PID {pid}: {e}"))?;
                }
                child.wait().map_err(|e| format!("Не удалось дождаться winws PID {pid}: {e}"))?;
                guard.take();
                emit_log(&app, format!("Управляемый winws PID {pid} остановлен."), "info");
            }
        }
        #[cfg(windows)]
        {
            let service = crate::network::get_service_status()?;
            if service.installed {
                emit_log(&app, "Останавливаю службу zapret...", "info");
                crate::network::stop_service_and_wait()?;
            }
            use std::os::windows::process::CommandExt;
            let output = std::process::Command::new("tasklist.exe")
                .args(["/FI", "IMAGENAME eq winws.exe", "/FO", "CSV", "/NH"])
                .creation_flags(0x08000000).output().map_err(|e| format!("Не удалось проверить winws через tasklist: {e}"))?;
            if !output.status.success() { return Err(format!("tasklist завершился с ошибкой: {}", output.status)); }
            if encoding_rs::WINDOWS_1251.decode(&output.stdout).0.to_ascii_lowercase().contains("winws.exe") {
                emit_log(&app, "Обнаружены оставшиеся winws.exe; выполняю taskkill (затрагивает все процессы с этим именем).", "warn");
                let kill = std::process::Command::new("taskkill.exe").args(["/F", "/IM", "winws.exe"])
                    .creation_flags(0x08000000).output().map_err(|e| format!("Не удалось запустить taskkill: {e}"))?;
                if !kill.status.success() { return Err(format!("taskkill завершился с ошибкой {}: {}", kill.status, encoding_rs::WINDOWS_1251.decode(&kill.stderr).0)); }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
        let nonce = format!("{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
        let temp = parent.join(format!(".zapret-core.download-{nonce}"));
        let backup = parent.join(format!(".zapret-core.backup-{nonce}"));
        emit_log(&app, format!("Распаковываю в {}", temp.display()), "info");
        let prepared = (|| {
            github::extract_archive(&bytes, &temp)?;
            let bin = temp.join("bin");
            let required = ["winws.exe", "cygwin1.dll", "WinDivert.dll", "WinDivert64.sys"];
            let missing: Vec<_> = required.iter().filter(|name| !bin.join(name).is_file()).copied().collect();
            if !missing.is_empty() { return Err(format!("Архив неполный: {}: {}", bin.display(), missing.join(", "))); }
            github::preserve_user_data(&root, &temp)?;
            crate::zapret::ensure_user_lists(&temp.join("lists"))?;
            let path = temp.join("version.txt");
            fs::write(&path, &version).map_err(|e| format!("Не удалось записать {}: {e}", path.display()))?;
            Ok::<(), String>(())
        })();
        if let Err(error) = prepared {
            if let Err(cleanup) = github::remove_tree(&temp) { emit_log(&app, cleanup, "warn"); }
            return Err(error);
        }
        let had_old = root.exists();
        if had_old {
            if let Err(e) = fs::rename(&root, &backup) {
                let _ = github::remove_tree(&temp);
                return Err(format!("Не удалось переместить {} в {}: {e}", root.display(), backup.display()));
            }
        }
        if let Err(e) = fs::rename(&temp, &root) {
            let restore = if had_old { fs::rename(&backup, &root).err().map(|r| format!("; восстановление {} из {} не удалось: {r}", root.display(), backup.display())).unwrap_or_default() } else { String::new() };
            let _ = github::remove_tree(&temp);
            return Err(format!("Не удалось переместить {} в {}: {e}{restore}", temp.display(), root.display()));
        }
        if had_old {
            if let Err(e) = github::remove_tree(&backup) { emit_log(&app, format!("Новая версия установлена, резервная копия сохранена: {e}"), "warn"); }
        }
        if let Ok(mut current) = state.0.lock() { *current = Some(version.clone()); }
        emit_log(&app, format!("Ядро {version} установлено в {}.", root.display()), "ok");
        check_core_status(app.clone())
    })();
    if let Err(ref error) = result { emit_log(&app, format!("Ошибка обновления ядра: {error}"), "error"); }
    result
}
