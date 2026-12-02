//! The tray icon, its menu and its tooltip.

use std::sync::Mutex;

use tauri::image::Image;
use tauri::menu::{Menu, MenuBuilder, MenuItem, Submenu, SubmenuBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

use crate::indexer::Control;
use crate::progress::StatusDto;
use crate::state::{AppState, lock};
use crate::strings::{TrayLabels, game_tooltip, tooltip};
use crate::{review, settings_window, shortcut, window};

const ICON: &[u8] = include_bytes!("../icons/tray.png");
const HOTKEY_PREFIX: &str = "hotkey:";

/// The pieces of the tray that change while the app runs.
pub struct Tray {
    icon: TrayIcon,
    menu: Menu<Wry>,
    search: MenuItem<Wry>,
    pause: MenuItem<Wry>,
    /// Only present while the shortcut couldn't be registered.
    shortcuts: Mutex<Option<Submenu<Wry>>>,
}

/// Builds the tray icon. Its labels follow the Windows language; one icon
/// serves light and dark taskbars alike.
pub fn build(app: &AppHandle, state: &AppState) -> tauri::Result<()> {
    let hotkey = lock(&state.shortcut).label.clone();
    let labels = TrayLabels::choose(&state.strings, false, hotkey.as_deref());

    let search = MenuItem::with_id(app, "search", &labels.search, true, None::<&str>)?;
    let pause = MenuItem::with_id(app, "pause", &labels.pause_or_resume, true, None::<&str>)?;
    let review = MenuItem::with_id(app, "review", &labels.review, true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", &labels.settings, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", &labels.quit, true, None::<&str>)?;

    let mut menu = MenuBuilder::new(app)
        .item(&search)
        .item(&review)
        .item(&pause);
    let mut shortcuts = None;
    if hotkey.is_none() {
        let taken = lock(&state.settings).hotkey.clone();
        let free = shortcut::free_candidates(&taken);
        if !free.is_empty() {
            let mut submenu = SubmenuBuilder::with_id(app, "shortcuts", &labels.shortcut);
            for label in &free {
                submenu = submenu.text(format!("{HOTKEY_PREFIX}{label}"), label);
            }
            let submenu = submenu.build()?;
            menu = menu.item(&submenu);
            shortcuts = Some(submenu);
        }
    }
    let menu = menu.separator().item(&settings).item(&quit).build()?;

    let icon = TrayIconBuilder::with_id("lakta")
        .icon(Image::from_bytes(ICON)?)
        .tooltip(tooltip(&state.strings, None))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| on_menu(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                window::show_soon(tray.app_handle());
            }
        })
        .build(app)?;

    app.manage(Tray {
        icon,
        menu,
        search,
        pause,
        shortcuts: Mutex::new(shortcuts),
    });
    Ok(())
}

fn on_menu(app: &AppHandle, id: &str) {
    match id {
        "search" => window::show_soon(app),
        "review" => review::open_soon(app, None, true),
        "settings" => settings_window::open_soon(app),
        "pause" => {
            if let Some(state) = app.try_state::<AppState>() {
                let paused = lock(&state.status).state == "paused";
                state.indexer.send(if paused {
                    Control::Resume
                } else {
                    Control::Pause
                });
            }
        }
        "quit" => app.exit(0),
        other => {
            if let Some(label) = other.strip_prefix(HOTKEY_PREFIX) {
                shortcut::pick(app, label);
            }
        }
    }
}

/// Brings the tooltip and the pause item up to date with the indexing state.
pub fn update(app: &AppHandle, status: &StatusDto) {
    let (Some(tray), Some(state)) = (app.try_state::<Tray>(), app.try_state::<AppState>()) else {
        return;
    };
    let progress = (status.state != "idle").then_some((status.done, status.total));
    let text = if status.state == "game" {
        game_tooltip(&state.strings)
    } else {
        tooltip(&state.strings, progress)
    };
    let _ = tray.icon.set_tooltip(Some(text));
    let hotkey = lock(&state.shortcut).label.clone();
    let labels = TrayLabels::choose(&state.strings, status.state == "paused", hotkey.as_deref());
    let _ = tray.pause.set_text(labels.pause_or_resume);
}

/// A shortcut was registered after startup: show it on the Search item and
/// drop the menu for choosing one.
pub fn shortcut_registered(app: &AppHandle) {
    let (Some(tray), Some(state)) = (app.try_state::<Tray>(), app.try_state::<AppState>()) else {
        return;
    };
    let hotkey = lock(&state.shortcut).label.clone();
    let labels = TrayLabels::choose(&state.strings, false, hotkey.as_deref());
    let _ = tray.search.set_text(labels.search);
    if let Some(submenu) = lock(&tray.shortcuts).take() {
        let _ = tray.menu.remove(&submenu);
    }
}
