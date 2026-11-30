use crate::zapret::ZapretState;
use tauri::{
    image::Image,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    App, AppHandle, Manager, Runtime,
};

const TRAY_ID: &str = "main-tray";
const ACTIVE_ICON: &[u8] = include_bytes!("../icons/tray-active.png");
const INACTIVE_ICON: &[u8] = include_bytes!("../icons/tray-inactive.png");

pub fn update_tray_icon<R: Runtime>(app: &AppHandle<R>, active: bool) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let bytes = if active { ACTIVE_ICON } else { INACTIVE_ICON };
        match Image::from_bytes(bytes).and_then(|icon| tray.set_icon(Some(icon))) {
            Ok(()) => {}
            Err(error) => eprintln!("Failed to update tray icon: {error}"),
        }
    }
}

fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        if let Err(error) = window.show() { eprintln!("Failed to show main window: {error}"); return; }
        if let Err(error) = window.unminimize() { eprintln!("Failed to restore main window: {error}"); }
        if let Err(error) = window.set_focus() { eprintln!("Failed to focus main window: {error}"); }
    } else { eprintln!("Cannot restore main window: window 'main' not found"); }
}

pub fn shutdown<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<ZapretState>();
    let _operation = state.operation.lock().unwrap_or_else(|p| p.into_inner());
    let mut child = state.child.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(mut child) = child.take() {
        let pid = child.id();
        if let Err(error) = child.kill() { eprintln!("Failed to stop owned winws.exe (PID {pid}): {error}"); }
        if let Err(error) = child.wait() { eprintln!("Failed to reap owned winws.exe (PID {pid}): {error}"); }
    }
    update_tray_icon(app, false);
}

pub fn setup<R: Runtime>(app: &mut App<R>) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "tray-open", "Открыть", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "tray-quit", "Выход", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    let icon = Image::from_bytes(INACTIVE_ICON)?;
    // Tauri v2 accepts the tooltip as a UTF-8 Rust String and converts it to the
    // native wide Windows string internally. Do not pass it through ANSI/CP1251.
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip(String::from("Запрет GUI"))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() { "tray-open" => show_main_window(app), "tray-quit" => app.exit(0), _ => {} })
        .on_tray_icon_event(|tray, event| { if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event { show_main_window(tray.app_handle()); } })
        .build(app)?;
    Ok(())
}