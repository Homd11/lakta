//! Known-folder lookups, so paths are never hard-coded.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_Screenshots, FOLDERID_Videos, KF_FLAG_DONT_VERIFY,
    KNOWN_FOLDER_FLAG, SHGetKnownFolderPath,
};
use windows::core::GUID;

use crate::Result;

/// The user's real Screenshots folder, wherever OneDrive or the user moved it.
///
/// Returned even if the folder doesn't exist yet (no screenshot taken).
pub fn screenshots() -> Result<PathBuf> {
    known_folder(&FOLDERID_Screenshots, KF_FLAG_DONT_VERIFY)
}

/// `%LOCALAPPDATA%` for the current user.
pub fn local_app_data() -> Result<PathBuf> {
    known_folder(&FOLDERID_LocalAppData, KNOWN_FOLDER_FLAG(0))
}

/// Where Lakta keeps its database and thumbnails.
pub fn lakta_data_dir() -> Result<PathBuf> {
    Ok(local_app_data()?.join("Lakta"))
}

fn known_folder(id: &GUID, flags: KNOWN_FOLDER_FLAG) -> Result<PathBuf> {
    // SAFETY: `id` points to a valid GUID; the returned string is owned by us
    // and freed with CoTaskMemFree exactly once, after copying it.
    unsafe {
        let raw = SHGetKnownFolderPath(id, flags, None)?;
        let path = PathBuf::from(OsString::from_wide(raw.as_wide()));
        CoTaskMemFree(Some(raw.0 as *const _));
        Ok(path)
    }
}

/// The user's Videos folder, wherever it was moved. Game Bar saves its
/// clips and screenshots in `Captures` inside it.
pub fn videos() -> Result<PathBuf> {
    known_folder(&FOLDERID_Videos, KF_FLAG_DONT_VERIFY)
}

/// `FOLDERID_Captures`: not in the `windows` crate's generated list.
const FOLDERID_CAPTURES: GUID = GUID::from_u128(0xEDC0FE71_98D8_4F4A_B920_C8DC133CB165);

/// Game Bar's captures folder. Windows registers it as its own known
/// folder (normally `Videos\Captures`); where that lookup fails, falls back
/// to `Captures` inside the Videos folder.
pub fn captures() -> Result<PathBuf> {
    known_folder(&FOLDERID_CAPTURES, KF_FLAG_DONT_VERIFY)
        .or_else(|_| Ok(videos()?.join("Captures")))
}
