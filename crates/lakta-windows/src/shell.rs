//! Opening a file in its default app, and showing it in Explorer.

use std::path::Path;

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::{
    ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, w};

use crate::{Error, Result};

/// Opens the file in the app Windows has chosen for its type.
pub fn open(path: &Path) -> Result<()> {
    if !path.is_file() {
        return Err(Error::Missing(path.to_owned()));
    }
    let full = std::path::absolute(path)?;
    // SAFETY: plain strings; the call has no other inputs.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(full.as_os_str()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    // By the API's contract, a value above 32 means success.
    if result.0 as usize > 32 {
        Ok(())
    } else {
        Err(Error::Shell(format!(
            "ShellExecute returned {}",
            result.0 as usize
        )))
    }
}

/// Opens an Explorer window with the file selected. Built on the shell's item
/// lists rather than an `explorer /select,` command line, whose quoting breaks
/// on commas and other characters in paths.
pub fn reveal(path: &Path) -> Result<()> {
    if !path.exists() {
        return Err(Error::Missing(path.to_owned()));
    }
    let full = std::path::absolute(path)?;
    // The shell wants a single-threaded apartment, which the calling thread
    // may not be in, so use one of its own.
    std::thread::spawn(move || reveal_on_this_thread(&full))
        .join()
        .map_err(|_| Error::Shell("the Explorer thread panicked".to_owned()))?
}

fn reveal_on_this_thread(full: &Path) -> Result<()> {
    // SAFETY: balanced with `CoUninitialize` below; every pointer passed to
    // the shell comes from `ILCreateFromPathW` and is freed once.
    unsafe {
        let initialised = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let item = ILCreateFromPathW(&HSTRING::from(full.as_os_str()));
        let result = if item.is_null() {
            Err(Error::Missing(full.to_owned()))
        } else {
            // With no child items, the one item is opened in its folder and
            // selected.
            let shown = SHOpenFolderAndSelectItems(item, None, 0);
            ILFree(Some(item));
            shown.map_err(Error::from)
        };
        if initialised {
            CoUninitialize();
        }
        result
    }
}
