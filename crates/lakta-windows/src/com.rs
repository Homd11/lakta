//! Per-thread COM / WinRT initialization.

use std::cell::Cell;

use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

thread_local! {
    static INITIALIZED: Cell<bool> = const { Cell::new(false) };
}

/// Makes sure COM is initialized on the current thread before a WinRT call.
///
/// Uses the multithreaded apartment. If the thread already joined an
/// apartment (`S_FALSE` or `RPC_E_CHANGED_MODE`), the WinRT calls Lakta makes
/// still work, so the result is deliberately ignored. COM stays initialized
/// for the thread's lifetime.
pub(crate) fn ensure() {
    INITIALIZED.with(|done| {
        if !done.get() {
            // SAFETY: CoInitializeEx has no preconditions beyond being called
            // on the thread it initializes, which `thread_local` guarantees.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            done.set(true);
        }
    });
}
