mod autoselect;
mod commands;
mod github;
mod network;
mod process_logs;
mod tray;
mod tg_proxy;
mod tg_logging;
mod zapret;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(commands::CoreState::default())
        .manage(zapret::ZapretState::default())
        .manage(tg_proxy::TgProxyState::default())
        .setup(|app| {
            tray::setup(app)?;
            zapret::start_watchdog(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::check_core_status,
            commands::download_or_update_core,
            commands::get_strategies,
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
                tray::shutdown(app_handle);
                tg_proxy::shutdown(&app_handle.state::<tg_proxy::TgProxyState>());
            }
        });
}
