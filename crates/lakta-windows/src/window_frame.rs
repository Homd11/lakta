//! The frame of our frameless windows: rounded corners and the Acrylic
//! backdrop.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{
    DWM_SYSTEMBACKDROP_TYPE, DWM_WINDOW_CORNER_PREFERENCE, DWMSBT_TRANSIENTWINDOW,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Controls::MARGINS;
use windows::core::w;

/// The first Windows 11 build (22H2) that honours `DWMWA_SYSTEMBACKDROP_TYPE`.
const BACKDROP_BUILD: u32 = 22621;

/// Asks Windows 11 to round the corners of the window `hwnd` (a raw window
/// handle), as it does for windows with a title bar; one without stays
/// square otherwise. Windows 10 has no rounded corners and ignores this.
pub fn round_corners(hwnd: isize) {
    let preference = DWMWCP_ROUND;
    // SAFETY: the value is a DWM_WINDOW_CORNER_PREFERENCE, and its size is
    // passed with it. A stale handle only makes the call fail.
    let _ = unsafe {
        DwmSetWindowAttribute(
            handle(hwnd),
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&preference).cast(),
            size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        )
    };
}

/// Whether Windows build `build` can draw a system backdrop behind a window.
pub fn backdrop_supported(build: u32) -> bool {
    build >= BACKDROP_BUILD
}

/// Gives the window `hwnd` the Acrylic backdrop Windows uses for transient
/// surfaces, tinted for the dark theme when `dark`. Returns whether it took;
/// on a Windows that can't, nothing is changed and the window must paint
/// itself solid.
pub fn apply_backdrop(hwnd: isize, dark: bool) -> bool {
    let supported = crate::system::windows_build().is_ok_and(backdrop_supported);
    if !supported {
        return false;
    }
    // Without the frame extended over the client area the backdrop has
    // nothing to show through.
    let margins = MARGINS {
        cxLeftWidth: -1,
        cxRightWidth: -1,
        cyTopHeight: -1,
        cyBottomHeight: -1,
    };
    // SAFETY: `margins` is valid for the call; a stale handle only fails.
    let _ = unsafe { DwmExtendFrameIntoClientArea(handle(hwnd), &margins) };
    let kind: DWM_SYSTEMBACKDROP_TYPE = DWMSBT_TRANSIENTWINDOW;
    // SAFETY: the value is a DWM_SYSTEMBACKDROP_TYPE, and its size is
    // passed with it.
    let took = unsafe {
        DwmSetWindowAttribute(
            handle(hwnd),
            DWMWA_SYSTEMBACKDROP_TYPE,
            std::ptr::from_ref(&kind).cast(),
            size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
        )
    }
    .is_ok();
    set_dark(hwnd, dark);
    took
}

/// Tells Windows whether the window's backdrop tint is the dark one; call it
/// again when the theme changes.
pub fn set_dark(hwnd: isize, dark: bool) {
    let value = i32::from(dark);
    // SAFETY: a BOOL (i32) and its size; a stale handle only fails.
    let _ = unsafe {
        DwmSetWindowAttribute(
            handle(hwnd),
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            std::ptr::from_ref(&value).cast(),
            size_of::<i32>() as u32,
        )
    };
}

/// Whether Windows apps are set to the light theme (the default when the
/// value can't be read).
pub fn apps_use_light_theme() -> bool {
    let mut value = 1u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `value` and `size` are valid for the call.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(std::ptr::from_mut(&mut value).cast()),
            Some(&mut size),
        )
    };
    status.is_err() || value != 0
}

fn handle(hwnd: isize) -> HWND {
    HWND(hwnd as *mut core::ffi::c_void)
}

#[cfg(test)]
mod tests {
    use super::backdrop_supported;

    #[test]
    fn the_backdrop_needs_windows_11_22h2() {
        assert!(!backdrop_supported(22000));
        assert!(!backdrop_supported(22620));
        assert!(backdrop_supported(22621));
        assert!(backdrop_supported(26100));
    }
}
