//! Windows version information, from the registry.

use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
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

/// Whether the taskbar (and tray) is light, from the user's theme setting.
/// Dark when the setting is missing, as on a fresh Windows 10.
pub fn taskbar_uses_light_theme() -> bool {
    let mut value: u32 = 0;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `value` and its byte size are valid for the call.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    status.is_ok() && value != 0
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

    fn monotonic_millis(&self) -> i64 {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START
            .get_or_init(std::time::Instant::now)
            .elapsed()
            .as_millis() as i64
    }

    fn utc_offset(&self) -> i32 {
        self.utc_offset_at(self.now())
    }

    fn utc_offset_at(&self, unix_secs: i64) -> i32 {
        use lakta_core::query::{civil_from_days, days_from_civil};
        use windows::Win32::Foundation::SYSTEMTIME;
        use windows::Win32::System::Time::{
            DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation,
            SystemTimeToTzSpecificLocalTimeEx,
        };

        let days = unix_secs.div_euclid(86_400);
        let second_of_day = unix_secs.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        let utc = SYSTEMTIME {
            wYear: year as u16,
            wMonth: month as u16,
            wDay: day as u16,
            wHour: (second_of_day / 3600) as u16,
            wMinute: (second_of_day % 3600 / 60) as u16,
            wSecond: (second_of_day % 60) as u16,
            ..SYSTEMTIME::default()
        };

        let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
        let mut local = SYSTEMTIME::default();
        // SAFETY: all pointers are valid for the calls. The dynamic zone
        // carries the per-year daylight-saving rules, so past years use the
        // rules that applied then (Egypt's changed in 2023).
        let converted = unsafe {
            GetDynamicTimeZoneInformation(&mut zone);
            SystemTimeToTzSpecificLocalTimeEx(Some(&zone), &utc, &mut local)
        };
        if converted.is_err() {
            return 0;
        }
        let local_days = days_from_civil(
            i64::from(local.wYear),
            u32::from(local.wMonth),
            u32::from(local.wDay),
        );
        let local_secs = local_days * 86_400
            + i64::from(local.wHour) * 3600
            + i64::from(local.wMinute) * 60
            + i64::from(local.wSecond);
        (local_secs - unix_secs) as i32
    }
}
