use crate::zapret::ZapretState;
use tauri::{
    image::Image,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    App, AppHandle, Manager, Runtime,
};

fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        if let Err(error) = window.show() {
            eprintln!("Failed to show main window: {error}");
            return;
        }
        if let Err(error) = window.unminimize() {
            eprintln!("Failed to restore main window: {error}");
        }
        if let Err(error) = window.set_focus() {
            eprintln!("Failed to focus main window: {error}");
        }
    } else {
        eprintln!("Cannot restore main window: window 'main' not found");
    }
}

/// Stop only the process owned by this application.
///
/// The operation mutex is acquired first, just like the start/stop commands. This
/// makes shutdown wait for an active auto-selection run: a candidate is either
/// dropped by the worker or transferred to `ZapretState::child` before we inspect
/// it. We never search for or kill processes by name, so service and unrelated
/// winws.exe processes are left untouched.
pub fn shutdown<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<ZapretState>();
    let _operation = state
        .operation
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut child = state
        .child
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    if let Some(mut child) = child.take() {
        let pid = child.id();
        if let Err(error) = child.kill() {
            eprintln!("Failed to stop owned winws.exe (PID {pid}): {error}");
        }
        if let Err(error) = child.wait() {
            eprintln!("Failed to reap owned winws.exe (PID {pid}): {error}");
        }
    }
}

/// Initialize once from `Builder::setup`; the application retains the tray icon.
pub fn setup<R: Runtime>(app: &mut App<R>) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "tray-open", "Открыть", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "tray-quit", "Выход", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    // Embed the existing application icon so the tray also works in packaged builds.
    let icon = Image::from_bytes(include_bytes!("../icons/icon.ico"))?;

    TrayIconBuilder::with_id("main-tray")
        .icon(icon)
        .tooltip("Zapret GUI")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "tray-open" => show_main_window(app),
            "tray-quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}
