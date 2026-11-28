//! Windows version information, from the registry.

use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::{PCWSTR, w};

use crate::{Error, Result};

const CURRENT_VERSION: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");

/// The Windows build number, e.g. 26100.
pub fn windows_build() -> Result<u32> {
    let build = read_string(w!("CurrentBuild"))?;
    build
        .trim()
        .parse()
        .map_err(|_| Error::InvalidImage(format!("unexpected CurrentBuild value {build:?}")))
}

/// The marketing version, e.g. "24H2", when Windows reports one.
pub fn windows_display_version() -> Option<String> {
    read_string(w!("DisplayVersion")).ok()
}

fn read_string(name: PCWSTR) -> Result<String> {
    let mut buffer = [0u16; 256];
    let mut size = size_of_val(&buffer) as u32;
    // SAFETY: the buffer and its byte size are valid for the call.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            CURRENT_VERSION,
            name,
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    status.ok()?;
    let chars = (size as usize / 2).saturating_sub(1); // drop the trailing NUL
    Ok(String::from_utf16_lossy(&buffer[..chars]))
}
