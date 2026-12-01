//! The in-game hint: a small native notice that never takes the focus and
//! lets every click pass through, so it can sit over a game for a few
//! seconds without getting in its way. A page in a webview can't promise
//! that, so it is a plain Win32 window painted with GDI.
//!
//! It lives on a thread of its own with a message loop; `Hint::show` can be
//! called from any thread and only posts a message to it.

use std::cell::RefCell;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DT_NOPREFIX, DT_RIGHT, DT_RTLREADING, DT_SINGLELINE,
    DeleteObject, DrawTextW, EndPaint, EnumFontFamiliesExW, FillRect, FrameRect, GetDC,
    GetMonitorInfoW, GetTextExtentPoint32W, GetTextMetricsW, HDC, HFONT, HGDIOBJ, LOGFONTW,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow, PAINTSTRUCT, ReleaseDC, SelectObject,
    SetBkMode, SetTextColor, TEXTMETRICW, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow,
    GetMessageW, HWND_TOPMOST, KillTimer, LWA_ALPHA, MA_NOACTIVATE, MSG, PostMessageW,
    PostQuitMessage, RegisterClassW, SET_WINDOW_POS_FLAGS, SW_HIDE, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SetLayeredWindowAttributes, SetTimer, SetWindowPos, ShowWindow,
    TranslateMessage, WM_APP, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_MOUSEACTIVATE, WM_PAINT,
    WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use crate::window_frame::round_corners;

/// How long the notice stays, in milliseconds.
const SHOWN_MS: u32 = 3000;
/// The distance from the monitor's edges, in logical pixels.
const MARGIN: i32 = 24;
/// Padding inside the notice, the camera's box, and the gap after it.
const PADDING: i32 = 14;
const GLYPH_BOX: i32 = 22;
const GAP: i32 = 12;
/// Space between the two lines of text.
const LINE_GAP: i32 = 2;

const SHOW: u32 = WM_APP + 1;
const TIMER: usize = 1;

/// A colour as `0xRRGGBB`.
type Rgb = u32;

/// The notice's colours (DESIGN.md's tokens).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub raised: Rgb,
    pub graphite: Rgb,
    pub pencil: Rgb,
    pub line: Rgb,
    pub ink: Rgb,
}

/// The colours for light or dark Windows.
pub fn palette(light: bool) -> Palette {
    if light {
        Palette {
            raised: 0xFFFFFF,
            graphite: 0x1B1F27,
            pencil: 0x5B6371,
            line: 0xD9DCE2,
            ink: 0x2447C9,
        }
    } else {
        Palette {
            raised: 0x2B2E36,
            graphite: 0xE6E8EC,
            pencil: 0xA0A7B3,
            line: 0x373B45,
            ink: 0x8CA8FF,
        }
    }
}

/// GDI wants `0x00BBGGRR`.
fn colorref(rgb: Rgb) -> COLORREF {
    let (r, g, b) = ((rgb >> 16) & 0xFF, (rgb >> 8) & 0xFF, rgb & 0xFF);
    COLORREF(r | (g << 8) | (b << 16))
}

/// A monitor's rectangle in screen pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// The top left of a `width` x `height` notice in the bottom end corner of
/// `monitor`, `margin` pixels from its edges: the right one, or the left one
/// when the language reads right to left.
pub fn corner(monitor: Area, width: i32, height: i32, margin: i32, rtl: bool) -> (i32, i32) {
    let x = if rtl {
        monitor.left + margin
    } else {
        monitor.right - margin - width
    };
    (x, monitor.bottom - margin - height)
}

/// What the notice says.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Content {
    first: String,
    second: String,
    rtl: bool,
}

/// What the window thread paints: the content, laid out for a monitor.
struct Painted {
    content: Content,
    palette: Palette,
    fonts: Fonts,
    /// Pixels per logical pixel.
    scale: f64,
    text_width: i32,
    first_height: i32,
}

struct Fonts {
    glyph: HFONT,
    first: HFONT,
    second: HFONT,
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for font in [self.glyph, self.first, self.second] {
            // SAFETY: the fonts were created by this thread and aren't selected
            // into a device context any more.
            let _ = unsafe { DeleteObject(HGDIOBJ(font.0)) };
        }
    }
}

/// What the window procedure needs, per window thread.
struct ThreadState {
    inbox: Arc<Mutex<Option<Content>>>,
    painted: Option<Painted>,
}

thread_local! {
    static STATE: RefCell<Option<ThreadState>> = const { RefCell::new(None) };
}

/// The hint window. Dropping it closes the window and ends its thread.
pub struct Hint {
    hwnd: isize,
    inbox: Arc<Mutex<Option<Content>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Hint {
    /// Creates the (hidden) window on a thread of its own. `None` if
    /// Windows refused.
    pub fn new() -> Option<Self> {
        let inbox = Arc::new(Mutex::new(None));
        let shared = Arc::clone(&inbox);
        let (ready_tx, ready_rx) = channel::<Option<isize>>();
        let thread = std::thread::Builder::new()
            .name("lakta-hint".to_owned())
            .spawn(move || run(shared, &ready_tx))
            .ok()?;
        match ready_rx.recv() {
            Ok(Some(hwnd)) => Some(Self {
                hwnd,
                inbox,
                thread: Some(thread),
            }),
            _ => {
                let _ = thread.join();
                None
            }
        }
    }

    /// Shows the notice for three seconds on the monitor of the window in
    /// front, without taking the focus. A second call restarts the three
    /// seconds with the new text. `rtl` puts the camera and the corner at the
    /// left, for languages read right to left.
    pub fn show(&self, first: &str, second: &str, rtl: bool) {
        let content = Content {
            first: first.to_owned(),
            second: second.to_owned(),
            rtl,
        };
        *self
            .inbox
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(content);
        // SAFETY: posting to a window of ours; if it is gone the call fails.
        let _ = unsafe { PostMessageW(Some(self.hwnd()), SHOW, WPARAM(0), LPARAM(0)) };
    }

    /// The raw window handle, for tests and diagnostics.
    pub fn raw_handle(&self) -> isize {
        self.hwnd
    }

    fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut core::ffi::c_void)
    }
}

impl Drop for Hint {
    fn drop(&mut self) {
        // SAFETY: as in `show`.
        let _ = unsafe { PostMessageW(Some(self.hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The window thread: makes the window, reports its handle, pumps messages.
fn run(inbox: Arc<Mutex<Option<Content>>>, ready: &std::sync::mpsc::Sender<Option<isize>>) {
    let Some(hwnd) = create_window() else {
        let _ = ready.send(None);
        return;
    };
    STATE.with(|state| {
        *state.borrow_mut() = Some(ThreadState {
            inbox,
            painted: None,
        });
    });
    let _ = ready.send(Some(hwnd.0 as isize));
    let mut message = MSG::default();
    // SAFETY: `message` is valid for the calls; GetMessageW returns 0 on
    // WM_QUIT and -1 on error, and both end the loop.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        // SAFETY: a message just received from the queue.
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    STATE.with(|state| *state.borrow_mut() = None);
}

fn create_window() -> Option<HWND> {
    // SAFETY: plain Win32 calls with valid arguments; the class name is a
    // static string and the procedure is an `extern "system"` function.
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: w!("LaktaGameHint"),
            ..WNDCLASSW::default()
        };
        // Registering twice (a second Hint) fails harmlessly: the class exists.
        RegisterClassW(&class);
        // Click-through (TRANSPARENT), never active (NOACTIVATE), above the
        // game (TOPMOST), no taskbar button (TOOLWINDOW).
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
            w!("LaktaGameHint"),
            w!("Lakta"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .ok()?;
        // A layered window draws nothing until it has its attributes.
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
        round_corners(hwnd.0 as isize);
        Some(hwnd)
    }
}

extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        // Never become the active window, whatever is clicked.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        SHOW => {
            on_show(hwnd);
            LRESULT(0)
        }
        WM_TIMER => {
            // SAFETY: our own window and timer.
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER);
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            // SAFETY: our own window, on its own thread.
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: the default handling for everything else.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// Lays the notice out for the monitor of the window in front, puts it in
/// the corner and shows it without activating it.
fn on_show(hwnd: HWND) {
    let content = STATE.with(|state| {
        state
            .borrow()
            .as_ref()
            .and_then(|state| state.inbox.lock().ok()?.take())
    });
    let Some(content) = content else {
        return;
    };
    // SAFETY: queries and drawing-free calls on handles we just got.
    unsafe {
        let front = GetForegroundWindow();
        let monitor = MonitorFromWindow(front, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..MONITORINFO::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return;
        }
        let area = Area {
            left: info.rcMonitor.left,
            top: info.rcMonitor.top,
            right: info.rcMonitor.right,
            bottom: info.rcMonitor.bottom,
        };
        // The game's DPI: its monitor's scaling is what the user sees.
        let dpi = match GetDpiForWindow(front) {
            0 => 96,
            dpi => dpi,
        };
        let scale = f64::from(dpi) / 96.0;
        let Some(painted) = lay_out(hwnd, content, scale) else {
            return;
        };
        let width = painted.text_width + scaled(2 * PADDING + GLYPH_BOX + GAP, scale);
        let height =
            scaled(2 * PADDING, scale) + painted.first_height * 2 + scaled(LINE_GAP, scale);
        let (x, y) = corner(
            area,
            width,
            height,
            scaled(MARGIN, scale),
            painted.content.rtl,
        );
        STATE.with(|state| {
            if let Some(state) = state.borrow_mut().as_mut() {
                state.painted = Some(painted);
            }
        });
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            width,
            height,
            SET_WINDOW_POS_FLAGS(SWP_NOACTIVATE.0),
        );
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, true);
        // Setting the timer again restarts it.
        SetTimer(Some(hwnd), TIMER, SHOWN_MS, None);
    }
}

fn scaled(logical: i32, scale: f64) -> i32 {
    (f64::from(logical) * scale).round() as i32
}

/// Makes the fonts for `scale` and measures the text.
fn lay_out(hwnd: HWND, content: Content, scale: f64) -> Option<Painted> {
    let text_face = if font_installed("Segoe UI Variable Text") {
        "Segoe UI Variable Text"
    } else {
        "Segoe UI"
    };
    let glyph_face = if font_installed("Segoe Fluent Icons") {
        "Segoe Fluent Icons"
    } else {
        "Segoe MDL2 Assets"
    };
    let fonts = Fonts {
        glyph: make_font(glyph_face, scaled(18, scale), 400),
        first: make_font(text_face, scaled(14, scale), 600),
        second: make_font(text_face, scaled(12, scale), 400),
    };
    // SAFETY: a screen device context, released below; the fonts are
    // selected into it only for the measuring.
    unsafe {
        let hdc = GetDC(Some(hwnd));
        let original = SelectObject(hdc, HGDIOBJ(fonts.first.0));
        let first_width = text_width(hdc, &content.first);
        let mut metrics = TEXTMETRICW::default();
        let _ = GetTextMetricsW(hdc, &mut metrics);
        SelectObject(hdc, HGDIOBJ(fonts.second.0));
        let second_width = text_width(hdc, &content.second);
        SelectObject(hdc, original);
        ReleaseDC(Some(hwnd), hdc);
        Some(Painted {
            palette: palette(apps_use_light_theme()),
            text_width: first_width.max(second_width),
            first_height: metrics.tmHeight,
            content,
            fonts,
            scale,
        })
    }
}

fn make_font(face: &str, pixels: i32, weight: i32) -> HFONT {
    let name: Vec<u16> = face.encode_utf16().chain(Some(0)).collect();
    // SAFETY: `name` is NUL-terminated and outlives the call.
    unsafe {
        CreateFontW(
            -pixels,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            windows::Win32::Graphics::Gdi::FONT_CHARSET(1), // DEFAULT_CHARSET
            windows::Win32::Graphics::Gdi::FONT_OUTPUT_PRECISION(0),
            windows::Win32::Graphics::Gdi::FONT_CLIP_PRECISION(0),
            windows::Win32::Graphics::Gdi::FONT_QUALITY(5), // CLEARTYPE_QUALITY
            0,
            PCWSTR(name.as_ptr()),
        )
    }
}

/// # Safety
/// `hdc` must be a valid device context.
unsafe fn text_width(hdc: HDC, text: &str) -> i32 {
    let wide: Vec<u16> = text.encode_utf16().collect();
    let mut size = windows::Win32::Foundation::SIZE::default();
    // SAFETY: the caller's device context and a valid out pointer.
    let _ = unsafe { GetTextExtentPoint32W(hdc, &wide, &mut size) };
    size.cx
}

/// Whether a font family is installed.
fn font_installed(face: &str) -> bool {
    extern "system" fn found(
        _font: *const LOGFONTW,
        _metrics: *const TEXTMETRICW,
        _kind: u32,
        lparam: LPARAM,
    ) -> i32 {
        // SAFETY: `lparam` is the `bool` passed by `font_installed` below.
        unsafe { *(lparam.0 as *mut bool) = true };
        0
    }
    let mut logfont = LOGFONTW::default();
    for (slot, unit) in logfont.lfFaceName.iter_mut().zip(face.encode_utf16()) {
        *slot = unit;
    }
    logfont.lfCharSet = windows::Win32::Graphics::Gdi::FONT_CHARSET(1);
    let mut present = false;
    // SAFETY: a screen device context, released below; `present` outlives
    // the synchronous enumeration.
    unsafe {
        let hdc = GetDC(None);
        let _ = EnumFontFamiliesExW(
            hdc,
            &logfont,
            Some(found),
            LPARAM(std::ptr::from_mut(&mut present) as isize),
            0,
        );
        ReleaseDC(None, hdc);
    }
    present
}

/// Whether Windows apps are set to the light theme (the default when the
/// value can't be read).
fn apps_use_light_theme() -> bool {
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

fn paint(hwnd: HWND) {
    // SAFETY: the usual BeginPaint / EndPaint pair on our own window; every
    // GDI object created here is deleted before returning.
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        STATE.with(|state| {
            if let Some(painted) = state.borrow().as_ref().and_then(|s| s.painted.as_ref()) {
                draw(hwnd, hdc, painted);
            }
        });
        let _ = EndPaint(hwnd, &ps);
    }
}

/// # Safety
/// `hdc` must be the device context of `hwnd`, from `BeginPaint`.
unsafe fn draw(hwnd: HWND, hdc: HDC, painted: &Painted) {
    let colors = painted.palette;
    let scale = painted.scale;
    let rtl = painted.content.rtl;
    let mut client = RECT::default();
    // SAFETY: valid window and out pointer.
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut client) };
    // SAFETY: brushes are created and deleted here; the device context is
    // the caller's.
    unsafe {
        let raised = CreateSolidBrush(colorref(colors.raised));
        let line = CreateSolidBrush(colorref(colors.line));
        FillRect(hdc, &client, raised);
        FrameRect(hdc, &client, line);
        let _ = DeleteObject(HGDIOBJ(raised.0));
        let _ = DeleteObject(HGDIOBJ(line.0));
        SetBkMode(hdc, TRANSPARENT);

        let (pad, glyph_box, gap) = (
            scaled(PADDING, scale),
            scaled(GLYPH_BOX, scale),
            scaled(GAP, scale),
        );
        // The camera at the start edge, the text after it.
        let (glyph_left, text_left) = if rtl {
            (client.right - pad - glyph_box, pad)
        } else {
            (pad, pad + glyph_box + gap)
        };
        let flags = DT_SINGLELINE
            | DT_NOPREFIX
            | if rtl {
                DT_RIGHT | DT_RTLREADING
            } else {
                Default::default()
            };
        let original = SelectObject(hdc, HGDIOBJ(painted.fonts.glyph.0));
        SetTextColor(hdc, colorref(colors.ink));
        let mut glyph = RECT {
            left: glyph_left,
            top: pad,
            right: glyph_left + glyph_box,
            bottom: pad + painted.first_height * 2 + scaled(LINE_GAP, scale),
        };
        let mut camera: Vec<u16> = "\u{E722}".encode_utf16().collect();
        // Centred in its box, the camera sits beside both lines.
        DrawTextW(
            hdc,
            &mut camera,
            &mut glyph,
            DT_SINGLELINE
                | DT_NOPREFIX
                | windows::Win32::Graphics::Gdi::DT_CENTER
                | windows::Win32::Graphics::Gdi::DT_VCENTER,
        );

        let mut line_rect = RECT {
            left: text_left,
            top: pad,
            right: text_left + painted.text_width,
            bottom: pad + painted.first_height,
        };
        for (font, color, text) in [
            (painted.fonts.first, colors.graphite, &painted.content.first),
            (painted.fonts.second, colors.pencil, &painted.content.second),
        ] {
            SelectObject(hdc, HGDIOBJ(font.0));
            SetTextColor(hdc, colorref(color));
            let mut wide: Vec<u16> = text.encode_utf16().collect();
            DrawTextW(hdc, &mut wide, &mut line_rect, flags);
            line_rect.top += painted.first_height + scaled(LINE_GAP, scale);
            line_rect.bottom = line_rect.top + painted.first_height;
        }
        SelectObject(hdc, original);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: Area = Area {
        left: 1920,
        top: 0,
        right: 3840,
        bottom: 1080,
    };

    #[test]
    fn the_notice_sits_in_the_bottom_right_corner() {
        assert_eq!(
            corner(MONITOR, 300, 70, 24, false),
            (3840 - 24 - 300, 1080 - 24 - 70)
        );
    }

    #[test]
    fn in_a_right_to_left_language_it_sits_in_the_bottom_left_corner() {
        assert_eq!(
            corner(MONITOR, 300, 70, 24, true),
            (1920 + 24, 1080 - 24 - 70)
        );
    }

    #[test]
    fn the_colours_follow_the_design_in_light_and_dark() {
        let (light, dark) = (palette(true), palette(false));
        assert_eq!((light.raised, light.ink), (0xFFFFFF, 0x2447C9));
        assert_eq!((dark.raised, dark.ink), (0x2B2E36, 0x8CA8FF));
    }

    #[test]
    fn gdi_colours_are_blue_green_red() {
        assert_eq!(colorref(0x2447C9).0, 0xC94724);
    }
}
