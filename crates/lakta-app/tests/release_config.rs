//! The installer settings and what ships with them. The installer itself is
//! built by hand (`cargo tauri build`), so these checks keep its inputs honest.

#![allow(clippy::expect_used)]
use std::path::{Path, PathBuf};

use serde_json::Value;

fn app_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn config() -> Value {
    let text = std::fs::read_to_string(app_dir().join("tauri.conf.json")).expect("read config");
    serde_json::from_str(&text).expect("config is JSON")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn builds_only_a_per_user_nsis_installer_in_english_and_arabic() {
    let config = config();
    let bundle = &config["bundle"];
    assert_eq!(bundle["active"], true);
    assert_eq!(bundle["targets"], serde_json::json!(["nsis"]));
    let nsis = &bundle["windows"]["nsis"];
    assert_eq!(nsis["installMode"], "currentUser");
    assert_eq!(nsis["languages"], serde_json::json!(["English", "Arabic"]));
}

#[test]
fn version_matches_the_crate() {
    assert_eq!(config()["version"], env!("CARGO_PKG_VERSION"));
}

#[test]
fn uninstall_hooks_remove_autostart_and_the_data_folder_on_request() {
    let config = config();
    let hooks = config["bundle"]["windows"]["nsis"]["installerHooks"]
        .as_str()
        .expect("installerHooks is set");
    let text = read(&app_dir().join(hooks));
    // The Run value Lakta writes must be the one the uninstaller removes.
    assert_eq!(lakta_windows::autostart::VALUE_NAME, "Lakta");
    assert!(text.contains(
        r#"DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Lakta""#
    ));
    // Tauri's checkbox decides; the folder is named after the product.
    assert!(text.contains("$DeleteAppDataCheckboxState"));
    assert!(text.contains(r#"RmDir /r "$LOCALAPPDATA\Lakta""#));
    // Tauri's hook list needs all four macros defined.
    for name in ["PREINSTALL", "POSTINSTALL", "PREUNINSTALL", "POSTUNINSTALL"] {
        assert!(text.contains(&format!("!macro NSIS_HOOK_{name}")), "{name}");
    }
}

#[test]
fn the_data_checkbox_says_what_goes_with_it() {
    let config = config();
    let files = &config["bundle"]["windows"]["nsis"]["customLanguageFiles"];
    for (language, words) in [
        ("English", ["index", "tags"]),
        ("Arabic", ["الفهرس", "الوسوم"]),
    ] {
        let path = files[language].as_str().expect("custom language file");
        let text = read(&app_dir().join(path));
        let line = text
            .lines()
            .find(|line| line.starts_with("LangString deleteAppData "))
            .expect("deleteAppData line");
        for word in words {
            assert!(line.contains(word), "{language}: {line}");
        }
    }
}

#[test]
fn every_window_keeps_its_webview2_profile_in_the_data_folder() {
    // A window built without `data_directory` would put WebView2's profile in
    // `%LOCALAPPDATA%\dev.lakta.app`, outside Lakta's folder.
    let mut builders = 0;
    for entry in std::fs::read_dir(app_dir().join("src")).expect("src") {
        let path = entry.expect("entry").path();
        let text = read(&path);
        let built = text.matches("WebviewWindowBuilder::new(").count();
        builders += built;
        assert_eq!(
            text.matches(".data_directory(").count(),
            built,
            "{}",
            path.display()
        );
    }
    assert_eq!(builders, 4);
}

#[test]
fn every_window_turns_off_webview2s_own_network_use() {
    // Seen live: without these, WebView2 probed secure DNS at dns.google,
    // fetched Edge's config and sent network-error reports. Every window on
    // one profile must pass the same switches, or WebView2 refuses to start.
    for entry in std::fs::read_dir(app_dir().join("src")).expect("src") {
        let path = entry.expect("entry").path();
        let text = read(&path);
        assert_eq!(
            text.matches(".additional_browser_args(window::BROWSER_ARGS)")
                .count()
                + text
                    .matches(".additional_browser_args(BROWSER_ARGS)")
                    .count(),
            text.matches("WebviewWindowBuilder::new(").count(),
            "{}",
            path.display()
        );
    }
    let window = read(&app_dir().join("src").join("window.rs"));
    for switch in [
        "msSmartScreenProtection",
        "DnsOverHttpsUpgrade",
        "--disable-background-networking",
        "--disable-component-update",
        "--disable-domain-reliability",
        "--no-pings",
    ] {
        assert!(window.contains(switch), "BROWSER_ARGS lacks {switch}");
    }
}

#[test]
fn the_download_links_keep_working_after_the_next_release() {
    // `releases/latest/download/<name>` only finds an asset of exactly that
    // name, so the READMEs link to one without a version, which every
    // release uploads next to the versioned installer.
    let repo = app_dir().join("../..");
    let workflow = read(&repo.join(".github/workflows/release.yml"));
    assert!(workflow.contains("Lakta-setup.exe"));
    for readme in ["README.md", "README.ar.md"] {
        let text = read(&repo.join(readme));
        assert!(
            text.contains("releases/latest/download/Lakta-setup.exe"),
            "{readme}"
        );
        assert!(!text.contains("latest/download/Lakta_"), "{readme}");
    }
}
