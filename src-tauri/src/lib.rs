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
            app.global_shortcut().on_shortcut("CTRL+ALT+Z", move |app, _, event| { if event.state == ShortcutState::Pressed { let _ = app.emit("global-shortcut", "toggle"); } })?;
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
