//! File attributes, read without opening the file.
//!
//! Reading attributes never downloads a cloud-only file, unlike opening it.

use std::path::Path;

use windows::Win32::Storage::FileSystem::{GetFileAttributesW, INVALID_FILE_ATTRIBUTES};
use windows::core::HSTRING;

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

/// The real file probe: looks at files without opening them, so a
/// cloud-only file is never downloaded.
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsFiles;

impl lakta_core::engine::FileProbe for WindowsFiles {
    fn stat(
        &self,
        path: &Path,
    ) -> std::result::Result<Option<lakta_core::engine::FileStat>, String> {
        let metadata = match std::fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |since| since.as_secs() as i64);
        let attributes = attributes(path).map_err(|error| error.to_string())?;
        Ok(Some(lakta_core::engine::FileStat {
            size: metadata.len(),
            modified,
            attributes,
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
}
