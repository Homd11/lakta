//! Global hotkey availability.

use std::marker::PhantomData;
use std::sync::atomic::{AtomicI32, Ordering};

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PostThreadMessageW, WM_HOTKEY, WM_QUIT,
};

/// A global hotkey: Win32 `MOD_*` modifier bits plus a virtual-key code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    pub modifiers: u32,
    pub vk: u32,
}

pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;

/// Lakta's default hotkey, Win+Shift+F.
pub const DEFAULT: Hotkey = Hotkey {
    modifiers: MOD_WIN | MOD_SHIFT,
    vk: 0x46, // 'F'
};

static NEXT_ID: AtomicI32 = AtomicI32::new(1);

/// A registered hotkey, released when dropped.
///
/// Thread-bound: Windows ties hotkeys registered without a window to the
/// registering thread, so this type is deliberately not `Send`.
#[derive(Debug)]
pub struct Registration {
    id: i32,
    _thread_bound: PhantomData<*const ()>,
}

/// Registers `hotkey` for the current thread, or `None` if something else
/// already owns it.
pub fn register(hotkey: Hotkey) -> Option<Registration> {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let modifiers = HOT_KEY_MODIFIERS(hotkey.modifiers) | MOD_NOREPEAT;
    // SAFETY: no window handle is involved; the id is unique in this process.
    let registered = unsafe { RegisterHotKey(None, id, modifiers, hotkey.vk) };
    registered.ok().map(|()| Registration {
        id,
        _thread_bound: PhantomData,
    })
}

/// A hotkey that calls back when pressed, on a thread of its own with a
/// message loop. Dropping it releases the hotkey and stops the thread.
pub struct Listener {
    thread_id: u32,
    handle: Option<std::thread::JoinHandle<()>>,
}

/// Registers `hotkey` and calls `on_press` (on the listener's thread) each
/// time it is pressed. `None` if something else already owns the hotkey.
pub fn listen(hotkey: Hotkey, on_press: impl Fn() + Send + 'static) -> Option<Listener> {
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Option<u32>>();
    let handle = std::thread::spawn(move || {
        // Windows ties the hotkey to this thread, so it is registered here
        // and lives exactly as long as the loop below.
        let Some(registration) = register(hotkey) else {
            let _ = ready_tx.send(None);
            return;
        };
        // SAFETY: plain query of the calling thread's id.
        let _ = ready_tx.send(Some(unsafe { GetCurrentThreadId() }));
        let mut message = MSG::default();
        // SAFETY: `message` is valid for the call; `GetMessageW` returns 0
        // on WM_QUIT and -1 on error, and both end the loop.
        while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
            if message.message == WM_HOTKEY {
                on_press();
            }
        }
        drop(registration);
    });
    match ready_rx.recv() {
        Ok(Some(thread_id)) => Some(Listener {
            thread_id,
            handle: Some(handle),
        }),
        _ => {
            let _ = handle.join();
            None
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // SAFETY: posting WM_QUIT to a thread id is always allowed; if the
        // thread is already gone the call just fails.
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Whether `hotkey` could be registered right now. Registers and releases it.
pub fn is_available(hotkey: Hotkey) -> bool {
    register(hotkey).is_some()
}

impl Hotkey {
    /// A readable name such as `Win+Shift+F`.
    pub fn label(&self) -> String {
        const NAMES: [(u32, &str); 4] = [
            (MOD_WIN, "Win"),
            (MOD_CONTROL, "Ctrl"),
            (MOD_ALT, "Alt"),
            (MOD_SHIFT, "Shift"),
        ];
        let mut parts: Vec<String> = NAMES
            .iter()
            .filter(|(bit, _)| self.modifiers & bit != 0)
            .map(|(_, name)| (*name).to_owned())
            .collect();
        parts.push(key_name(self.vk));
        parts.join("+")
    }
}

/// `A`–`Z`, `0`–`9` and `F1`–`F24` by name; anything else by its code.
fn key_name(vk: u32) -> String {
    const VK_F1: u32 = 0x70;
    const VK_F24: u32 = 0x87;
    match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(vk).map_or_else(String::new, String::from),
        VK_F1..=VK_F24 => format!("F{}", vk - VK_F1 + 1),
        _ => format!("VK 0x{vk:02X}"),
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: the id was registered by this thread (the type isn't Send).
        let _ = unsafe { UnregisterHotKey(None, self.id) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_the_default_hotkey() {
        assert_eq!(DEFAULT.label(), "Win+Shift+F");
    }

    #[test]
    fn labels_modifiers_in_a_fixed_order() {
        let hotkey = Hotkey {
            modifiers: MOD_SHIFT | MOD_WIN | MOD_ALT | MOD_CONTROL,
            vk: 0x31, // '1'
        };

        assert_eq!(hotkey.label(), "Win+Ctrl+Alt+Shift+1");
    }

    #[test]
    fn labels_function_keys() {
        let hotkey = Hotkey {
            modifiers: MOD_CONTROL,
            vk: 0x87, // VK_F24
        };

        assert_eq!(hotkey.label(), "Ctrl+F24");
    }

    #[test]
    fn labels_other_keys_by_code() {
        let hotkey = Hotkey {
            modifiers: MOD_ALT,
            vk: 0xBA,
        };

        assert_eq!(hotkey.label(), "Alt+VK 0xBA");
    }
}
