//! The in-game helpers: the hotkey's choice between quick tag and search,
//! the quick-tag window, and the hint shown after a screenshot in a game.

use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{
    AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

use crate::commands::{HitDto, hit_dto};
use crate::state::{AppState, lock};
use crate::strings::Strings;
use crate::window;

const LABEL: &str = "quicktag";
const WIDTH: f64 = 520.0;
const HEIGHT: f64 = 220.0;

/// How long after a screenshot taken in a game the hotkey still opens quick
/// tag.
const QUICK_TAG_WINDOW: Duration = Duration::from_secs(60);

/// What the hotkey opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// The quick-tag box for this screenshot.
    QuickTag(i64),
    Search,
}

/// Quick tag when a game is in front and its last screenshot is under 60
/// seconds old; search otherwise.
pub fn route(in_game: bool, last_shot: Option<(i64, Instant)>, now: Instant) -> Route {
    match last_shot {
        Some((id, at)) if in_game && now.saturating_duration_since(at) < QUICK_TAG_WINDOW => {
            Route::QuickTag(id)
        }
        _ => Route::Search,
    }
}

/// What pressing the hotkey does now. Runs on the hotkey's own thread.
pub fn on_hotkey(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let in_game = lock(&state.status).state == "game";
    let last_shot = *lock(&state.last_shot);
    match route(in_game, last_shot, Instant::now()) {
        Route::QuickTag(id) => show(app, id),
        Route::Search => window::show(app),
    }
}

/// The hint's two lines, or `None` when it must not show: it is turned off,
/// or no shortcut is registered (it would name a key that does nothing).
pub fn hint_text(
    strings: &Strings,
    enabled: bool,
    hotkey: Option<&str>,
) -> Option<(String, String)> {
    let hotkey = hotkey.filter(|_| enabled)?;
    Some((
        strings.get("hint.saved").to_owned(),
        strings.format("hint.tag", &[("hotkey", hotkey)]),
    ))
}

/// A screenshot was just taken in a game: it is the one quick tag will open
/// for, and the hint tells the player so. Only the id is kept or logged.
pub fn taken_in_game(app: &AppHandle, id: i64) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    *lock(&state.last_shot) = Some((id, Instant::now()));
    let enabled = lock(&state.settings).game_hint;
    let label = lock(&state.shortcut).label.clone();
    let Some((first, second)) = hint_text(&state.strings, enabled, label.as_deref()) else {
        return;
    };
    if let Some(hint) = &state.hint {
        let rtl = state.language.to_ascii_lowercase().starts_with("ar");
        hint.show(&first, &second, rtl);
    }
    eprintln!("screenshot {id} taken in game");
}

/// Shows (creating it first if needed) the quick-tag box for screenshot `id`
/// and focuses it: the user just pressed the hotkey. The window that had the
/// focus is remembered so closing can give it back.
fn show(app: &AppHandle, id: i64) {
    let Some(window) = app.get_webview_window(LABEL).or_else(|| {
        create(app)
            .map_err(|error| eprintln!("quick tag: {error}"))
            .ok()
    }) else {
        return;
    };
    if let Some(state) = app.try_state::<AppState>() {
        // Only the first time: showing again over the visible box would
        // remember the box itself.
        if !window.is_visible().unwrap_or(false) {
            *lock(&state.quick_return) = lakta_windows::focus::foreground_window();
        }
        *lock(&state.quick_shot) = Some(id);
        *lock(&state.shown_at) = Some(Instant::now());
    }
    window::place(app, &window);
    window::refresh_theme(app, &window);
    let _ = window.show();
    let _ = window.set_focus();
    let _ = app.emit_to(LABEL, "quick-tag", ());
    eprintln!("quick tag opened for screenshot {id}");
}

fn create(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let data_dir = app
        .try_state::<AppState>()
        .map(|state| state.data_dir.join("WebView2"));
    let mut builder =
        WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("quicktag.html".into()))
            .additional_browser_args(window::BROWSER_ARGS)
            .transparent(window::backdrop_wanted(app))
            .title("Lakta")
            .inner_size(WIDTH, HEIGHT)
            .resizable(false)
            .decorations(false)
            .shadow(true)
            .skip_taskbar(true)
            .always_on_top(true)
            .visible(false)
            .focused(true)
            .zoom_hotkeys_enabled(false)
            .devtools(cfg!(debug_assertions));
    if let Some(dir) = data_dir {
        builder = builder.data_directory(dir);
    }
    let window = builder.build()?;
    window::style(&window);
    window::apply_backdrop(app, &window);

    let handle = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Focused(false) = event {
            let settled = handle.try_state::<AppState>().is_none_or(|state| {
                lock(&state.shown_at).is_none_or(|shown| shown.elapsed() >= window::FOCUS_SETTLE)
            });
            if settled {
                // Clicked away: the user chose where the focus goes.
                hide(&handle);
            }
        }
    });
    Ok(window)
}

fn hide(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.hide();
    }
}

/// Hides the box and gives the focus back to the window that had it.
pub fn close(app: &AppHandle) {
    hide(app);
    if let Some(state) = app.try_state::<AppState>() {
        let previous = std::mem::take(&mut *lock(&state.quick_return));
        lakta_windows::focus::restore_foreground(previous);
    }
}

/// Hides the box and opens search (`Ctrl+F` in the box).
pub fn search_instead(app: &AppHandle) {
    hide(app);
    if let Some(state) = app.try_state::<AppState>() {
        // Search takes the focus itself; nothing to give back.
        *lock(&state.quick_return) = 0;
    }
    window::show_soon(app);
}

/// The reply to `quickTag()`.
#[derive(Debug, Serialize)]
pub struct QuickTagDto {
    shot: HitDto,
    suggestions: Vec<String>,
}

/// The box's data for the screenshot it was opened for; `None` when that
/// screenshot is gone or nothing opened it.
pub fn current(state: &AppState) -> Result<Option<QuickTagDto>, String> {
    let Some(id) = *lock(&state.quick_shot) else {
        return Ok(None);
    };
    let tagger = lock(&state.tagger);
    let Some(hit) = tagger.shot(id).map_err(|error| error.to_string())? else {
        return Ok(None);
    };
    let suggestions = tagger.suggestions(id).map_err(|error| error.to_string())?;
    drop(tagger);
    let modified = lock(&state.searcher)
        .screenshot(id)
        .ok()
        .flatten()
        .map_or(0, |screenshot| screenshot.modified);
    Ok(Some(QuickTagDto {
        shot: hit_dto(hit, modified),
        suggestions,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot(secs_ago: u64, now: Instant) -> Option<(i64, Instant)> {
        Some((7, now - Duration::from_secs(secs_ago)))
    }

    #[test]
    fn a_screenshot_59_seconds_ago_in_a_game_opens_quick_tag() {
        let now = Instant::now() + Duration::from_secs(100);
        assert_eq!(route(true, shot(59, now), now), Route::QuickTag(7));
    }

    #[test]
    fn a_screenshot_61_seconds_ago_opens_search() {
        let now = Instant::now() + Duration::from_secs(100);
        assert_eq!(route(true, shot(61, now), now), Route::Search);
    }

    #[test]
    fn outside_a_game_the_hotkey_opens_search() {
        let now = Instant::now() + Duration::from_secs(100);
        assert_eq!(route(false, shot(5, now), now), Route::Search);
    }

    #[test]
    fn without_a_screenshot_the_hotkey_opens_search() {
        assert_eq!(route(true, None, Instant::now()), Route::Search);
    }

    #[test]
    fn the_hint_names_the_hotkey() {
        let strings = Strings::for_language("en-US");
        assert_eq!(
            hint_text(&strings, true, Some("Win+Shift+F")),
            Some((
                "Screenshot saved".to_owned(),
                "Win+Shift+F to tag it".to_owned()
            ))
        );
    }

    #[test]
    fn no_hint_when_turned_off_or_without_a_shortcut() {
        let strings = Strings::for_language("en-US");
        assert_eq!(hint_text(&strings, false, Some("Win+Shift+F")), None);
        assert_eq!(hint_text(&strings, true, None), None);
    }
}
