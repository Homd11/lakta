//! The tag review window: opened when a game session ends with screenshots,
//! or from the tray. It is a normal window (taskbar, no hide on blur) that
//! the page itself closes through `finish_review`.

use std::sync::Mutex;
use std::time::Duration;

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

/// The latest ended session waiting for the player to leave their games.
static WAITING: Mutex<Option<i64>> = Mutex::new(None);

/// Opens the review for the latest session at once (`from_user`, the tray),
/// or, after a game ends, once no game is in front: a game keeps the screen,
/// and a review opened behind it would end up buried under other windows
/// (seen live). The latest session wins while waiting. Window creation must
/// not run on the main thread's event handlers, so this hops to its own.
pub fn open_soon(app: &AppHandle, session: Option<i64>, from_user: bool) {
    let app = app.clone();
    if from_user {
        std::thread::spawn(move || open(&app, session));
        return;
    }
    let Some(id) = session else { return };
    let already_waiting = lock(&WAITING).replace(id).is_some();
    if already_waiting {
        return;
    }
    std::thread::spawn(move || {
        while game_in_front(&app) {
            std::thread::sleep(Duration::from_secs(1));
        }
        let latest = lock(&WAITING).take();
        if let Some(id) = latest {
            open(&app, Some(id));
        }
    });
}

fn game_in_front(app: &AppHandle) -> bool {
    app.try_state::<AppState>()
        .is_some_and(|state| lock(&state.status).state == "game")
}

/// Sessions that ended while a review was open, oldest first: each opens
/// when the review before it closes.
static QUEUED: Mutex<Vec<i64>> = Mutex::new(Vec::new());

/// Adds session `id` to those waiting for the open review, once.
fn wait_turn(queue: &mut Vec<i64>, id: i64) {
    if !queue.contains(&id) {
        queue.push(id);
    }
}

fn open(app: &AppHandle, session: Option<i64>) {
    if let Some(existing) = app.get_webview_window(LABEL) {
        // Its page holds the tags being added until Save: moving it to
        // another session would lose them. A new session waits its turn.
        if let Some(id) = session {
            wait_turn(&mut lock(&QUEUED), id);
            eprintln!("review: session {id} waits for the open one");
        }
        let _ = existing.unminimize();
        let _ = existing.show();
        let _ = existing.set_focus();
        return;
    }
    if let Err(error) = create(app, &page(session)) {
        eprintln!("review: {error}");
    }
}

/// Opens the review of the next waiting session, once the closed window is
/// gone (its label must be free). On its own thread: window creation must
/// not run in an event handler.
fn open_next(app: &AppHandle) {
    let next = {
        let mut queue = lock(&QUEUED);
        (!queue.is_empty()).then(|| queue.remove(0))
    };
    let Some(id) = next else { return };
    let app = app.clone();
    std::thread::spawn(move || {
        for _ in 0..50 {
            if app.get_webview_window(LABEL).is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        open(&app, Some(id));
    });
}

fn create(app: &AppHandle, url: &str) -> tauri::Result<WebviewWindow> {
    let data_dir = app
        .try_state::<AppState>()
        .map(|state| state.data_dir.join("WebView2"));
    let title = app.try_state::<AppState>().map_or_else(
        || "Lakta".to_owned(),
        |state| state.strings.get("tray.name").to_owned(),
    );
    let mut builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(url.into()))
        .additional_browser_args(window::BROWSER_ARGS)
        .title(title)
        .inner_size(WIDTH, HEIGHT)
        .min_inner_size(640.0, 480.0)
        .center()
        .decorations(false)
        .shadow(true)
        .skip_taskbar(false)
        .visible(true)
        .focused(true)
        .zoom_hotkeys_enabled(false)
        .devtools(cfg!(debug_assertions));
    if let Some(dir) = data_dir {
        builder = builder.data_directory(dir);
    }
    let window = builder.build()?;
    // Saved, skipped or closed any other way: the next session's turn.
    let next = app.clone();
    window.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            open_next(&next);
        }
    });
    // Unlike the search window, nothing hides this one on losing focus.
    window::style(&window);
    // A new window from a background app is shown behind the one in front;
    // set_focus brings it forward (no game is in front by now).
    let _ = window.set_focus();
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
    fn sessions_wait_their_turn_once_each() {
        let mut queue = Vec::new();
        wait_turn(&mut queue, 7);
        wait_turn(&mut queue, 8);
        wait_turn(&mut queue, 7);

        assert_eq!(queue, vec![7, 8]);
    }

    #[test]
    fn the_page_names_the_session() {
        assert_eq!(page(Some(12)), "review.html?session=12");
        assert_eq!(page(None), "review.html");
    }
}
