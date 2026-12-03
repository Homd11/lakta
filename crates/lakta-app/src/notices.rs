//! Which notices the window shows at startup.

/// The Windows build to judge by: `LAKTA_FAKE_WINDOWS_BUILD` (a number, for
/// testing the Windows 10 notice on Windows 11) or else the real one.
pub fn effective_build(real: u32, fake: Option<&str>) -> u32 {
    fake.and_then(|text| text.trim().parse().ok())
        .unwrap_or(real)
}

/// The notice ids for `init()`, in display order.
///
/// - `win10`: Windows 10 (build below 22000) doesn't save Win+Shift+S
///   snips, unless the user already dismissed the explanation.
/// - `noOcr`: no text-recognition language is installed.
/// - `hotkey`: the shortcut couldn't be registered.
/// - `settings`: `settings.json` was broken; it was kept aside and the
///   defaults are in use.
pub fn select(
    build: u32,
    dismissed: &[String],
    no_ocr: bool,
    hotkey_failed: bool,
    settings_broken: bool,
) -> Vec<&'static str> {
    let mut notices = Vec::new();
    if !lakta_core::winver::snipping_tool_saves_files(build)
        && !dismissed.iter().any(|id| id == "win10")
    {
        notices.push("win10");
    }
    if no_ocr {
        notices.push("noOcr");
    }
    if hotkey_failed {
        notices.push("hotkey");
    }
    if settings_broken {
        notices.push("settings");
    }
    notices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_11_has_no_snip_notice() {
        assert!(select(26100, &[], false, false, false).is_empty());
        assert!(select(22000, &[], false, false, false).is_empty());
    }

    #[test]
    fn windows_10_gets_the_snip_notice_until_dismissed() {
        assert_eq!(select(19045, &[], false, false, false), vec!["win10"]);
        assert!(select(19045, &["win10".to_owned()], false, false, false).is_empty());
    }

    #[test]
    fn dismissing_something_else_keeps_the_snip_notice() {
        assert_eq!(
            select(19045, &["other".to_owned()], false, false, false),
            vec!["win10"]
        );
    }

    #[test]
    fn every_problem_is_listed_in_order() {
        assert_eq!(
            select(19045, &[], true, true, true),
            vec!["win10", "noOcr", "hotkey", "settings"]
        );
        assert_eq!(select(26100, &[], false, true, false), vec!["hotkey"]);
    }

    #[test]
    fn the_fake_build_overrides_the_real_one() {
        assert_eq!(effective_build(26100, Some("19045")), 19045);
        assert_eq!(effective_build(26100, Some(" 19045 ")), 19045);
    }

    #[test]
    fn a_missing_or_bad_fake_build_means_the_real_one() {
        assert_eq!(effective_build(26100, None), 26100);
        assert_eq!(effective_build(26100, Some("ten")), 26100);
        assert_eq!(effective_build(26100, Some("")), 26100);
    }
}
