//! The Windows folder picker.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
};

use crate::{Error, Result};

/// Asks the user for a folder, with `owner` (a window handle, 0 for none) as
/// the dialog's owner. `None` when they cancel. Blocks until the dialog
/// closes, on a thread of its own: the dialog wants a single-threaded
/// apartment, which the caller may not be in.
pub fn pick_folder(owner: isize) -> Result<Option<PathBuf>> {
    std::thread::spawn(move || pick_on_this_thread(owner))
        .join()
        .map_err(|_| Error::Shell("the folder picker thread panicked".to_owned()))?
}

fn pick_on_this_thread(owner: isize) -> Result<Option<PathBuf>> {
    // SAFETY: balanced with `CoUninitialize` below; the shell item's string
    // is freed once, after it is copied.
    unsafe {
        let initialised = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let picked = show(owner);
        if initialised {
            CoUninitialize();
        }
        picked
    }
}

/// # Safety
/// COM must be initialised on the calling thread.
unsafe fn show(owner: isize) -> Result<Option<PathBuf>> {
    // SAFETY: plain COM calls on an object made here.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let options = dialog.GetOptions()?;
        dialog.SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        match dialog.Show(Some(HWND(owner as *mut _))) {
            Ok(()) => {}
            Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            Err(error) => return Err(error.into()),
        }
        let item = dialog.GetResult()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = PathBuf::from(OsString::from_wide(name.as_wide()));
        CoTaskMemFree(Some(name.0 as *const _));
        Ok(Some(path))
    }
}
