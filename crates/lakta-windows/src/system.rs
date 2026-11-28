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

/// The real clock: system time and the Windows time zone (with daylight
/// saving applied when it's in effect).
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsClock;

impl lakta_core::engine::Clock for WindowsClock {
    fn now(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() as i64)
    }

    fn now_millis(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as i64)
    }

    fn utc_offset(&self) -> i32 {
        use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};

        // TIME_ZONE_ID_DAYLIGHT (in SystemServices; not worth another feature).
        const DAYLIGHT: u32 = 2;

        let mut zone = TIME_ZONE_INFORMATION::default();
        // SAFETY: `zone` is a valid, writable TIME_ZONE_INFORMATION.
        let state = unsafe { GetTimeZoneInformation(&mut zone) };
        // Windows' biases are minutes to *add* to local time to get UTC.
        let bias = if state == DAYLIGHT {
            zone.Bias + zone.DaylightBias
        } else {
            zone.Bias + zone.StandardBias
        };
        -bias * 60
    }
}
