use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}},
};
use tauri::{AppHandle, Emitter, State};

#[derive(Default)]
pub struct ZapretState {
    pub operation: Mutex<()>,
    pub watchdog_enabled: AtomicBool,
    pub shutting_down: AtomicBool,
    pub watchdog_spec: Mutex<Option<WatchdogSpec>>,
    pub child: Mutex<Option<Child>>,
    pub game_filter: Mutex<String>,
    pub ipset_filter: Mutex<String>,
    pub active_strategy: Arc<Mutex<Option<String>>>,
}

#[derive(Clone)]
pub struct WatchdogSpec {
    pub bin_dir: PathBuf,
    pub args: Vec<String>,
    pub strategy: String,
}

#[tauri::command]
pub fn get_watchdog_enabled(state: State<'_, ZapretState>) -> bool {
    state.watchdog_enabled.load(Ordering::SeqCst)
}

#[tauri::command]
pub fn set_watchdog_enabled(app: AppHandle, state: State<'_, ZapretState>, enabled: bool) -> Result<bool, String> {
    let _operation = state.operation.lock().map_err(|_| "РћС€РёР±РєР° Р±Р»РѕРєРёСЂРѕРІРєРё watchdog".to_string())?;
    state.watchdog_enabled.store(enabled, Ordering::SeqCst);
    log(&app, if enabled { "Watchdog РІРєР»СЋС‡С‘РЅ" } else { "Watchdog РІС‹РєР»СЋС‡РµРЅ" }, "info");
    Ok(enabled)
}

pub fn start_watchdog(app: AppHandle) {
    std::thread::spawn(move || {
        use tauri::Manager;
        let mut next_attempt = std::time::Instant::now();
        loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            let state = app.state::<ZapretState>();
            if state.shutting_down.load(Ordering::SeqCst) { break; }
            if !state.watchdog_enabled.load(Ordering::SeqCst) { continue; }
            let _operation = match state.operation.try_lock() { Ok(lock) => lock, Err(_) => continue };
            if state.shutting_down.load(Ordering::SeqCst) || !state.watchdog_enabled.load(Ordering::SeqCst) { continue; }
            let spec = match state.watchdog_spec.lock() { Ok(spec) => spec.clone(), Err(_) => continue };
            let Some(spec) = spec else { continue };
            let mut child = match state.child.lock() { Ok(child) => child, Err(_) => continue };
            if let Some(process) = child.as_mut() {
                match process.try_wait() {
                    Ok(None) => continue,
                    Ok(Some(status)) => { log(&app, format!("Watchdog: winws PID {} завершился: {status}", process.id()), "warn"); child.take(); },
                    Err(error) => { log(&app, format!("Watchdog: РѕС€РёР±РєР° РїСЂРѕРІРµСЂРєРё РїСЂРѕС†РµСЃСЃР°: {error}"), "error"); continue; }
                }
            }
            // После падения winws ждём, чтобы WinDivert и старый процесс успели освободиться.
            std::thread::sleep(std::time::Duration::from_secs(3));
            if std::time::Instant::now() < next_attempt { continue; }
            next_attempt = std::time::Instant::now() + std::time::Duration::from_secs(10);
            let mut kill = Command::new("taskkill.exe");
            kill.args(["/F", "/IM", "winws.exe", "/T"]);
            #[cfg(windows)] { use std::os::windows::process::CommandExt; kill.creation_flags(0x08000000); }
            let _ = kill.status();
            std::thread::sleep(std::time::Duration::from_secs(1));
            log(&app, format!("Watchdog: РїРµСЂРµР·Р°РїСѓСЃРє СЃС‚СЂР°С‚РµРіРёРё {}", spec.strategy), "warn");
            let mut command = Command::new(spec.bin_dir.join("winws.exe"));
            command.args(&spec.args).current_dir(&spec.bin_dir)
                .env("PATH", format!("{};{}", spec.bin_dir.display(), std::env::var("PATH").unwrap_or_default()))
                .stdin(Stdio::null());
            crate::process_logs::pipe_output(&mut command);
            #[cfg(windows)] { use std::os::windows::process::CommandExt; command.creation_flags(0x08000000); }
            match command.spawn() {
                Ok(mut process) => {
                    let pid = process.id();
                    match crate::process_logs::attach(&app, &mut process) {
                        Ok(_capture) => { *child = Some(process); crate::tray::update_tray_icon(&app, true); log(&app, format!("Watchdog: winws РїРµСЂРµР·Р°РїСѓС‰РµРЅ, PID {pid}"), "ok"); },
                        Err(error) => { let _ = process.kill(); let _ = process.wait(); log(&app, format!("Watchdog: РѕС€РёР±РєР° Р¶СѓСЂРЅР°Р»РёСЂРѕРІР°РЅРёСЏ: {error}"), "error"); }
                    }
                },
                Err(error) => log(&app, format!("Watchdog: РѕС€РёР±РєР° Р·Р°РїСѓСЃРєР°: {error}"), "error"),
            }
        }
    });
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct FilterState {
    pub game_filter: String,
    pub ipset_filter: String,
}
#[derive(Debug, Serialize)]
pub struct RuntimeStatus {
    pub active: bool,
    pub pid: Option<u32>,
}
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ListFile {
    pub name: String,
    pub content: String,
}

fn log(app: &AppHandle, message: impl Into<String>, level: &str) {
    let _ = app.emit(
        "terminal-log",
        serde_json::json!({"message": message.into(), "level": level}),
    );
}
fn read_mode(root: &Path, file: &str, fallback: &str) -> String {
    fs::read_to_string(root.join("utils").join(file))
        .ok()
        .map(|x| x.trim().to_lowercase())
        .filter(|x| !x.is_empty())
        .unwrap_or_else(|| fallback.to_string())
}
pub fn filters(root: &Path, state: &ZapretState) -> FilterState {
    let game = match game_filter_values(root, "disabled") {
        Ok((_, tcp, udp)) if tcp != "12" || udp != "12" => "all".to_string(),
        _ => "disabled".to_string(),
    };
    let ipset = fs::read_to_string(root.join("lists").join("ipset-all.txt"))
        .ok()
        .and_then(|data| ipset_kind(&data).ok().map(str::to_owned))
        .unwrap_or_else(|| read_mode(root, "ipset_filter.txt", "loaded"));
    if let Ok(mut x) = state.game_filter.lock() {
        *x = game.clone();
    }
    if let Ok(mut x) = state.ipset_filter.lock() {
        *x = ipset.clone();
    }
    FilterState {
        game_filter: game,
        ipset_filter: ipset,
    }
}
fn save_mode(root: &Path, file: &str, value: &str) -> Result<(), String> {
    let dir = root.join("utils");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    atomic_write(&dir.join(file), value.as_bytes())
}

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("РќРµ СѓРґР°Р»РѕСЃСЊ СЃРѕР·РґР°С‚СЊ {}: {e}", parent.display()))?;
    }
    let nonce = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default()
    );
    let temp = path.with_file_name(format!(
        ".{}.{}.tmp",
        path.file_name().and_then(|x| x.to_str()).unwrap_or("file"),
        nonce
    ));
    fs::write(&temp, bytes).map_err(|e| format!("РќРµ СѓРґР°Р»РѕСЃСЊ Р·Р°РїРёСЃР°С‚СЊ {}: {e}", temp.display()))?;

    // Windows does not allow rename(temp, existing). Move the old file aside,
    // install the complete temp file, and restore the old file if installation fails.
    let displaced = path.with_file_name(format!(
        ".{}.{}.old",
        path.file_name().and_then(|x| x.to_str()).unwrap_or("file"),
        nonce
    ));
    let had_old = path.exists();
    if had_old {
        if let Err(error) = fs::rename(path, &displaced) {
            let _ = fs::remove_file(&temp);
            return Err(format!(
                "РќРµ СѓРґР°Р»РѕСЃСЊ РїРѕРґРіРѕС‚РѕРІРёС‚СЊ Р·Р°РјРµРЅСѓ {}: {error}",
                path.display()
            ));
        }
    }
    if let Err(error) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        if had_old {
            let _ = fs::rename(&displaced, path);
        }
        return Err(format!("РќРµ СѓРґР°Р»РѕСЃСЊ Р·Р°РјРµРЅРёС‚СЊ {}: {error}", path.display()));
    }
    if had_old {
        let _ = fs::remove_file(&displaced);
    }
    Ok(())
}

fn sync_game_filter(root: &Path, mode: &str) -> Result<(), String> {
    let marker = root.join("utils").join("game_filter.enabled");
    if mode == "all" {
        atomic_write(&marker, b"mode=all\n")
    } else if marker.exists() {
        fs::remove_file(&marker).map_err(|e| format!("РќРµ СѓРґР°Р»РѕСЃСЊ РѕС‚РєР»СЋС‡РёС‚СЊ Game Filter: {e}"))
    } else {
        Ok(())
    }
}

fn ipset_kind(data: &str) -> Result<&'static str, String> {
    let entries: Vec<_> = data
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    if entries.is_empty() {
        return Err("ipset-all.txt РїСѓСЃС‚; СЂРµР¶РёРј РЅРµ РѕРїСЂРµРґРµР»С‘РЅ".into());
    }
    if entries.len() == 1 && entries[0] == "0.0.0.0/0" {
        return Ok("any");
    }
    if entries.len() == 1 && entries[0] == "203.0.113.113/32" {
        return Ok("none");
    }
    Ok("loaded")
}

fn sync_ipset(root: &Path, mode: &str) -> Result<(), String> {
    let dir = root.join("lists");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join("ipset-all.txt");
    let backup = dir.join("ipset-all.txt.backup");
    match mode {
        "none" | "any" => {
            let replacement = if mode == "none" {
                b"203.0.113.113/32\n".as_slice()
            } else {
                b"0.0.0.0/0\n".as_slice()
            };
            if !backup.exists() {
                if dest.exists() {
                    fs::copy(&dest, &backup)
                        .map_err(|e| format!("РќРµ СѓРґР°Р»РѕСЃСЊ СЃРѕС…СЂР°РЅРёС‚СЊ СЂРµР·РµСЂРІРЅСѓСЋ РєРѕРїРёСЋ IPSet: {e}"))?;
                }
            }
            atomic_write(&dest, replacement)
        }
        "loaded" => {
            if backup.exists() {
                let bytes = fs::read(&backup)
                    .map_err(|e| format!("РќРµ СѓРґР°Р»РѕСЃСЊ РїСЂРѕС‡РёС‚Р°С‚СЊ СЂРµР·РµСЂРІРЅСѓСЋ РєРѕРїРёСЋ IPSet: {e}"))?;
                if ipset_kind(
                    std::str::from_utf8(&bytes)
                        .map_err(|_| "Р РµР·РµСЂРІРЅР°СЏ РєРѕРїРёСЏ IPSet РЅРµ СЏРІР»СЏРµС‚СЃСЏ UTF-8".to_string())?,
                )? != "loaded"
                {
                    return Err("Р РµР·РµСЂРІРЅР°СЏ РєРѕРїРёСЏ IPSet РЅРµ СЃРѕРґРµСЂР¶РёС‚ РёСЃС…РѕРґРЅС‹Р№ СЃРїРёСЃРѕРє".into());
                }
                atomic_write(&dest, &bytes)?;
                fs::remove_file(&backup)
                    .map_err(|e| format!("РќРµ СѓРґР°Р»РѕСЃСЊ СѓРґР°Р»РёС‚СЊ СЂРµР·РµСЂРІРЅСѓСЋ РєРѕРїРёСЋ IPSet: {e}"))?;
            } else if !dest.exists()
                || ipset_kind(&fs::read_to_string(&dest).map_err(|e| e.to_string())?)? != "loaded"
            {
                return Err("РСЃС…РѕРґРЅС‹Р№ СЃРїРёСЃРѕРє IPSet РЅРµ РЅР°Р№РґРµРЅ РґР»СЏ РІРѕСЃСЃС‚Р°РЅРѕРІР»РµРЅРёСЏ".into());
            }
            Ok(())
        }
        _ => Err("РќРµРґРѕРїСѓСЃС‚РёРјС‹Р№ СЂРµР¶РёРј IPSet Filter".into()),
    }
}

fn valid_port_ranges(value: &str) -> bool {
    !value.is_empty()
        && value.split(',').all(|part| {
            let mut items = part.split('-');
            let parse = |s: &str| -> Option<u16> {
                if s.is_empty() || s.starts_with('0') || !s.bytes().all(|c| c.is_ascii_digit()) {
                    return None;
                }
                s.parse::<u16>().ok().filter(|p| *p != 0)
            };
            let first = items.next().and_then(parse);
            let second = items.next();
            let last = match second {
                Some(s) => parse(s),
                None => first,
            };
            items.next().is_none() && first.zip(last).is_some_and(|(a, b)| a <= b)
        })
}

// service.bat: absent marker means disabled; an existing marker may carry
// mode=all/tcp/udp and distinct tcp=/udp= ranges, or legacy bare mode lines.
fn game_filter_values(root: &Path, gui_mode: &str) -> Result<(String, String, String), String> {
    let path = root.join("utils").join("game_filter.enabled");
    let contents = match fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // The GUI currently stores its own setting separately.
            let v = if gui_mode == "all" {
                "1024-65535"
            } else {
                "12"
            }
            .to_string();
            return Ok((v.clone(), v.clone(), v));
        }
        Err(e) => return Err(format!("РќРµ СѓРґР°Р»РѕСЃСЊ РїСЂРѕС‡РёС‚Р°С‚СЊ {}: {e}", path.display())),
    };
    let (mut mode, mut tcp, mut udp) = (
        "disabled".to_string(),
        "1024-65535".to_string(),
        "1024-65535".to_string(),
    );
    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        let (key, value) = line.split_once('=').unwrap_or((line, ""));
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        match key.as_str() {
            "mode" => mode = value.to_ascii_lowercase(),
            "all" => mode = "all".into(),
            "tcp" | "udp" if value.is_empty() => mode = key,
            "tcp" | "udp" => {
                let cleaned = value.replace(' ', "");
                // service.bat falls back to its default on an invalid range.
                let range = if valid_port_ranges(&cleaned) {
                    cleaned
                } else {
                    "1024-65535".into()
                };
                if key == "tcp" {
                    tcp = range;
                } else {
                    udp = range;
                }
            }
            _ => {
                return Err(format!(
                    "РќРµРїРѕРґРґРµСЂР¶РёРІР°РµРјР°СЏ Р·Р°РїРёСЃСЊ game_filter.enabled: {line}"
                ))
            }
        }
    }
    let disabled = "12".to_string();
    Ok(match mode.as_str() {
        "all" => (tcp.clone(), tcp, udp),
        "tcp" => (tcp.clone(), tcp, disabled),
        "udp" => (udp.clone(), disabled, udp),
        "disabled" => (disabled.clone(), disabled.clone(), disabled),
        _ => return Err(format!("РќРµРїРѕРґРґРµСЂР¶РёРІР°РµРјС‹Р№ Game Filter mode: {mode}")),
    })
}

fn expand_batch_vars(
    input: &str,
    vars: &std::collections::HashMap<String, String>,
    base: &str,
) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = input;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let tail = &rest[start + 1..];
        if tail.len() >= 4 && tail.is_char_boundary(4) && tail[..4].eq_ignore_ascii_case("~dp0") {
            out.push_str(base);
            rest = &tail[4..];
            continue;
        }
        let end = tail.find('%').ok_or("РќРµР·Р°РІРµСЂС€С‘РЅРЅР°СЏ РїРµСЂРµРјРµРЅРЅР°СЏ BAT")?;
        let name = &tail[..end];
        let value = vars.get(&name.to_ascii_lowercase())
            .ok_or_else(|| format!("???Незавершённая переменная BAT: %{name}%"))?;
        out.push_str(value);
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Create missing list files only; never truncate existing user data.
pub fn ensure_user_lists(lists_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(lists_dir).map_err(|e| format!("РќРµ СѓРґР°Р»РѕСЃСЊ СЃРѕР·РґР°С‚СЊ lists: {e}"))?;
    for name in ["list-general-user.txt", "list-exclude-user.txt", "ipset-exclude-user.txt"] {
        create_missing_list(&lists_dir.join(name), false)?;
    }
    Ok(())
}

pub(crate) fn create_missing_list(path: &Path, sentinel: bool) -> Result<(), String> {
    use std::io::Write;
    match fs::OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => { if sentinel { file.write_all(b"203.0.113.113/32\n").map_err(|e| e.to_string())?; } Ok(()) },
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && path.is_file() => Ok(()),
        Err(e) => Err(format!("РќРµ СѓРґР°Р»РѕСЃСЊ СЃРѕР·РґР°С‚СЊ СЃРїРёСЃРѕРє {}: {e}", path.display())),
    }
}

pub fn ensure_argument_lists(lists_dir: &Path, args: &[String]) -> Result<(), String> {
    ensure_user_lists(lists_dir)?;
    let base = lists_dir.canonicalize().map_err(|e| e.to_string())?;
    for arg in args {
        let Some((key, value)) = arg.split_once('=') else { continue };
        if !["--hostlist", "--hostlist-exclude", "--ipset", "--ipset-exclude"].contains(&key.to_ascii_lowercase().as_str()) { continue; }
        let path = Path::new(value);
        if !path.is_absolute() { continue; }
        let Some(parent) = path.parent() else { continue };
        // Existing canonical parent prevents traversal and junction escapes. Nested missing
        // directories are not created implicitly.
        let Ok(parent) = parent.canonicalize() else { continue };
        if !parent.starts_with(&base) { continue; }
        let Some(name) = path.file_name() else { continue };
        let safe_path = parent.join(name);
        let sentinel = name.to_string_lossy().eq_ignore_ascii_case("ipset-all.txt");
        create_missing_list(&safe_path, sentinel)?;
    }
    Ok(())
}

pub fn parse_strategy_args(
    file: &Path,
    root: &Path,
    game: &str,
    ipset: &str,
) -> Result<Vec<String>, String> {
    let raw =
        fs::read_to_string(file).map_err(|e| format!("РќРµ СѓРґР°Р»РѕСЃСЊ РїСЂРѕС‡РёС‚Р°С‚СЊ СЃС‚СЂР°С‚РµРіРёСЋ: {e}"))?;
    parse_strategy_text(&raw, root, game, ipset)
}
fn parse_strategy_text(
    raw: &str,
    root: &Path,
    game: &str,
    ipset: &str,
) -> Result<Vec<String>, String> {
    if !["disabled", "all"].contains(&game) || !["loaded", "none", "any"].contains(&ipset) {
        return Err("РќРµРёР·РІРµСЃС‚РЅС‹Р№ СЂРµР¶РёРј С„РёР»СЊС‚СЂР°".into());
    }
    let (legacy, tcp, udp) = game_filter_values(root, game)?;
    // Interpret only simple SET assignments, never execute the batch file. Values
    // are expanded at assignment time just as cmd.exe expands ordinary %vars%.
    let bin = format!("{}{}", root.join("bin").display(), std::path::MAIN_SEPARATOR);
    let lists = format!("{}{}", root.join("lists").display(), std::path::MAIN_SEPARATOR);
    let mut vars = std::collections::HashMap::new();
    vars.insert("bin".to_string(), bin);
    vars.insert("lists".to_string(), lists.clone());
    vars.insert("gamefilter".to_string(), legacy);
    vars.insert("gamefiltertcp".to_string(), tcp);
    vars.insert("gamefilterudp".to_string(), udp);
    vars.insert("ipsetfilter".to_string(), format!("{}ipset-all.txt", lists));
    let base = format!("{}{}", root.display(), std::path::MAIN_SEPARATOR);
    let mut logical = String::new();
    let (mut collecting, mut continued) = (false, false);
    for line in raw.lines() {
        let line = line.trim().trim_start_matches('\u{feff}');
        if !collecting {
            let lower = line.to_ascii_lowercase();
            if lower.starts_with("rem ") || lower == "rem" || line.starts_with("::") {
                continue;
            }
            if lower.starts_with("set ") {
                let assignment = line[4..].trim();
                let assignment = if assignment.starts_with('"') && assignment.ends_with('"') && assignment.len() >= 2 {
                    &assignment[1..assignment.len()-1]
                } else { assignment };
                let (name, value) = assignment.split_once('=').ok_or("РќРµРєРѕСЂСЂРµРєС‚РЅРѕРµ РІС‹СЂР°Р¶РµРЅРёРµ SET")?;
                let name = name.trim().to_ascii_lowercase();
                if name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
                    return Err("РќРµРєРѕСЂСЂРµРєС‚РЅРѕРµ РёРјСЏ РїРµСЂРµРјРµРЅРЅРѕР№ BAT".into());
                }
                // Filter variables come exclusively from validated application state.
                if matches!(name.as_str(), "gamefilter" | "gamefiltertcp" | "gamefilterudp" | "ipsetfilter") {
                    return Err(format!("РќРµР»СЊР·СЏ РїРµСЂРµРѕРїСЂРµРґРµР»СЏС‚СЊ РїРµСЂРµРјРµРЅРЅСѓСЋ С„РёР»СЊС‚СЂР°: {name}"));
                }
                if value.contains(['!', '^', '&', '|', '>', '<', '"']) {
                    return Err("РќРµРїРѕРґРґРµСЂР¶РёРІР°РµРјР°СЏ РєРѕРЅСЃС‚СЂСѓРєС†РёСЏ SET".into());
                }
                let value = expand_batch_vars(value, &vars, &base)?;
                vars.insert(name, value);
                continue;
            }
            // Do not mistake comments, echo, or arbitrary commands mentioning winws
            // for a process invocation.
            let prefix = lower.split_whitespace().next().unwrap_or("");
            if !lower.contains("winws.exe") || !(prefix == "start" || prefix.contains("winws.exe")) {
                continue;
            }
            collecting = true;
        }
        continued = line.ends_with('^');
        logical.push_str(if continued { &line[..line.len() - 1] } else { line });
        logical.push(' ');
        if !continued { break; }
    }
    if !collecting || continued {
        return Err("РљРѕРјР°РЅРґР° winws РЅРµ РЅР°Р№РґРµРЅР° РёР»Рё РѕР±СЂС‹РІР°РµС‚СЃСЏ".into());
    }
    let exe_end = logical.to_ascii_lowercase().find("winws.exe")
        .ok_or("winws.exe not found")? + "winws.exe".len();
    let argument_line = logical[exe_end..].strip_prefix('"').unwrap_or(&logical[exe_end..]);
    // Reject command syntax in the script itself, not harmless characters in a
    // trusted filesystem path substituted afterwards.
    let checked = argument_line.replace("^!", "");
    if checked.contains(['!', '^', '&', '|', '>', '<']) {
        return Err("РќРµРїРѕРґРґРµСЂР¶РёРІР°РµРјР°СЏ РєРѕРЅСЃС‚СЂСѓРєС†РёСЏ BAT".into());
    }
    let argument_line = argument_line.replace("^!", "!");
    let expanded = expand_batch_vars(&argument_line, &vars, &base)?;
    let mut args = Vec::new();
    let mut token = String::new();
    let mut quoted = false;
    for c in expanded.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !token.is_empty() {
                    args.push(std::mem::take(&mut token));
                }
            }
            _ => token.push(c),
        }
    }
    if quoted {
        return Err("РќРµР·Р°РєСЂС‹С‚Р°СЏ РєР°РІС‹С‡РєР° BAT".into());
    }
    if !token.is_empty() {
        args.push(token);
    }
    if args.is_empty() || args.iter().any(|x| !x.starts_with("--")) {
        return Err("РќРµРїРѕРґРґРµСЂР¶РёРІР°РµРјС‹Рµ Р°СЂРіСѓРјРµРЅС‚С‹ BAT".into());
    }
    // Flowseal switches IPSet modes by changing file content, not arguments.
    if args
        .iter()
        .any(|x| x.to_ascii_lowercase().contains("ipset-all.txt"))
    {
        let data = fs::read_to_string(root.join("lists").join("ipset-all.txt"))
            .map_err(|e| format!("РќРµ СѓРґР°Р»РѕСЃСЊ РїСЂРѕС‡РёС‚Р°С‚СЊ ipset-all.txt: {e}"))?;
        let actual = ipset_kind(&data)?;
        if actual != ipset {
            return Err(format!(
                "IPSet: РІС‹Р±СЂР°РЅ {ipset}, СЃРѕРґРµСЂР¶РёРјРѕРµ С„Р°Р№Р»Р° СЃРѕРѕС‚РІРµС‚СЃС‚РІСѓРµС‚ {actual}"
            ));
        }
    }
    Ok(args)
}

#[cfg(test)]
mod parser_tests {
    use super::*;
    #[test]
    fn prepare_lists_preserves_existing_and_creates_missing() {
        let root = std::env::temp_dir().join(format!("zapret-lists-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let lists = root.join("lists");
        ensure_user_lists(&lists).unwrap();
        let user = lists.join("list-general-user.txt");
        fs::write(&user, "example.com\n").unwrap();
        let args = vec![format!("--ipset={}", lists.join("ipset-all.txt").display()), format!("--hostlist={}", lists.join("missing.txt").display())];
        ensure_argument_lists(&lists, &args).unwrap();
        assert_eq!(fs::read_to_string(user).unwrap(), "example.com\n");
        assert_eq!(fs::read_to_string(lists.join("ipset-all.txt")).unwrap(), "203.0.113.113/32\n");
        assert!(lists.join("missing.txt").is_file());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn multiline_and_variables() {
        let root = Path::new("test root");
        let raw = "start \"zapret\" /min \"%BIN%winws.exe\" --wf-tcp=443,%GameFilterTCP% ^\n --filter-udp=%gamefilterudp% --hostlist=\"%lists%a.txt\"";
        let args = parse_strategy_text(raw, root, "disabled", "loaded").unwrap();
        assert_eq!(args[0], "--wf-tcp=443,12");
        assert_eq!(args[1], "--filter-udp=12");
        assert!(args[2].contains("test root"));
        assert_eq!(
            parse_strategy_text(raw, root, "all", "loaded").unwrap()[1],
            "--filter-udp=1024-65535"
        );
    }
    #[test]
    fn assignments_are_expanded_once_and_case_insensitively() {
        let root = Path::new("root with spaces");
        let raw = "set \"BASE=%~dp0bin\\\"\nset \"CUSTOM=%BASE%fake.bin\"\nstart \"title\" /min \"%BIN%winws.exe\" --file=\"%custom%\"";
        let args = parse_strategy_text(raw, root, "disabled", "loaded").unwrap();
        assert!(args[0].contains("root with spaces"));
        assert!(args[0].ends_with("fake.bin"));
        assert!(parse_strategy_text("set \"X=%MISSING%\"\nwinws.exe --x=1", root, "disabled", "loaded").is_err());
        assert!(parse_strategy_text("set \"X=ok & bad\"\nwinws.exe --x=%X%", root, "disabled", "loaded").is_err());
        assert!(parse_strategy_text("set \"GameFilterTCP=evil\"\nwinws.exe --x=1", root, "disabled", "loaded").is_err());
        assert!(parse_strategy_text("echo winws.exe --x=1", root, "disabled", "loaded").is_err());
    }

    #[test]
    fn installed_flowseal_strategies_when_available() {
        let Some(local) = std::env::var_os("LOCALAPPDATA") else { return };
        let source = PathBuf::from(local).join("ZapretControl").join("zapret-core");
        if !source.join("service.bat").is_file() { return; }
        let root = std::env::temp_dir().join(format!("zapret-parser-copy-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir_all(root.join("lists")).unwrap();
        fs::write(root.join("lists").join("ipset-all.txt"), "192.0.2.1/32\n").unwrap();
        fs::copy(source.join("service.bat"), root.join("service.bat")).unwrap();
        let mut files = Vec::new();
        for entry in fs::read_dir(&source).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().to_ascii_lowercase();
            if name.starts_with("general") && name.ends_with(".bat") {
                let copy = root.join(path.file_name().unwrap());
                fs::copy(&path, &copy).unwrap();
                files.push(copy);
            }
        }
        assert!(files.len() >= 22, "expected at least 22 installed general strategies, found {}", files.len());
        let mut errors = Vec::new();
        for path in &files {
            match parse_strategy_args(path, &root, "disabled", "loaded") {
                Ok(args) if !args.is_empty() => (),
                other => errors.push(format!("{}: {:?}", path.display(), other)),
            }
        }
        fs::remove_dir_all(&root).unwrap();
        assert!(errors.is_empty(), "{}", errors.join("\n"));
    }
    #[test]
    fn protocol_specific_game_settings() {
        let root = std::env::temp_dir().join(format!("zapret-filter-test-{}", std::process::id()));
        let utils = root.join("utils");
        fs::create_dir_all(&utils).unwrap();
        let marker = utils.join("game_filter.enabled");
        fs::write(&marker, "mode=all\ntcp=1234-1235\nudp=5678\n").unwrap();
        assert_eq!(
            game_filter_values(&root, "disabled").unwrap(),
            ("1234-1235".into(), "1234-1235".into(), "5678".into())
        );
        fs::write(&marker, "mode=udp\ntcp=1234\nudp=5678\n").unwrap();
        assert_eq!(
            game_filter_values(&root, "all").unwrap(),
            ("5678".into(), "12".into(), "5678".into())
        );
        fs::write(&marker, "mode=tcp\ntcp=bogus\n").unwrap();
        assert_eq!(
            game_filter_values(&root, "all").unwrap(),
            ("1024-65535".into(), "1024-65535".into(), "12".into())
        );
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn rejects_unknown_and_truncated() {
        let root = Path::new("test root");
        assert!(parse_strategy_text("winws.exe --x=%IPSetFilter%", root, "all", "loaded").is_err());
        assert!(parse_strategy_text("winws.exe --x=1 ^", root, "all", "loaded").is_err());
        assert!(parse_strategy_text("winws.exe --x=1 & echo hi", root, "all", "loaded").is_err());
    }
}

pub fn ensure_bin_dependencies(root: &Path) -> Result<PathBuf, String> {
    let bin_dir = root.join("bin");
    let required = ["winws.exe", "cygwin1.dll", "WinDivert.dll", "WinDivert64.sys"];
    let missing: Vec<_> = required.iter().filter(|name| !bin_dir.join(name).is_file()).copied().collect();
    if !missing.is_empty() { return Err(format!("Р’ zapret-core\\bin РѕС‚СЃСѓС‚СЃС‚РІСѓСЋС‚: {}. РќР°Р¶РјРёС‚Рµ В«РћР±РЅРѕРІРёС‚СЊ СЏРґСЂРѕВ» Рё РїРѕРІС‚РѕСЂРёС‚Рµ.", missing.join(", "))); }
    Ok(bin_dir)
}

pub(crate) fn find_winws(root: &Path) -> PathBuf {
    let candidates = [root.join("bin").join("winws.exe"), root.join("winws.exe")];
    candidates
        .into_iter()
        .find(|x| x.exists())
        .unwrap_or_else(|| root.join("bin").join("winws.exe"))
}

#[tauri::command]
pub fn get_filter_state(
    app: AppHandle,
    state: State<'_, ZapretState>,
) -> Result<FilterState, String> {
    Ok(filters(&crate::commands::core_path(&app), &state))
}
#[tauri::command]
pub fn set_filter_state(
    app: AppHandle,
    state: State<'_, ZapretState>,
    game_filter: String,
    ipset_filter: String,
) -> Result<FilterState, String> {
    let _operation = state.operation.try_lock().map_err(|_| "Р”СЂСѓРіР°СЏ РѕРїРµСЂР°С†РёСЏ СЏРґСЂР° СѓР¶Рµ РІС‹РїРѕР»РЅСЏРµС‚СЃСЏ".to_string())?;
    let root = crate::commands::core_path(&app);
    if !["disabled", "all"].contains(&game_filter.as_str()) {
        return Err("РќРµРґРѕРїСѓСЃС‚РёРјС‹Р№ СЂРµР¶РёРј Game Filter".into());
    }
    if !["loaded", "none", "any"].contains(&ipset_filter.as_str()) {
        return Err("РќРµРґРѕРїСѓСЃС‚РёРјС‹Р№ СЂРµР¶РёРј IPSet Filter".into());
    }
    let current = filters(&root, &state);
    if current.ipset_filter != ipset_filter { sync_ipset(&root, &ipset_filter)?; }
    if current.game_filter != game_filter { sync_game_filter(&root, &game_filter)?; }
    save_mode(&root, "game_filter.txt", &game_filter)?;
    save_mode(&root, "ipset_filter.txt", &ipset_filter)?;
    if let Ok(mut x) = state.game_filter.lock() {
        *x = game_filter.clone();
    }
    if let Ok(mut x) = state.ipset_filter.lock() {
        *x = ipset_filter.clone();
    }
    Ok(FilterState {
        game_filter,
        ipset_filter,
    })
}

#[tauri::command]
pub fn start_zapret(
    app: AppHandle,
    state: State<'_, ZapretState>,
    strategy: String,
) -> Result<RuntimeStatus, String> {
    let _operation = state
        .operation
        .try_lock()
        .map_err(|_| "Р”СЂСѓРіР°СЏ РѕРїРµСЂР°С†РёСЏ СѓРїСЂР°РІР»РµРЅРёСЏ РїСЂРѕС†РµСЃСЃРѕРј СѓР¶Рµ РІС‹РїРѕР»РЅСЏРµС‚СЃСЏ".to_string())?;
    {
        let mut guard = state.child.lock().map_err(|_| "РћС€РёР±РєР° СЃРѕСЃС‚РѕСЏРЅРёСЏ РїСЂРѕС†РµСЃСЃР°".to_string())?;
        if let Some(child) = guard.as_mut() {
            if child.try_wait().map_err(|e| format!("РћС€РёР±РєР° РїСЂРѕРІРµСЂРєРё РїСЂРѕС†РµСЃСЃР°: {e}"))?.is_none() {
                return Err("РџСЂРѕС†РµСЃСЃ winws СѓР¶Рµ Р·Р°РїСѓС‰РµРЅ".to_string());
            }
        }
    }
    *state.watchdog_spec.lock().map_err(|_| "РћС€РёР±РєР° СЃРѕСЃС‚РѕСЏРЅРёСЏ watchdog".to_string())? = None;
    let root = crate::commands::core_path(&app);
    let lists = root.join("lists");
    ensure_user_lists(&lists)?;
    if !lists.join("ipset-all.txt").exists() { create_missing_list(&lists.join("ipset-all.txt"), true)?; }
    let mode = filters(&root, &state);
    let file = root.join(&strategy);
    if !file.exists() {
        return Err(format!("РЎС‚СЂР°С‚РµРіРёСЏ РЅРµ РЅР°Р№РґРµРЅР°: {strategy}"));
    }
    let mut args = parse_strategy_args(&file, &root, &mode.game_filter, &mode.ipset_filter)?;
    // Some third-party strategy files use the GUI value `all` directly, but
    // winws only accepts concrete port lists for --wf-tcp/--wf-udp.
    for arg in &mut args {
        if arg.eq_ignore_ascii_case("--wf-tcp=all") { *arg = "--wf-tcp=80,443".into(); }
        if arg.eq_ignore_ascii_case("--wf-udp=all") { *arg = "--wf-udp=443".into(); }
    }
    ensure_argument_lists(&lists, &args)?;
    let bin_dir = ensure_bin_dependencies(&root).map_err(|error| { log(&app, &error, "error"); error })?;
    let exe = bin_dir.join("winws.exe");
    {
        let mut guard = state
            .child
            .lock()
            .map_err(|_| "РћС€РёР±РєР° СЃРѕСЃС‚РѕСЏРЅРёСЏ РїСЂРѕС†РµСЃСЃР°".to_string())?;
        if let Some(mut old) = guard.take() {
            let _ = old.kill();
            let _ = old.wait();
            crate::tray::update_tray_icon(&app, false);
        }
    }
    log(&app, format!("Р—Р°РїСѓСЃРє winws.exe: {strategy}"), "info");
    let mut command = Command::new(exe);
    command
        .args(&args)
        .current_dir(&bin_dir)
        .env("PATH", format!("{};{}", bin_dir.display(), std::env::var("PATH").unwrap_or_default()))
        .stdin(Stdio::null());
    crate::process_logs::pipe_output(&mut command);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("РќРµ СѓРґР°Р»РѕСЃСЊ Р·Р°РїСѓСЃС‚РёС‚СЊ winws.exe: {e}"))?;
    let pid = child.id();
    let capture = match crate::process_logs::attach(&app, &mut child) {
        Ok(capture) => capture,
        Err(error) => { let _ = child.kill(); let _ = child.wait(); return Err(error); }
    };
    *state
        .child
        .lock()
        .map_err(|_| "РћС€РёР±РєР° СЃРѕСЃС‚РѕСЏРЅРёСЏ РїСЂРѕС†РµСЃСЃР°".to_string())? = Some(child);
    crate::tray::update_tray_icon(&app, true);
    *state.watchdog_spec.lock().map_err(|_| "РћС€РёР±РєР° СЃРѕСЃС‚РѕСЏРЅРёСЏ watchdog".to_string())? = Some(WatchdogSpec { bin_dir, args, strategy: strategy.clone() });
    *state.active_strategy.lock().map_err(|_| "Ошибка состояния стратегии".to_string())? = Some(strategy);
    let monitor_app = app.clone();
    std::thread::spawn(move || {
        use tauri::Manager;
        loop {
            std::thread::sleep(std::time::Duration::from_millis(250));
            let state = monitor_app.state::<ZapretState>();
            let mut guard = match state.child.lock() { Ok(guard) => guard, Err(_) => break };
            match guard.as_mut() {
                Some(child) if child.id() == pid => match child.try_wait() {
                    Ok(Some(status)) => { guard.take(); drop(guard); crate::tray::update_tray_icon(&monitor_app, false); capture.clone().join(); crate::process_logs::report_exit(&monitor_app, pid, &status); let lines = capture.snapshot(); for line in lines.iter().rev().take(8).rev() { log(&monitor_app, format!("[{}] {}", line.stream, line.message), "warn"); } break; }
                    Ok(None) => {},
                    Err(error) => { log(&monitor_app, format!("РћС€РёР±РєР° РїСЂРѕРІРµСЂРєРё winws PID {pid}: {error}"), "warn"); break; }
                },
                _ => break,
            }
        }
    });
    log(&app, format!("winws.exe Р°РєС‚РёРІРµРЅ, PID {pid}"), "ok");
    Ok(RuntimeStatus {
        active: true,
        pid: Some(pid),
    })
}
#[tauri::command]
pub fn set_active_strategy(path: String, state: State<'_, ZapretState>) -> Result<(), String> {
    if path.trim().is_empty() { return Err("Стратегия не может быть пустой".into()); }
    *state.active_strategy.lock().map_err(|_| "Ошибка состояния стратегии".to_string())? = Some(path);
    Ok(())
}

#[tauri::command]
pub fn stop_zapret(app: AppHandle, state: State<'_, ZapretState>) -> Result<RuntimeStatus, String> {
    let _operation = state
        .operation
        .try_lock()
        .map_err(|_| "Р”СЂСѓРіР°СЏ РѕРїРµСЂР°С†РёСЏ СѓРїСЂР°РІР»РµРЅРёСЏ РїСЂРѕС†РµСЃСЃРѕРј СѓР¶Рµ РІС‹РїРѕР»РЅСЏРµС‚СЃСЏ".to_string())?;
    *state.watchdog_spec.lock().map_err(|_| "РћС€РёР±РєР° СЃРѕСЃС‚РѕСЏРЅРёСЏ watchdog".to_string())? = None;
    let mut guard = state
        .child
        .lock()
        .map_err(|_| "РћС€РёР±РєР° СЃРѕСЃС‚РѕСЏРЅРёСЏ РїСЂРѕС†РµСЃСЃР°".to_string())?;
    if let Some(mut child) = guard.take() {
        let pid = child.id();
        let _ = child.kill();
        let _ = child.wait();
        crate::tray::update_tray_icon(&app, false);
        log(&app, format!("winws.exe РѕСЃС‚Р°РЅРѕРІР»РµРЅ, PID {pid}"), "warn");
    }
    Ok(RuntimeStatus {
        active: false,
        pid: None,
    })
}
#[tauri::command]
pub fn get_runtime_status(state: State<'_, ZapretState>) -> Result<RuntimeStatus, String> {
    let mut guard = state
        .child
        .lock()
        .map_err(|_| "РћС€РёР±РєР° СЃРѕСЃС‚РѕСЏРЅРёСЏ РїСЂРѕС†РµСЃСЃР°".to_string())?;
    if let Some(child) = guard.as_mut() {
        if child.try_wait().map_err(|e| e.to_string())?.is_none() {
            return Ok(RuntimeStatus {
                active: true,
                pid: Some(child.id()),
            });
        }
        // The monitor owns exit reporting and reaps the finished child.
        return Ok(RuntimeStatus { active: false, pid: None });
    }
    Ok(RuntimeStatus {
        active: false,
        pid: None,
    })
}

const LISTS: [&str; 3] = [
    "list-general-user.txt",
    "list-exclude-user.txt",
    "ipset-exclude-user.txt",
];
#[tauri::command]
pub fn get_lists(app: AppHandle) -> Result<Vec<ListFile>, String> {
    let root = crate::commands::core_path(&app).join("lists");
    Ok(LISTS
        .iter()
        .map(|name| ListFile {
            name: (*name).into(),
            content: fs::read_to_string(root.join(name)).unwrap_or_default(),
        })
        .collect())
}
#[tauri::command]
pub fn save_list(app: AppHandle, state: State<'_, ZapretState>, name: String, content: String) -> Result<(), String> {
    let _operation = state.operation.try_lock().map_err(|_| "Р”СЂСѓРіР°СЏ РѕРїРµСЂР°С†РёСЏ СЏРґСЂР° СѓР¶Рµ РІС‹РїРѕР»РЅСЏРµС‚СЃСЏ".to_string())?;
    if !LISTS.contains(&name.as_str()) {
        return Err("РќРµРґРѕРїСѓСЃС‚РёРјС‹Р№ С„Р°Р№Р» СЃРїРёСЃРєР°".into());
    }
    let root = crate::commands::core_path(&app).join("lists");
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    fs::write(root.join(name), content).map_err(|e| e.to_string())
}
