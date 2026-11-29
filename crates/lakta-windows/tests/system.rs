//! Tests for folders, file attributes, hotkeys and Windows version.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

mod common;

use lakta_core::files::is_cloud_only;
use lakta_windows::hotkey::{self, Hotkey, MOD_ALT, MOD_CONTROL, MOD_SHIFT};
use lakta_windows::{files, folders, system};

/// Ctrl+Alt+Shift plus a high function key: combinations nothing should use.
/// Each test gets its own key because tests run in parallel and hotkeys are
/// global to the whole desktop.
const fn unusual(function_key: u32) -> Hotkey {
    Hotkey {
        modifiers: MOD_CONTROL | MOD_ALT | MOD_SHIFT,
        vk: 0x7F + function_key - 16, // VK_F16 = 0x7F
    }
}

#[test]
fn screenshots_folder_is_an_absolute_path() {
    let path = folders::screenshots().unwrap();

    assert!(path.is_absolute(), "got {}", path.display());
}

#[test]
fn local_app_data_exists() {
    assert!(folders::local_app_data().unwrap().is_dir());
}

#[test]
fn lakta_data_dir_is_inside_local_app_data() {
    let data = folders::lakta_data_dir().unwrap();

    assert_eq!(data.parent().unwrap(), folders::local_app_data().unwrap());
    assert_eq!(data.file_name().unwrap(), "Lakta");
}

#[test]
fn a_normal_local_file_is_not_cloud_only() {
    let dir = common::temp_dir("attrs");
    let path = dir.join("local.txt");
    std::fs::write(&path, b"hello").unwrap();

    assert!(!is_cloud_only(files::attributes(&path).unwrap()));
}

#[test]
fn reading_attributes_of_a_missing_file_is_an_error() {
    assert!(files::attributes(std::path::Path::new("Z:\\nope\\missing.png")).is_err());
}

#[test]
fn windows_build_is_plausible() {
    // Windows 10's first build was 10240.
    assert!(system::windows_build().unwrap() >= 10240);
}

/// True on CI, where the runner may have no interactive desktop and so may
/// not accept global hotkeys. These tests still run on every dev PC.
fn skip_hotkey_tests_on_ci() -> bool {
    let on_ci = std::env::var_os("CI").is_some();
    if on_ci {
        eprintln!("skipped: CI runner may have no interactive desktop for global hotkeys");
    }
    on_ci
}

#[test]
fn an_unused_hotkey_is_available() {
    if skip_hotkey_tests_on_ci() {
        return;
    }
    assert!(hotkey::is_available(unusual(22)));
}

#[test]
fn a_hotkey_someone_holds_is_not_available() {
    if skip_hotkey_tests_on_ci() {
        return;
    }
    let _held = hotkey::register(unusual(23)).expect("first registration");

    assert!(!hotkey::is_available(unusual(23)));
}

#[test]
fn releasing_a_hotkey_makes_it_available_again() {
    if skip_hotkey_tests_on_ci() {
        return;
    }
    drop(hotkey::register(unusual(24)).expect("first registration"));

    assert!(hotkey::is_available(unusual(24)));
}

#[test]
fn the_windows_clock_reports_a_real_time_zone_offset() {
    use lakta_core::engine::Clock;

    let clock = system::WindowsClock;
    let offset = clock.utc_offset();

    // Real offsets run from UTC-12 to UTC+14, in quarter hours.
    assert!(
        (-12 * 3600..=14 * 3600).contains(&offset),
        "offset {offset}"
    );
    assert_eq!(offset % 900, 0, "offset {offset}");
}

#[test]
fn the_windows_clock_has_a_monotonic_time_apart_from_the_wall_clock() {
    use lakta_core::engine::Clock;

    let clock = system::WindowsClock;
    let before = clock.monotonic_millis();
    std::thread::sleep(std::time::Duration::from_millis(30));
    let after = clock.monotonic_millis();

    assert!(after - before >= 25, "{before} -> {after}");
    assert!(
        after < clock.now_millis() / 2,
        "counts from startup, not 1970"
    );
}

#[test]
fn the_windows_clock_tells_the_current_time() {
    use lakta_core::engine::Clock;

    let system_now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;

    assert!((system::WindowsClock.now() - system_now).abs() <= 2);
}

#[test]
fn the_offset_now_is_the_current_offset() {
    use lakta_core::engine::Clock;

    let clock = system::WindowsClock;

    assert_eq!(clock.utc_offset_at(clock.now()), clock.utc_offset());
}

#[test]
fn offsets_in_january_and_july_are_real_time_zone_offsets() {
    use lakta_core::engine::Clock;

    // 2025-01-15 and 2025-07-15 at noon UTC. CI runners may be on UTC, so
    // the two aren't required to differ.
    for time in [1_736_942_400, 1_752_580_800] {
        let offset = system::WindowsClock.utc_offset_at(time);

        assert!(
            (-12 * 3600..=14 * 3600).contains(&offset),
            "offset {offset}"
        );
        assert_eq!(offset % 900, 0, "offset {offset}");
    }
}

#[test]
fn a_listening_hotkey_is_held_until_it_is_dropped() {
    if skip_hotkey_tests_on_ci() {
        return;
    }
    let listener = hotkey::listen(unusual(21), || {}).expect("first listener");

    assert!(!hotkey::is_available(unusual(21)));
    assert!(hotkey::listen(unusual(21), || {}).is_none());
    drop(listener);
    assert!(hotkey::is_available(unusual(21)));
}

#[test]
fn the_taskbar_theme_can_be_read() {
    // Either answer is fine; reading it must not fail or panic.
    let _ = system::taskbar_uses_light_theme();
}
