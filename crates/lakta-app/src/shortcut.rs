//! The global shortcut: registering it, and offering free ones when the
//! configured one is taken.

use lakta_windows::hotkey::{self, Hotkey};
use tauri::{AppHandle, Manager};

use crate::settings::parse_hotkey;
use crate::state::{AppState, lock};
use crate::{quicktag, tray};

/// Shortcuts offered when the configured one is taken. Win+Shift+letter
/// combinations are mostly unused by Windows itself; each is checked with
/// `is_available` before it is offered.
const CANDIDATES: [&str; 4] = ["Win+Shift+F", "Win+Shift+Y", "Win+Shift+K", "Win+Shift+J"];

/// Registers `hotkey` so pressing it opens quick tag or search. `false` if
/// another app owns it.
pub fn register(app: &AppHandle, hotkey: Hotkey) -> bool {
    let Some(state) = app.try_state::<AppState>() else {
        return false;
    };
    let mut shortcut = lock(&state.shortcut);
    // Release the old one first: it may be the same shortcut.
    shortcut.listener = None;
    shortcut.label = None;
    let handle = app.clone();
    let Some(listener) = hotkey::listen(hotkey, move || quicktag::on_hotkey(&handle)) else {
        return false;
    };
    shortcut.listener = Some(listener);
    shortcut.label = Some(hotkey.label());
    true
}

/// The candidates that are free on this PC right now, other than `taken`.
pub fn free_candidates(taken: &str) -> Vec<String> {
    CANDIDATES
        .iter()
        .filter(|label| !label.eq_ignore_ascii_case(taken))
        .filter_map(|label| parse_hotkey(label))
        .filter(|hotkey| hotkey::is_available(*hotkey))
        .map(|hotkey| hotkey.label())
        .collect()
}

/// The user picked `label` in the tray's Shortcut menu: register and keep it.
pub fn pick(app: &AppHandle, label: &str) {
    let Some(hotkey) = parse_hotkey(label) else {
        return;
    };
    if !register(app, hotkey) {
        // Taken in the meantime: the menu stays so they can pick another.
        return;
    }
    if let Some(state) = app.try_state::<AppState>() {
        let mut settings = lock(&state.settings);
        settings.hotkey = hotkey.label();
        if let Err(error) = settings.save(&state.settings_path()) {
            eprintln!("could not save settings: {error}");
        }
    }
    tray::shortcut_registered(app);
}
