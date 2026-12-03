//! What the commands, the protocol, the tray and the hotkey share.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use lakta_core::engine::{Searcher, Tagger};
use lakta_windows::hotkey::Listener;

use crate::indexer;
use crate::progress::StatusDto;
use crate::settings::Settings;
use crate::strings::Strings;

/// The registered global shortcut, if any.
#[derive(Default)]
pub struct Shortcut {
    /// Held so the shortcut stays registered; dropping it releases it.
    pub listener: Option<Listener>,
    /// The shortcut's name, such as `Win+Shift+F`, while it is registered.
    pub label: Option<String>,
}

/// The app's shared state, managed by Tauri.
pub struct AppState {
    pub data_dir: PathBuf,
    /// The window's own read connection (search, recent, marks).
    pub searcher: Mutex<Searcher>,
    /// A second one for the `lakta` protocol, so loading pictures never
    /// waits behind a search.
    pub picture_searcher: Mutex<Searcher>,
    /// Adds and removes tags on its own connection (the indexer owns the engine).
    pub tagger: Mutex<Tagger>,
    pub settings: Mutex<Settings>,
    pub status: Mutex<StatusDto>,
    pub indexer: indexer::Handle,
    pub strings: Strings,
    /// The language the window and tray speak (see `effective_language`).
    pub language: String,
    /// The language setting this run started with: a different one now
    /// means a restart is needed.
    pub started_language_setting: String,
    /// The folders read when the user has not chosen any (Screenshots and
    /// Captures), or `LAKTA_FOLDERS`.
    pub default_folders: Vec<PathBuf>,
    /// `LAKTA_FOLDERS` sets the folders: the folder settings are read-only.
    pub folders_from_env: bool,
    pub no_ocr: bool,
    /// `settings.json` was broken at startup (and kept aside).
    pub settings_broken: bool,
    pub windows_build: u32,
    /// Labels of the windows whose Acrylic backdrop took; the page paints
    /// itself translucent only there.
    pub backdrop: Mutex<HashSet<String>>,
    pub shortcut: Mutex<Shortcut>,
    /// When the search window was last shown, to tell its own focus
    /// changes from a click outside.
    pub shown_at: Mutex<Option<Instant>>,
    /// The last screenshot taken in a game and when, for the hotkey.
    pub last_shot: Mutex<Option<(i64, Instant)>>,
    /// The screenshot the quick-tag box was opened for.
    pub quick_shot: Mutex<Option<i64>>,
    /// The window that had the focus when the quick-tag box opened (0: none).
    pub quick_return: Mutex<isize>,
    /// The in-game hint window, if Windows made one.
    pub hint: Option<lakta_windows::hint::Hint>,
}

impl AppState {
    pub fn settings_path(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    pub fn thumbs_dir(&self) -> PathBuf {
        self.data_dir.join("thumbs")
    }
}

/// A poisoned lock means another thread panicked while holding it; the data
/// is still the best we have, so keep going.
pub fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
