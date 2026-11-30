use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf, sync::Mutex};
use tauri::{AppHandle, Emitter, State};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile { pub id: String, pub name: String, pub description: String, pub strategy_path: String, pub game_filter: bool, pub extra_args: Vec<String> }
#[derive(Default)] pub struct ProfilesState(pub Mutex<Vec<Profile>>);
fn path() -> PathBuf { std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("." )).join("ZapretControl").join("profiles.json") }
fn defaults() -> Vec<Profile> { vec![
 Profile { id:"youtube-discord".into(), name:"YouTube/Discord".into(), description:"Стандартная стратегия для медиа и общения".into(), strategy_path:"general.bat".into(), game_filter:false, extra_args:vec![] },
 Profile { id:"games".into(), name:"Игры".into(), description:"Минимальный пинг и игровой фильтр".into(), strategy_path:"general.bat".into(), game_filter:true, extra_args:vec![] },
 Profile { id:"compatibility".into(), name:"Максимальная совместимость".into(), description:"Агрессивная стратегия для сложных сетей".into(), strategy_path:"general (ALT).bat".into(), game_filter:false, extra_args:vec![] },
] }
pub fn load(state: &ProfilesState) {
    let mut list = fs::read_to_string(path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(defaults);
    if let Some(games) = list.iter_mut().find(|profile| profile.id == "games") {
        if games.strategy_path == "general_mikrotik.bat" {
            games.strategy_path = "general.bat".to_string();
        }
    }
    if let Ok(mut profiles) = state.0.lock() {
        *profiles = list;
    }
}
#[tauri::command] pub fn get_profiles(state: State<'_, ProfilesState>) -> Result<Vec<Profile>,String>{state.0.lock().map(|x|x.clone()).map_err(|e|e.to_string())}
#[tauri::command] pub fn save_profiles(profiles: Vec<Profile>, state: State<'_, ProfilesState>) -> Result<(),String>{ if let Some(p)=path().parent(){fs::create_dir_all(p).map_err(|e|e.to_string())?;} fs::write(path(),serde_json::to_vec_pretty(&profiles).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?; *state.0.lock().map_err(|e|e.to_string())?=profiles; Ok(()) }
#[tauri::command]
pub fn apply_profile(app: AppHandle, id: String, state: State<'_, ProfilesState>, zapret: State<'_, crate::zapret::ZapretState>) -> Result<crate::zapret::RuntimeStatus, String> {
    let profile = state.0.lock().map_err(|e| e.to_string())?.iter().find(|profile| profile.id == id).cloned().ok_or("??????? ?? ??????")?;
    let root = crate::commands::core_path(&app);
    if !root.join(&profile.strategy_path).is_file() { return Err("????????? ?? ???????, ???????? ?????? ? ?????????? ???????".to_string()); }
    let was_active = crate::zapret::get_runtime_status(zapret.clone())?.active;
    if was_active {
        let _ = crate::zapret::stop_zapret(app.clone(), zapret.clone())?;
        let _ = app.emit("terminal-log", serde_json::json!({"message": "??????? ????????, winws ???????????????...", "level": "info"}));
        std::thread::sleep(std::time::Duration::from_millis(700));
    }
    let marker = root.join("utils").join("game_filter.enabled");
    if profile.game_filter { std::fs::create_dir_all(marker.parent().unwrap()).map_err(|e| e.to_string())?; std::fs::write(marker, "mode=all
tcp=80,443
udp=443
").map_err(|e| e.to_string())?; } else if marker.exists() { let _ = std::fs::remove_file(marker); }
    *zapret.active_strategy.lock().map_err(|e| e.to_string())? = Some(profile.strategy_path.clone());
    crate::zapret::start_zapret(app, zapret, profile.strategy_path)
}

