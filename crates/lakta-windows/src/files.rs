//! File attributes, read without opening the file.
//!
//! Reading attributes never downloads a cloud-only file, unlike opening it.

use std::path::Path;

use lakta_core::engine::{FileProbe, FileStat};
use windows::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileAttributesExW, GetFileAttributesW,
    GetFileExInfoStandard, GetFileInformationByHandle, INVALID_FILE_ATTRIBUTES, OPEN_EXISTING,
    WIN32_FILE_ATTRIBUTE_DATA,
};
use windows::core::{HRESULT, HSTRING};

use crate::Result;

/// The file's Windows attribute bits (`FILE_ATTRIBUTE_*`).
pub fn attributes(path: &Path) -> Result<u32> {
    let wide = HSTRING::from(path.as_os_str());
    // SAFETY: `wide` is a valid, NUL-terminated wide string for the call.
    let attributes = unsafe { GetFileAttributesW(&wide) };
    if attributes == INVALID_FILE_ATTRIBUTES {
        return Err(windows::core::Error::from_thread().into());
    }
    Ok(attributes)
}

/// The real file probe. One `GetFileAttributesExW` call per file: it needs
/// no file handle, so a cloud-only file is never touched, let alone
/// downloaded (opening a `RECALL_ON_OPEN` file would fetch part of it).
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsFiles;

impl FileProbe for WindowsFiles {
    fn stat(&self, path: &Path) -> std::result::Result<Option<FileStat>, String> {
        let wide = HSTRING::from(extended_length(path).as_os_str());
        let mut data = WIN32_FILE_ATTRIBUTE_DATA::default();
        // SAFETY: `wide` is NUL-terminated, and `data` is a valid, writable
        // WIN32_FILE_ATTRIBUTE_DATA, which is what GetFileExInfoStandard fills.
        let result = unsafe {
            GetFileAttributesExW(
                &wide,
                GetFileExInfoStandard,
                std::ptr::from_mut(&mut data).cast(),
            )
        };
        if let Err(error) = result {
            // Only "no such file or folder" means deleted. Anything else
            // (access denied, a network drive that isn't answering) says
            // nothing about whether the file exists.
            let missing = [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND]
                .iter()
                .any(|code| error.code() == HRESULT::from_win32(code.0));
            return if missing {
                Ok(None)
            } else {
                Err(error.to_string())
            };
        }
        Ok(Some(FileStat {
            size: (u64::from(data.nFileSizeHigh) << 32) | u64::from(data.nFileSizeLow),
            modified: filetime_to_unix_millis(
                data.ftLastWriteTime.dwHighDateTime,
                data.ftLastWriteTime.dwLowDateTime,
            ),
            created: filetime_to_unix_millis(
                data.ftCreationTime.dwHighDateTime,
                data.ftCreationTime.dwLowDateTime,
            ),
            attributes: data.dwFileAttributes,
        }))
    }

    fn list(&self, folder: &Path) -> std::result::Result<Vec<std::path::PathBuf>, String> {
        let entries = std::fs::read_dir(folder).map_err(|error| error.to_string())?;
        Ok(entries
            .filter_map(std::result::Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .map(|entry| entry.path())
            .collect())
    }

    fn content_hash(&self, path: &Path) -> std::result::Result<String, String> {
        let file = std::fs::File::open(extended_length(path)).map_err(|error| error.to_string())?;
        // Streamed, so a large file is never held in memory whole.
        let mut hasher = blake3::Hasher::new();
        hasher
            .update_reader(file)
            .map_err(|error| error.to_string())?;
        Ok(hasher.finalize().to_hex().to_string())
    }
}

/// Windows file times count 100 ns ticks since 1601-01-01.
fn filetime_to_unix_millis(high: u32, low: u32) -> i64 {
    const MILLIS_1601_TO_1970: i64 = 11_644_473_600_000;
    let ticks = (i64::from(high) << 32) | i64::from(low);
    ticks / 10_000 - MILLIS_1601_TO_1970
}

/// Paths near or over MAX_PATH only work with the `\?\` prefix; shorter
/// ones are left alone, because the prefix turns off Windows' path
/// clean-up (`..`, `/`).
fn extended_length(path: &Path) -> std::path::PathBuf {
    const LIMIT: usize = 240; // MAX_PATH (260) minus room for a file name
    let text = path.as_os_str().to_string_lossy();
    if text.len() < LIMIT || text.starts_with(r"\\?\") {
        return path.to_owned();
    }
    // The prefix switches off Windows' clean-up, so `/` must be spelled `\`.
    let text = text.replace('/', "\\");
    let bytes = text.as_bytes();
    if let Some(unc) = text.strip_prefix(r"\\") {
        std::path::PathBuf::from(format!(r"\\?\UNC\{unc}"))
    } else if bytes.get(1) == Some(&b':') && bytes.get(2) == Some(&b'\\') {
        std::path::PathBuf::from(format!(r"\\?\{text}"))
    } else {
        // Relative paths can't take the prefix.
        path.to_owned()
    }
}

/// Identifies a file or folder on its volume (volume serial number plus the
/// NTFS file reference, whose sequence part changes when an entry is
/// reused), so a folder deleted and recreated under the same name can be
/// told apart from the original. Opens the item for attribute queries only,
/// with no data access.
pub fn file_id(path: &Path) -> Result<u128> {
    let wide = HSTRING::from(extended_length(path).as_os_str());
    // SAFETY: `wide` is NUL-terminated; the handle is closed below, once.
    let handle = unsafe {
        CreateFileW(
            &wide,
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            // Needed to open a directory.
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )?
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: `handle` is valid and `info` is a writable BY_HANDLE_FILE_INFORMATION.
    let result = unsafe { GetFileInformationByHandle(handle, &mut info) };
    // SAFETY: `handle` came from CreateFileW above and isn't used afterwards.
    let _ = unsafe { CloseHandle(handle) };
    result?;
    Ok((u128::from(info.dwVolumeSerialNumber) << 64)
        | (u128::from(info.nFileIndexHigh) << 32)
        | u128::from(info.nFileIndexLow))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_paths_are_left_alone() {
        let path = Path::new(r"C:\Shots\a.png");

        assert_eq!(extended_length(path), path);
    }

    #[test]
    fn forward_slashes_become_backslashes_under_the_extended_prefix() {
        let long = format!("C:/Shots/{}/a.png", "x".repeat(250));

        assert_eq!(
            extended_length(Path::new(&long)),
            Path::new(&format!(r"\\?\C:\Shots\{}\a.png", "x".repeat(250)))
        );
    }

    #[test]
    fn long_paths_get_the_extended_prefix() {
        let long = format!(r"C:\{}\a.png", "x".repeat(250));

        assert_eq!(
            extended_length(Path::new(&long)),
            Path::new(&format!(r"\\?\{long}"))
        );
    }

    #[test]
    fn long_network_paths_get_the_unc_prefix() {
        let long = format!(r"\\server\share\{}\a.png", "x".repeat(250));

        assert_eq!(
            extended_length(Path::new(&long)),
            Path::new(&format!(r"\\?\UNC\server\share\{}\a.png", "x".repeat(250)))
        );
    }

    #[test]
    fn file_times_convert_to_unix_milliseconds() {
        // 2026-11-28 15:00:00.250 UTC = 1_795_878_000_250 ms since 1970.
        let ticks = (1_795_878_000_250_i64 + 11_644_473_600_000) * 10_000;

        assert_eq!(
            filetime_to_unix_millis((ticks >> 32) as u32, ticks as u32),
            1_795_878_000_250
        );
    }
}
