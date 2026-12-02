//! The Settings window: opened from the tray, or by a second launch with
//! `--settings`. Unlike the search window it has Windows' own title bar and a
//! taskbar button, and closing it destroys it.

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::state::AppState;
use crate::window;

/// The window's label, also named in `capabilities/default.json`.
pub const LABEL: &str = "settings";
const WIDTH: f64 = 760.0;
const HEIGHT: f64 = 560.0;

/// Whether a launch's arguments ask for the Settings window.
pub fn wants_settings(args: &[String]) -> bool {
    args.iter().any(|arg| arg == "--settings")
}

/// Opens the window from any thread. Window creation must not run on the
/// main thread's event handlers (it can deadlock on Windows), so this always
/// hops to a thread of its own.
pub fn open_soon(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || open(&app));
}

/// Shows the window, creating it first if needed; an open one is focused.
pub fn open(app: &AppHandle) {
    if let Some(existing) = app.get_webview_window(LABEL) {
        let _ = existing.unminimize();
        let _ = existing.show();
        let _ = existing.set_focus();
        return;
    }
    if let Err(error) = create(app) {
        eprintln!("settings: {error}");
    }
}

fn create(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let state = app.try_state::<AppState>();
    let data_dir = state.as_ref().map(|state| state.data_dir.join("WebView2"));
    let title = state.as_ref().map_or_else(
        || "Lakta".to_owned(),
        |state| state.strings.get("settings.windowTitle").to_owned(),
    );
    let mut builder =
        WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("settings.html".into()))
            .additional_browser_args(window::BROWSER_ARGS)
            .title(title)
            .inner_size(WIDTH, HEIGHT)
            .min_inner_size(600.0, 440.0)
            .center()
            .decorations(true)
            .skip_taskbar(false)
            .visible(true)
            .focused(true)
            .zoom_hotkeys_enabled(false)
            .devtools(cfg!(debug_assertions));
    if let Some(dir) = data_dir {
        builder = builder.data_directory(dir);
    }
    let window = builder.build()?;
    window::style(&window);
    // A new window from a background app can open behind the one in front.
    let _ = window.set_focus();
    Ok(window)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn a_launch_with_the_settings_flag_wants_the_settings_window() {
        assert!(wants_settings(&args(&["lakta-app.exe", "--settings"])));
        assert!(wants_settings(&args(&[
            "lakta-app.exe",
            "--x",
            "--settings"
        ])));
    }

    #[test]
    fn other_launches_want_the_search_window() {
        assert!(!wants_settings(&args(&["lakta-app.exe"])));
        assert!(!wants_settings(&args(&["lakta-app.exe", "--setting"])));
        assert!(!wants_settings(&[]));
    }
}
