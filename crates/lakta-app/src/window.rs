//! The search window: created on first use, shown where the mouse is,
//! hidden on Esc or a click outside.

use std::time::{Duration, Instant};

use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};

use crate::placement::{Rect, monitor_under, window_position};
use crate::state::{AppState, lock};

const LABEL: &str = "main";
const WIDTH: f64 = 960.0;
const HEIGHT: f64 = 600.0;

/// WebView2 switches for every window. They turn off what the browser engine
/// would do on the network by itself: SmartScreen (in Tauri's default list,
/// kept), secure-DNS probes (seen live going to dns.google), background
/// downloads and component updates, network-error reports and pings. Every
/// window on one WebView2 profile must pass the same switches, or WebView2
/// refuses to create the later ones.
pub const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,DnsOverHttpsUpgrade --disable-background-networking --disable-component-update --disable-domain-reliability --no-pings";

/// Focus changes this soon after showing are the window taking the
/// foreground, not the user clicking elsewhere.
pub(crate) const FOCUS_SETTLE: Duration = Duration::from_millis(250);

/// Shows the search window from any thread. Window creation must not run on
/// the main thread's event handlers (it can deadlock on Windows), so this
/// always hops to a thread of its own.
pub fn show_soon(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || show(&app));
}

/// Shows (creating it first if needed), positions and focuses the window,
/// then tells the page it was shown.
pub fn show(app: &AppHandle) {
    let started = Instant::now();
    let Some(window) = app.get_webview_window(LABEL).or_else(|| {
        create(app)
            .map_err(|error| eprintln!("window: {error}"))
            .ok()
    }) else {
        return;
    };
    place(app, &window);
    refresh_theme(app, &window);
    if let Some(state) = app.try_state::<AppState>() {
        *lock(&state.shown_at) = Some(Instant::now());
    }
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
    let _ = app.emit_to(LABEL, "shown", ());

    if std::env::var_os("LAKTA_LOG_TIMING").is_some() {
        log_until_focused(&window, started);
    }
}

/// Prints how long showing took, until the window reports focus (dev aid:
/// the target is under 100 ms after the first open).
fn log_until_focused(window: &WebviewWindow, started: Instant) {
    while started.elapsed() < Duration::from_secs(2) {
        if window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false) {
            eprintln!("timing: visible and focused after {:?}", started.elapsed());
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    eprintln!("timing: not focused after 2 s");
}

/// Hides the window, or destroys it when the user doesn't want it kept
/// ready.
pub fn hide(app: &AppHandle) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    let keep = app
        .try_state::<AppState>()
        .is_none_or(|state| lock(&state.settings).keep_window_ready);
    if keep {
        let _ = window.hide();
    } else {
        let _ = window.destroy();
    }
}

/// "Keep the search window ready" was just turned off: a window sitting
/// hidden is destroyed now, not at its next hiding. One in use stays.
pub fn drop_if_hidden(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        if !window.is_visible().unwrap_or(true) {
            let _ = window.destroy();
        }
    }
}

fn create(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let data_dir = app
        .try_state::<AppState>()
        .map(|state| state.data_dir.join("WebView2"));
    let mut builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .additional_browser_args(BROWSER_ARGS)
        .transparent(backdrop_wanted(app))
        .title("Lakta")
        .inner_size(WIDTH, HEIGHT)
        .min_inner_size(600.0, 400.0)
        .decorations(false)
        .shadow(true)
        .skip_taskbar(true)
        .visible(false)
        .focused(true)
        .zoom_hotkeys_enabled(false)
        .devtools(cfg!(debug_assertions));
    if let Some(dir) = data_dir {
        builder = builder.data_directory(dir);
    }
    let window = builder.build()?;
    style(&window);
    apply_backdrop(app, &window);

    let handle = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Focused(false) = event {
            let settled = handle.try_state::<AppState>().is_none_or(|state| {
                lock(&state.shown_at).is_none_or(|shown| shown.elapsed() >= FOCUS_SETTLE)
            });
            if settled {
                hide(&handle);
            }
        }
    });
    Ok(window)
}

/// Whether a build of Windows can show the Acrylic backdrop. An unknown
/// build (`u32::MAX`, see `main`) is not trusted: a transparent window
/// without a backdrop would show the desktop through the page.
pub(crate) fn backdrop_for_build(build: u32) -> bool {
    build != u32::MAX && lakta_windows::window_frame::backdrop_supported(build)
}

/// Whether the windows with a backdrop should be built transparent.
pub(crate) fn backdrop_wanted(app: &AppHandle) -> bool {
    app.try_state::<AppState>()
        .is_some_and(|state| backdrop_for_build(state.windows_build))
}

/// Gives a just-built transparent window its Acrylic backdrop and remembers
/// whether it took, for `init`.
pub(crate) fn apply_backdrop(app: &AppHandle, window: &WebviewWindow) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    if !backdrop_for_build(state.windows_build) {
        return;
    }
    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    let dark = !lakta_windows::window_frame::apps_use_light_theme();
    if lakta_windows::window_frame::apply_backdrop(hwnd.0 as isize, dark) {
        lock(&state.backdrop).insert(window.label().to_owned());
    }
}

/// Re-reads the Windows theme for a window with a backdrop, so a change
/// since it was last shown shows in the Acrylic tint.
pub(crate) fn refresh_theme(app: &AppHandle, window: &WebviewWindow) {
    let has_backdrop = app
        .try_state::<AppState>()
        .is_some_and(|state| lock(&state.backdrop).contains(window.label()));
    if let (true, Ok(hwnd)) = (has_backdrop, window.hwnd()) {
        let dark = !lakta_windows::window_frame::apps_use_light_theme();
        lakta_windows::window_frame::set_dark(hwnd.0 as isize, dark);
    }
}

/// What every frameless window of ours needs after it is built: rounded
/// corners and no browser shortcuts.
pub fn style(window: &WebviewWindow) {
    // Without a title bar Windows 11 leaves the corners square.
    if let Ok(hwnd) = window.hwnd() {
        lakta_windows::window_frame::round_corners(hwnd.0 as isize);
    }
    let _ = window.with_webview(|webview| disable_browser_keys(&webview));
}

/// Turns off WebView2's browser shortcuts (find, print, reload, zoom and the
/// developer tools keys). WebView2 handles them before the page sees them,
/// so without this `Ctrl+Shift+C` (copy text) never reaches the window: it
/// is the developer tools' inspect key. Copy and paste keep working.
fn disable_browser_keys(webview: &tauri::webview::PlatformWebview) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings3;
    use windows_core::Interface;
    // SAFETY: COM calls on the webview's own controller, made on the thread
    // Tauri runs `with_webview` callbacks on.
    unsafe {
        let Ok(core) = webview.controller().CoreWebView2() else {
            return;
        };
        let Ok(settings) = core.Settings() else {
            return;
        };
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings3>() {
            let _ = settings.SetAreBrowserAcceleratorKeysEnabled(false);
        }
    }
}

/// Moves the window to the monitor with the mouse cursor: centred, its top
/// at a fifth of the work area's height.
pub(crate) fn place(app: &AppHandle, window: &WebviewWindow) {
    let (Ok(cursor), Ok(monitors)) = (app.cursor_position(), app.available_monitors()) else {
        return;
    };
    let rects: Vec<Rect> = monitors
        .iter()
        .map(|monitor| {
            let area = monitor.work_area();
            Rect {
                x: area.position.x,
                y: area.position.y,
                width: area.size.width as i32,
                height: area.size.height as i32,
            }
        })
        .collect();
    let Some(index) = monitor_under((cursor.x as i32, cursor.y as i32), &rects) else {
        return;
    };
    // The window's size in logical pixels, in physical pixels of that
    // monitor: the two differ when the monitors' scaling does.
    let (current_scale, target_scale) = (
        window.scale_factor().unwrap_or(1.0),
        monitors[index].scale_factor(),
    );
    let Ok(size) = window.outer_size() else {
        return;
    };
    let ratio = target_scale / current_scale;
    let (width, height) = (
        (f64::from(size.width) * ratio).round() as i32,
        (f64::from(size.height) * ratio).round() as i32,
    );
    let (x, y) = window_position(rects[index], width, height);
    let _ = window.set_position(PhysicalPosition::new(x, y));
}

#[cfg(test)]
mod tests {
    use super::backdrop_for_build;

    #[test]
    fn the_backdrop_is_gated_on_a_known_supported_build() {
        assert!(!backdrop_for_build(22000));
        assert!(backdrop_for_build(22621));
        assert!(backdrop_for_build(26100));
        // `main` uses u32::MAX when the build can't be read.
        assert!(!backdrop_for_build(u32::MAX));
    }
}
