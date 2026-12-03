//! Which window is in front: the app clue's source.
//!
//! Anti-cheat promise: the only thing this ever does to another process is
//! `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` to ask for its exe path.
//! It never reads its memory, injects into it, or opens it with other rights.
//! Window titles and app names are as personal as screenshot text, so nothing
//! here logs them.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::time::{SystemTime, UNIX_EPOCH};

use lakta_core::engine::WindowEvent;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_OBJECT_NAMECHANGE, EVENT_SYSTEM_FOREGROUND, GetClassNameW,
    GetForegroundWindow, GetMessageW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, MSG,
    OBJID_WINDOW, PostThreadMessageW, SetTimer, TranslateMessage, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_QUIT, WM_TIMER,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use crate::{Error, Result};

/// What the hook callback (which runs on the tracker's own thread, so this
/// needs no locking) reports to, and what it remembers between calls.
type Sink = Box<dyn Fn(WindowEvent)>;

/// What makes a report new: exe, title, fullscreen and process. A game
/// relaunched under the same title is a new process the engine must hear of.
type Reported = (String, String, bool, u32);

thread_local! {
    static SINK: RefCell<Option<Sink>> = const { RefCell::new(None) };
    /// The window now in front: a title change only counts for this one.
    static FRONT: Cell<isize> = const { Cell::new(0) };
    /// The last window reported, so repeats aren't sent again.
    static LAST: RefCell<Option<Reported>> = const { RefCell::new(None) };
    /// Whether the last report said fullscreen: the timer only looks again.
    static LAST_FULLSCREEN: Cell<bool> = const { Cell::new(false) };
    static NAMES: RefCell<HashMap<PathBuf, String>> = RefCell::new(HashMap::new());
}

/// How often the window in front is looked at again for a change of its
/// fullscreen state, in milliseconds.
const RECHECK_MS: u32 = 2000;

/// A running tracker. Dropping it removes the hooks and stops its thread.
pub struct ForegroundTracker {
    thread_id: u32,
    handle: Option<std::thread::JoinHandle<()>>,
}

/// Starts reporting every change of the foreground window, and of its
/// title, to `sink` (called on the tracker's thread). The window already in
/// front is reported once at the start.
pub fn start(sink: impl Fn(WindowEvent) + Send + 'static) -> Result<ForegroundTracker> {
    let (ready_tx, ready_rx) = channel::<Option<u32>>();
    let handle = std::thread::Builder::new()
        .name("lakta-foreground".to_owned())
        .spawn(move || {
            SINK.with(|slot| *slot.borrow_mut() = Some(Box::new(sink)));
            let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
            // SAFETY: `on_event` matches WINEVENTPROC. Out-of-context hooks
            // call it on this thread, from the message loop below.
            let hooks = [EVENT_SYSTEM_FOREGROUND, EVENT_OBJECT_NAMECHANGE].map(|event| unsafe {
                SetWinEventHook(event, event, None, Some(on_event), 0, 0, flags)
            });
            if hooks.iter().any(|hook| hook.is_invalid()) {
                for hook in hooks.iter().filter(|hook| !hook.is_invalid()) {
                    // SAFETY: a hook this thread installed.
                    let _ = unsafe { UnhookWinEvent(*hook) };
                }
                let _ = ready_tx.send(None);
                return;
            }
            // SAFETY: plain queries of the calling thread and the desktop.
            let front = unsafe { GetForegroundWindow() };
            if !front.is_invalid() {
                report(front);
            }
            let _ = ready_tx.send(Some(unsafe { GetCurrentThreadId() }));
            // A thread timer (no window): its WM_TIMER lands in the loop below.
            // SAFETY: plain call; the timer dies with the thread.
            unsafe { SetTimer(None, 0, RECHECK_MS, None) };
            let mut message = MSG::default();
            // SAFETY: `message` is valid for the calls; GetMessageW returns
            // 0 on WM_QUIT and -1 on error, and both end the loop.
            while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
                if message.message == WM_TIMER {
                    recheck();
                    continue;
                }
                unsafe {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            for hook in hooks {
                // SAFETY: a hook this thread installed.
                let _ = unsafe { UnhookWinEvent(hook) };
            }
        })?;
    match ready_rx.recv() {
        Ok(Some(thread_id)) => Ok(ForegroundTracker {
            thread_id,
            handle: Some(handle),
        }),
        _ => {
            let _ = handle.join();
            Err(Error::Foreground)
        }
    }
}

impl Drop for ForegroundTracker {
    fn drop(&mut self) {
        // SAFETY: posting WM_QUIT to a thread id is always allowed; if the
        // thread is already gone the call just fails.
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// The hook callback: a new foreground window, or the foreground window's
/// own title changing.
unsafe extern "system" fn on_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if window.is_invalid() {
        return;
    }
    let id = window.0 as isize;
    match event {
        EVENT_SYSTEM_FOREGROUND => FRONT.set(id),
        EVENT_OBJECT_NAMECHANGE if object == OBJID_WINDOW.0 && child == 0 && FRONT.get() == id => {}
        _ => return,
    }
    report(window);
}

/// Describes `window` and passes it on, unless it repeats the last report.
fn report(window: HWND) {
    let Some(event) = describe(window) else {
        return;
    };
    let same = LAST.with(|last| repeats(&mut last.borrow_mut(), &event));
    LAST_FULLSCREEN.set(event.fullscreen);
    if !same {
        SINK.with(|sink| {
            if let Some(sink) = sink.borrow().as_ref() {
                sink(event);
            }
        });
    }
}

/// Whether `event` says nothing new since `last`, which it then becomes.
fn repeats(last: &mut Option<Reported>, event: &WindowEvent) -> bool {
    let key = (
        event.exe.clone(),
        event.title.clone(),
        event.fullscreen,
        event.pid,
    );
    let same = last.as_ref() == Some(&key);
    *last = Some(key);
    same
}

fn describe(window: HWND) -> Option<WindowEvent> {
    // A few protected processes refuse even the limited query. The window is
    // still the one in front, so it's reported without an app: otherwise a
    // screenshot of it would get the app that was in front before.
    let exe = exe_path(window);
    let app = exe.as_ref().map_or_else(String::new, |exe| {
        NAMES.with(|names| {
            names
                .borrow_mut()
                .entry(exe.clone())
                .or_insert_with(|| friendly_name(exe))
                .clone()
        })
    });
    let mut buffer = [0u16; 512];
    // SAFETY: the buffers are valid and writable for the calls.
    let title = unsafe { GetWindowTextW(window, &mut buffer) };
    let title = String::from_utf16_lossy(&buffer[..title.max(0) as usize]);
    let class = unsafe { GetClassNameW(window, &mut buffer) };
    let class = String::from_utf16_lossy(&buffer[..class.max(0) as usize]);
    Some(WindowEvent {
        at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as i64),
        exe: exe
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        app,
        title,
        class,
        pid: process_id(window),
        fullscreen: is_fullscreen(window),
    })
}

fn process_id(window: HWND) -> u32 {
    let mut process = 0u32;
    // SAFETY: `process` is valid and writable for the call.
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    process
}

/// Whether `window` covers its whole monitor (the full monitor, not the work
/// area), or Windows says an exclusive fullscreen game is running.
///
/// Windows' "busy" state is not used: it holds while any fullscreen window is
/// open, even one behind or on another monitor, so with a fullscreen video
/// somewhere every window in front looked like a game (seen live).
fn is_fullscreen(window: HWND) -> bool {
    let mut rect = RECT::default();
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the out parameters are valid for the calls.
    let covers = unsafe {
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        GetWindowRect(window, &mut rect).is_ok() && GetMonitorInfoW(monitor, &mut info).as_bool()
    } && rect.left <= info.rcMonitor.left
        && rect.top <= info.rcMonitor.top
        && rect.right >= info.rcMonitor.right
        && rect.bottom >= info.rcMonitor.bottom;
    // SAFETY: a plain query of the shell's state.
    let notified = unsafe { SHQueryUserNotificationState() }
        .is_ok_and(|state| state == QUNS_RUNNING_D3D_FULL_SCREEN);
    covers || notified
}

/// Fullscreen often starts a moment after a game comes to the front, so the
/// window in front is looked at again now and then; a change is reported.
fn recheck() {
    // SAFETY: a plain query of the desktop.
    let front = unsafe { GetForegroundWindow() };
    if !front.is_invalid() && is_fullscreen(front) != LAST_FULLSCREEN.get() {
        FRONT.set(front.0 as isize);
        report(front);
    }
}

/// The full path of the exe behind `window`: a limited query and nothing more.
fn exe_path(window: HWND) -> Option<PathBuf> {
    let process = process_id(window);
    if process == 0 {
        return None;
    }
    // SAFETY: the one right requested is PROCESS_QUERY_LIMITED_INFORMATION,
    // which is all the anti-cheat promise at the top allows.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) }.ok()?;
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    // SAFETY: the buffer and its length are valid for the call.
    let result = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    };
    // SAFETY: the handle was opened above and is not used again.
    let _ = unsafe { CloseHandle(handle) };
    result.ok()?;
    Some(PathBuf::from(String::from_utf16_lossy(
        &buffer[..length as usize],
    )))
}

/// The app's friendly name: the exe's `FileDescription` (read from the file
/// on disk, never from the running process), or its file name without `.exe`.
pub fn friendly_name(exe: &Path) -> String {
    description(exe)
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| {
            exe.file_stem()
                .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
        })
}

/// Windows' two usual language and code page pairs, tried after the file's own.
const FALLBACK_LANGUAGES: [(u16, u16); 2] = [(0x0409, 0x04B0), (0x0409, 0x04E4)];

fn description(exe: &Path) -> Option<String> {
    let path = HSTRING::from(exe.as_os_str());
    // SAFETY: `path` is a valid, NUL-terminated wide string.
    let size = unsafe { GetFileVersionInfoSizeW(&path, None) };
    if size == 0 {
        return None;
    }
    // u32s, so the block is aligned the way version data expects.
    let mut block = vec![0u32; (size as usize).div_ceil(4)];
    // SAFETY: `block` holds at least `size` bytes.
    unsafe { GetFileVersionInfoW(&path, None, size, block.as_mut_ptr().cast()) }.ok()?;

    let mut languages = query(&block, r"\VarFileInfo\Translation")
        .map(|(pointer, bytes)| {
            (0..bytes / 4)
                .map(|pair| {
                    // SAFETY: the pointer addresses `bytes` readable bytes of
                    // `block`, as (language, code page) pairs of u16.
                    let pair = unsafe { pointer.cast::<u16>().add(pair * 2) };
                    unsafe { (pair.read_unaligned(), pair.add(1).read_unaligned()) }
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    languages.extend(FALLBACK_LANGUAGES);
    languages.into_iter().find_map(|(language, code_page)| {
        let name = format!(r"\StringFileInfo\{language:04x}{code_page:04x}\FileDescription");
        let (pointer, chars) = query(&block, &name)?;
        // SAFETY: for a string value the length counts u16 characters.
        let text = unsafe { std::slice::from_raw_parts(pointer.cast::<u16>(), chars) };
        let text = String::from_utf16_lossy(text);
        let text = text.trim_end_matches('\0');
        (!text.trim().is_empty()).then(|| text.to_owned())
    })
}

/// A value inside a version block: where it is, and its length (bytes for
/// binary values, characters for strings, as `VerQueryValueW` reports it).
fn query(block: &[u32], name: &str) -> Option<(*const u8, usize)> {
    let name = HSTRING::from(name);
    let mut pointer = std::ptr::null_mut();
    let mut length = 0u32;
    // SAFETY: `block` was filled by GetFileVersionInfoW, and the out
    // parameters are valid; the pointer returned lies inside `block`.
    let found = unsafe {
        VerQueryValueW(
            block.as_ptr().cast(),
            PCWSTR(name.as_ptr()),
            &mut pointer,
            &mut length,
        )
    };
    (found.as_bool() && !pointer.is_null() && length > 0)
        .then_some((pointer.cast_const().cast(), length as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(exe: &str, title: &str, pid: u32) -> WindowEvent {
        WindowEvent {
            at: 0,
            exe: exe.to_owned(),
            app: String::new(),
            title: title.to_owned(),
            class: String::new(),
            pid,
            fullscreen: true,
        }
    }

    #[test]
    fn the_same_window_again_is_a_repeat() {
        let mut last = None;
        assert!(!repeats(&mut last, &event("arena.exe", "Arena", 42)));
        assert!(repeats(&mut last, &event("arena.exe", "Arena", 42)));
    }

    #[test]
    fn a_relaunched_game_is_not_a_repeat() {
        // Same exe and title, new process: the engine needs its pid.
        let mut last = None;
        repeats(&mut last, &event("arena.exe", "Arena", 42));
        assert!(!repeats(&mut last, &event("arena.exe", "Arena", 43)));
    }
}
