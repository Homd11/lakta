//! Tests for the foreground-window tracker's helpers. The hooks themselves
//! are checked by hand: they need a real desktop with windows changing.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

mod common;

use std::path::PathBuf;

use lakta_windows::foreground;
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;

fn system_dir() -> PathBuf {
    let mut buffer = [0u16; 260];
    // SAFETY: the buffer is valid and writable for the call.
    let length = unsafe { GetSystemDirectoryW(Some(&mut buffer)) } as usize;
    assert!(length > 0 && length < buffer.len());
    PathBuf::from(String::from_utf16(&buffer[..length]).unwrap())
}

#[test]
fn a_system_exe_is_named_by_its_file_description() {
    let name = foreground::friendly_name(&system_dir().join("svchost.exe"));

    // Whatever the language, the description isn't just the file's name.
    assert!(!name.is_empty());
    assert_ne!(name.to_lowercase(), "svchost");
}

#[test]
fn an_exe_without_version_info_is_named_by_its_stem() {
    let dir = common::temp_dir("foreground-stem");
    let exe = dir.join("MyGame-Win64-Shipping.exe");
    std::fs::write(&exe, b"not a real executable").unwrap();

    assert_eq!(foreground::friendly_name(&exe), "MyGame-Win64-Shipping");
}

#[test]
fn a_missing_exe_is_named_by_its_stem_too() {
    assert_eq!(
        foreground::friendly_name(std::path::Path::new(r"C:\no\such\Thing.exe")),
        "Thing"
    );
}

#[test]
fn the_tracker_starts_and_stops() {
    let tracker = foreground::start(|_event| {}).unwrap();

    drop(tracker);
}
