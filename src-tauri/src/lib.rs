mod autoselect;
mod commands;
mod github;
mod network;
mod process_logs;
mod profiles;
mod tray;
mod tg_proxy;
mod tg_logging;
use tauri::{Manager, Emitter};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
mod zapret;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(commands::CoreState::default())
        .manage(profiles::ProfilesState::default())
        .manage(zapret::ZapretState::default())
        .manage(tg_proxy::TgProxyState::default())
        .setup(|app| {
            profiles::load(&app.state::<profiles::ProfilesState>());
            app.global_shortcut().on_shortcut("CTRL+ALT+Z", move |app, _, event| {
                if event.state != ShortcutState::Pressed { return; }
                let app = app.clone();
                std::thread::spawn(move || {
                    let state = app.state::<zapret::ZapretState>();
                    let result = match zapret::get_runtime_status(state.clone()) {
                        Ok(status) if status.active => zapret::stop_zapret(app.clone(), state),
                        Ok(_) => {
                            let path = match state.active_strategy.lock() {
                                Ok(strategy) => strategy.clone(),
                                Err(_) => { let _ = app.emit("terminal-log", serde_json::json!({"message": "?????? ????????? ?????????", "level": "error"})); return; }
                            };
                            match path {
                                Some(path) if !path.trim().is_empty() => {
                                    let _ = app.emit("terminal-log", serde_json::json!({"message": format!("??????: ?????? ????????? {path}"), "level": "info"}));
                                    zapret::start_zapret(app.clone(), state, path)
                                }
                                _ => Err("????????? ?? ???????".to_string()),
                            }
                        }
                        Err(error) => Err(error),
                    };
                    if let Err(error) = result {
                        let _ = app.emit("terminal-log", serde_json::json!({"message": error, "level": "error"}));
                    }
                });
            })?;
            app.global_shortcut().on_shortcut("CTRL+ALT+D", move |app, _, event| { if event.state == ShortcutState::Pressed { if let Some(window) = app.get_webview_window("main") { let _ = window.is_visible().and_then(|visible| if visible { window.hide() } else { window.show() }); } } })?;
            app.global_shortcut().on_shortcut("CTRL+ALT+S", move |app, _, event| { if event.state == ShortcutState::Pressed { let _ = app.emit("global-shortcut", "next"); } })?;
            network::start_ping_monitor(app.handle().clone());
            tray::setup(app)?;
            zapret::start_watchdog(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::check_core_status,
            commands::download_or_update_core,
            commands::get_strategies,
            profiles::get_profiles,
            profiles::save_profiles,
            profiles::apply_profile,
            zapret::get_filter_state,
            zapret::set_filter_state,
            zapret::start_zapret,
            zapret::set_active_strategy,
            zapret::stop_zapret,
            zapret::get_runtime_status,
            zapret::get_watchdog_enabled,
            zapret::set_watchdog_enabled,
            zapret::get_lists,
            zapret::save_list,
            autoselect::auto_select_strategy,
            network::measure_ping,
            network::ping_host,
            network::diagnose_chain,
            network::update_ipset,
            network::flush_dns,
            network::clear_discord_cache,
            network::install_service,
            network::delete_service,
            network::get_service_status,
            tg_proxy::start_tg_proxy,
            tg_proxy::stop_tg_proxy,
            tg_proxy::get_tg_proxy_status,
            tg_proxy::open_tg_proxy_link
        ])
        .build(tauri::generate_context!())
        .expect("failed to build Zapret GUI")
        .run(|app_handle, event| {
            if let tauri::RunEvent::ExitRequested { .. } = event {
                // Wait for an in-flight start/stop/auto-selection operation, then
                // stop only the Child retained in ZapretState. No process lookup
                // by name is performed, so service/foreign winws instances stay
                // untouched.
                use tauri::Manager;
                app_handle.state::<zapret::ZapretState>().shutting_down.store(true, std::sync::atomic::Ordering::SeqCst);
                let _ = app_handle.global_shortcut().unregister_all();
                tray::shutdown(app_handle);
                tg_proxy::shutdown(&app_handle.state::<tg_proxy::TgProxyState>());
            }
        });
}
