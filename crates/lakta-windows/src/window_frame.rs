//! The search window's frame.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{
    DWM_WINDOW_CORNER_PREFERENCE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmSetWindowAttribute,
};

/// Asks Windows 11 to round the corners of the window `hwnd` (a raw window
/// handle), as it does for windows with a title bar; one without stays
/// square otherwise. Windows 10 has no rounded corners and ignores this.
pub fn round_corners(hwnd: isize) {
    let preference = DWMWCP_ROUND;
    // SAFETY: the value is a DWM_WINDOW_CORNER_PREFERENCE, and its size is
    // passed with it. A stale handle only makes the call fail.
    let _ = unsafe {
        DwmSetWindowAttribute(
            HWND(hwnd as *mut core::ffi::c_void),
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&preference).cast(),
            size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        )
    };
}
