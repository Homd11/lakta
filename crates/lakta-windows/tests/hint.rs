//! The hint against real Windows: it shows without taking the focus, lets
//! clicks through, and goes away by itself.
#![cfg(windows)]

use std::time::Duration;

use lakta_windows::focus::foreground_window;
use lakta_windows::hint::Hint;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowLongW, GetWindowRect, IsWindowVisible, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WindowFromPoint,
};

fn hwnd(hint: &Hint) -> HWND {
    HWND(hint.raw_handle() as *mut core::ffi::c_void)
}

fn visible(hint: &Hint) -> bool {
    // SAFETY: a plain query on the hint's window.
    unsafe { IsWindowVisible(hwnd(hint)) }.as_bool()
}

#[test]
fn it_shows_for_three_seconds_without_focus_and_lets_clicks_through() {
    let hint = Hint::new().expect("the hint window");
    assert!(!visible(&hint));
    let before = foreground_window();

    hint.show("Screenshot saved", "Win+Shift+F to tag it", false);
    std::thread::sleep(Duration::from_millis(500));
    assert!(visible(&hint));
    assert_eq!(foreground_window(), before, "the hint took the focus");

    // SAFETY: queries on the hint's window.
    let (style, middle) = unsafe {
        let mut rect = RECT::default();
        GetWindowRect(hwnd(&hint), &mut rect).unwrap();
        (
            GetWindowLongW(hwnd(&hint), GWL_EXSTYLE) as u32,
            POINT {
                x: (rect.left + rect.right) / 2,
                y: (rect.top + rect.bottom) / 2,
            },
        )
    };
    for flag in [
        WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST,
        WS_EX_TRANSPARENT,
    ] {
        assert_ne!(style & flag.0, 0, "missing style {flag:?}");
    }
    // SAFETY: a plain query.
    let under = unsafe { WindowFromPoint(middle) };
    assert_ne!(under, hwnd(&hint), "a click would land on the hint");

    // A second show restarts the three seconds.
    std::thread::sleep(Duration::from_millis(2000));
    hint.show("Screenshot saved", "Win+Shift+F to tag it", false);
    std::thread::sleep(Duration::from_millis(2000));
    assert!(visible(&hint), "restarted, so still there 4 s in");
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!visible(&hint), "gone 3 s after the second show");
    assert_eq!(foreground_window(), before);
}
