//! Start with Windows: one value under `HKCU\...\Run`.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW,
};
use windows::core::{HSTRING, PCWSTR};

use crate::{Error, Result};

/// The value Lakta uses under the Run key.
pub const VALUE_NAME: &str = "Lakta";

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// An open registry key, closed when dropped.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful open and is closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn check(code: WIN32_ERROR) -> Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(Error::Windows(windows::core::Error::from_hresult(
            code.to_hresult(),
        )))
    }
}

/// The Run key, opened for reading (`None` when it doesn't exist) or created
/// for writing.
fn open(write: bool) -> Result<Option<Key>> {
    let mut hkey = HKEY::default();
    let subkey = HSTRING::from(RUN_KEY);
    // SAFETY: `subkey` is a valid NUL-terminated string and `hkey` a valid out slot.
    let code = unsafe {
        if write {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                &subkey,
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE | KEY_QUERY_VALUE,
                None,
                &mut hkey,
                None,
            )
        } else {
            RegOpenKeyExW(HKEY_CURRENT_USER, &subkey, None, KEY_QUERY_VALUE, &mut hkey)
        }
    };
    if code == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    check(code)?;
    Ok(Some(Key(hkey)))
}

/// The command stored for `name`, or `None` when there is none.
pub fn command_of(name: &str) -> Result<Option<String>> {
    let Some(key) = open(false)? else {
        return Ok(None);
    };
    let name = HSTRING::from(name);
    let mut size = 0u32;
    // SAFETY: the first call only asks how big the data is.
    let code = unsafe { RegQueryValueExW(key.0, &name, None, None, None, Some(&mut size)) };
    if code == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    check(code)?;
    let mut data = vec![0u16; (size as usize).div_ceil(2)];
    let mut kind = REG_VALUE_TYPE::default();
    let mut capacity = (data.len() * 2) as u32;
    // SAFETY: `data` has `capacity` bytes; the key and name are valid.
    let code = unsafe {
        RegQueryValueExW(
            key.0,
            &name,
            None,
            Some(&mut kind),
            Some(data.as_mut_ptr().cast()),
            Some(&mut capacity),
        )
    };
    check(code)?;
    let length = (capacity as usize / 2).min(data.len());
    let text = String::from_utf16_lossy(&data[..length]);
    Ok(Some(text.trim_end_matches('\0').to_owned()))
}

/// Adds (`true`) or removes (`false`) the value `name`; its data is the
/// quoted path of `exe`. Removing a value that isn't there is fine.
pub fn set_named(name: &str, enabled: bool, exe: &Path) -> Result<()> {
    let name = HSTRING::from(name);
    if !enabled {
        let Some(key) = open_for_delete()? else {
            return Ok(());
        };
        // SAFETY: valid key and name.
        let code = unsafe { RegDeleteValueW(key.0, &name) };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        return check(code);
    }
    let Some(key) = open(true)? else {
        return Err(Error::Shell("the Run key could not be created".to_owned()));
    };
    let mut wide: Vec<u16> = std::ffi::OsString::from("\"")
        .encode_wide()
        .chain(exe.as_os_str().encode_wide())
        .chain(std::iter::once(u16::from(b'"')))
        .collect();
    wide.push(0);
    let bytes: Vec<u8> = wide.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    // SAFETY: valid key and name; `bytes` is the whole REG_SZ data.
    check(unsafe { RegSetValueExW(key.0, &name, None, REG_SZ, Some(&bytes)) })
}

/// The Run key opened for removing a value, or `None` if it isn't there.
fn open_for_delete() -> Result<Option<Key>> {
    let mut hkey = HKEY::default();
    let subkey = HSTRING::from(RUN_KEY);
    // SAFETY: valid string and out slot.
    let code = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &subkey, None, KEY_SET_VALUE, &mut hkey) };
    if code == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    check(code)?;
    Ok(Some(Key(hkey)))
}

/// Whether Lakta starts with Windows.
pub fn is_enabled() -> Result<bool> {
    Ok(command_of(VALUE_NAME)?.is_some())
}

/// Makes Lakta start (or not) with Windows, running `exe`.
pub fn set(enabled: bool, exe: &Path) -> Result<()> {
    set_named(VALUE_NAME, enabled, exe)
}
