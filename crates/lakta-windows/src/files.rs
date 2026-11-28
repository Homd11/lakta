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
