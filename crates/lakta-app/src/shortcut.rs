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

/// Puts `started` in `slot`, dropping what was there only if there is
/// something to put: a shortcut that can't be registered leaves the old
/// one working.
fn replace_if_started<T>(slot: &mut Option<T>, started: Option<T>) -> bool {
    match started {
        Some(new) => {
            *slot = Some(new);
            true
        }
        None => false,
    }
}

/// Switches to `hotkey` while the current shortcut stays registered, so that
/// if another app owns the new one, nothing is lost. `false` if it couldn't
/// be registered.
pub fn change(app: &AppHandle, hotkey: Hotkey) -> bool {
    let Some(state) = app.try_state::<AppState>() else {
        return false;
    };
    let mut shortcut = lock(&state.shortcut);
    if shortcut.label.as_deref() == Some(hotkey.label().as_str()) {
        return true;
    }
    let handle = app.clone();
    let started = hotkey::listen(hotkey, move || quicktag::on_hotkey(&handle));
    if !replace_if_started(&mut shortcut.listener, started) {
        return false;
    }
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
    if let Some(hotkey) = parse_hotkey(label) {
        // Taken in the meantime: the menu stays so they can pick another.
        set(app, hotkey);
    }
}

/// Registers `hotkey` in place of the current shortcut, then saves it and
/// shows it in the tray. `false` (and nothing changed) if another app owns it.
pub fn set(app: &AppHandle, hotkey: Hotkey) -> bool {
    if !change(app, hotkey) {
        return false;
    }
    if let Some(state) = app.try_state::<AppState>() {
        let mut settings = lock(&state.settings);
        settings.hotkey = hotkey.label();
        if let Err(error) = settings.save(&state.settings_path()) {
            eprintln!("could not save settings: {error}");
        }
    }
    tray::shortcut_registered(app);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records when it is dropped, like a registered shortcut releasing it.
    struct Released<'a>(&'a std::cell::Cell<bool>);

    impl Drop for Released<'_> {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }

    #[test]
    fn a_shortcut_that_cannot_be_registered_leaves_the_old_one_working() {
        let released = std::cell::Cell::new(false);
        let mut slot = Some(Released(&released));

        assert!(!replace_if_started(&mut slot, None));

        assert!(slot.is_some());
        assert!(!released.get(), "the old shortcut was released");
    }

    #[test]
    fn a_new_shortcut_replaces_the_old_one_and_releases_it() {
        let (old, new) = (std::cell::Cell::new(false), std::cell::Cell::new(false));
        let mut slot = Some(Released(&old));

        assert!(replace_if_started(&mut slot, Some(Released(&new))));

        assert!(old.get(), "the old shortcut is released");
        assert!(!new.get());
        assert!(slot.is_some());
    }

    #[test]
    fn a_shortcut_can_be_set_when_there_was_none() {
        let released = std::cell::Cell::new(false);
        let mut slot: Option<Released<'_>> = None;

        assert!(replace_if_started(&mut slot, Some(Released(&released))));
        assert!(slot.is_some());
    }
}
