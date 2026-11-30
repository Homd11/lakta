//! Which processes are still running, for ending game sessions.
//!
//! Anti-cheat promise: this never opens a process. It reads the system's
//! process list (a Toolhelp snapshot), which needs no access to any game.

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};

use crate::Result;

/// The ones of `pids` that are running now, in the order given.
pub fn alive(pids: &[u32]) -> Result<Vec<u32>> {
    if pids.is_empty() {
        return Ok(Vec::new());
    }
    // SAFETY: a snapshot of the process list; the handle is closed below.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }?;
    let mut running = Vec::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: `entry` is valid, with its size set, for the calls.
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok();
    while more {
        running.push(entry.th32ProcessID);
        more = unsafe { Process32NextW(snapshot, &mut entry) }.is_ok();
    }
    // SAFETY: the handle was opened above and is not used again.
    let _ = unsafe { CloseHandle(snapshot) };
    Ok(pids
        .iter()
        .copied()
        .filter(|pid| running.contains(pid))
        .collect())
}
