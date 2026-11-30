//! The tag review window: opened when a game session ends with screenshots,
//! or from the tray. It is a normal window (taskbar, no hide on blur) that
//! the page itself closes through `finish_review`.

use lakta_core::engine::Outcome;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::state::{AppState, lock};
use crate::window;

const LABEL: &str = "review";
const WIDTH: f64 = 960.0;
const HEIGHT: f64 = 640.0;

/// The session whose review should open for this outcome: only a session
/// that ended with at least one screenshot.
pub fn session_to_review(outcome: &Outcome) -> Option<i64> {
    match outcome {
        Outcome::GameSessionEnded { id, screenshots } if *screenshots >= 1 => Some(*id),
        _ => None,
    }
}

/// The page for a session; `None` asks for the latest.
pub fn page(session: Option<i64>) -> String {
    match session {
        Some(id) => format!("review.html?session={id}"),
        None => "review.html".to_owned(),
    }
}

/// Whether the window may take focus. A game still in front keeps it: the
/// review then appears behind it, in the taskbar.
pub fn takes_focus(game_in_front: bool) -> bool {
    !game_in_front
}

/// Opens (or navigates) the review from any thread. Window creation must
/// not run on the main thread's event handlers, so this hops to its own.
pub fn open_soon(app: &AppHandle, session: Option<i64>, from_user: bool) {
    let app = app.clone();
    std::thread::spawn(move || open(&app, session, from_user));
}

fn open(app: &AppHandle, session: Option<i64>, from_user: bool) {
    // From the tray the user asked, so focus is theirs to give. After a game
    // ends, another game may be in front.
    let game_in_front = app
        .try_state::<AppState>()
        .is_some_and(|state| lock(&state.status).state == "game");
    let focus = from_user || takes_focus(game_in_front);
    let url = page(session);

    if let Some(existing) = app.get_webview_window(LABEL) {
        match existing.url() {
            Ok(mut current) => {
                // Navigate in place: the page reads its session from the URL.
                let (path, query) = url.split_once('?').unwrap_or((url.as_str(), ""));
                current.set_path(path);
                current.set_query((!query.is_empty()).then_some(query));
                let _ = existing.navigate(current);
            }
            Err(error) => eprintln!("review: {error}"),
        }
        let _ = existing.unminimize();
        let _ = existing.show();
        if focus {
            let _ = existing.set_focus();
        }
        return;
    }
    match create(app, &url, focus) {
        Ok(_) => {}
        Err(error) => eprintln!("review: {error}"),
    }
}

fn create(app: &AppHandle, url: &str, focus: bool) -> tauri::Result<WebviewWindow> {
    let data_dir = app
        .try_state::<AppState>()
        .map(|state| state.data_dir.join("WebView2"));
    let title = app.try_state::<AppState>().map_or_else(
        || "Lakta".to_owned(),
        |state| state.strings.get("tray.name").to_owned(),
    );
    let mut builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(url.into()))
        .title(title)
        .inner_size(WIDTH, HEIGHT)
        .min_inner_size(640.0, 480.0)
        .center()
        .decorations(false)
        .shadow(true)
        .skip_taskbar(false)
        .visible(true)
        .focused(focus)
        .zoom_hotkeys_enabled(false)
        .devtools(cfg!(debug_assertions));
    if let Some(dir) = data_dir {
        builder = builder.data_directory(dir);
    }
    let window = builder.build()?;
    // Unlike the search window, nothing hides this one on losing focus.
    window::style(&window);
    Ok(window)
}

/// Closes and destroys the review window, if open.
pub fn close(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_with_screenshots_opens_the_review() {
        let ended = Outcome::GameSessionEnded {
            id: 7,
            screenshots: 3,
        };
        assert_eq!(session_to_review(&ended), Some(7));
    }

    #[test]
    fn a_session_without_screenshots_does_not() {
        let ended = Outcome::GameSessionEnded {
            id: 7,
            screenshots: 0,
        };
        assert_eq!(session_to_review(&ended), None);
    }

    #[test]
    fn other_outcomes_do_not() {
        assert_eq!(
            session_to_review(&Outcome::Removed(std::path::PathBuf::from("a.png"))),
            None
        );
    }

    #[test]
    fn the_page_names_the_session() {
        assert_eq!(page(Some(12)), "review.html?session=12");
        assert_eq!(page(None), "review.html");
    }

    #[test]
    fn a_game_in_front_keeps_focus() {
        assert!(!takes_focus(true));
        assert!(takes_focus(false));
    }
}
