//! Remembering the window that had the focus, to hand it back later.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindow, SetForegroundWindow};

/// The window in front now, as a raw handle (0 when there is none).
pub fn foreground_window() -> isize {
    // SAFETY: a plain query.
    unsafe { GetForegroundWindow() }.0 as isize
}

/// Brings the window `hwnd` (from `foreground_window`) back to the front.
/// Windows only allows this to the process that has the foreground, which is
/// the case right after the user pressed our hotkey. `false` when the window
/// is gone or Windows refused.
pub fn restore_foreground(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    let window = HWND(hwnd as *mut core::ffi::c_void);
    // SAFETY: a stale handle only makes the calls fail.
    unsafe { IsWindow(Some(window)).as_bool() && SetForegroundWindow(window).as_bool() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_window_cannot_be_restored() {
        assert!(!restore_foreground(0));
        assert!(!restore_foreground(0x7FFF_FFF0));
    }
}
