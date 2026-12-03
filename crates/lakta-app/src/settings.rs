//! The user's settings, kept in `settings.json` next to the index.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use lakta_core::files::path_key;

use lakta_windows::hotkey::{self, Hotkey};
use serde::{Deserialize, Serialize};

/// What the user can change. A missing or broken file means these defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Hide the search window instead of closing it, so it opens at once.
    pub keep_window_ready: bool,
    /// The global shortcut as text, such as `Win+Shift+F`.
    pub hotkey: String,
    /// Notices the user has dismissed for good.
    pub dismissed_notices: Vec<String>,
    /// Per-app choices that beat game detection, by exe name: `true` is
    /// always a game, `false` never.
    pub game_overrides: HashMap<String, bool>,
    /// Show the in-game hint after a screenshot taken in a game.
    pub game_hint: bool,
    /// The folders to read, as the user set them; `None` means the defaults
    /// (Screenshots, and Captures when it exists).
    pub folders: Option<Vec<String>>,
    /// Folders left out, with everything inside them.
    pub skipped_folders: Vec<String>,
    /// The OCR languages turned on (tags); `None` means the default.
    pub ocr_languages: Option<Vec<String>>,
    /// The window language: `auto` (follow Windows), `en` or `ar`.
    pub language: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            keep_window_ready: true,
            hotkey: hotkey::DEFAULT.label(),
            dismissed_notices: Vec::new(),
            game_overrides: HashMap::new(),
            game_hint: true,
            folders: None,
            skipped_folders: Vec::new(),
            ocr_languages: None,
            language: "auto".to_owned(),
        }
    }
}

/// What the user chose for an app in the Games list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameChoice {
    Auto,
    Game,
    NotGame,
}

impl GameChoice {
    /// The name the window uses.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "auto" => Some(Self::Auto),
            "game" => Some(Self::Game),
            "notGame" => Some(Self::NotGame),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Game => "game",
            Self::NotGame => "notGame",
        }
    }
}

/// Whether `path` is already in `list`, compared in the canonical form.
fn contains(list: &[String], path: &Path) -> bool {
    let key = path_key(path);
    list.iter().any(|other| path_key(Path::new(other)) == key)
}

fn without(list: &[String], path: &Path) -> Vec<String> {
    let key = path_key(path);
    list.iter()
        .filter(|other| path_key(Path::new(other)) != key)
        .cloned()
        .collect()
}

/// The language the window and tray speak: the user's choice, or the
/// Windows display language's tag when it is `auto` (or unknown).
pub fn effective_language(setting: &str, windows: &str) -> String {
    match setting {
        "en" | "ar" => setting.to_owned(),
        _ => windows.to_owned(),
    }
}

impl Settings {
    /// Reads `path`; anything unreadable gives the defaults.
    #[cfg(test)]
    pub fn load(path: &Path) -> Self {
        Self::load_reporting(path).0
    }

    /// Reads `path`, and says whether the file was broken. A missing or
    /// broken file gives the defaults; a broken one is renamed to
    /// `settings.json.bad`, so the next change doesn't overwrite what the
    /// user had.
    pub fn load_reporting(path: &Path) -> (Self, bool) {
        let Ok(text) = std::fs::read_to_string(path) else {
            return (Self::default(), false);
        };
        match serde_json::from_str(&text) {
            Ok(settings) => (settings, false),
            Err(error) => {
                // Where, never what: the file names the user's folders.
                eprintln!(
                    "settings.json can't be read (line {}, column {}); using the defaults",
                    error.line(),
                    error.column()
                );
                if let Err(error) = std::fs::rename(path, path.with_extension("json.bad")) {
                    eprintln!("settings.json couldn't be kept aside: {}", error.kind());
                }
                (Self::default(), true)
            }
        }
    }

    /// Writes the settings all at once (a temp file, then a rename), so a
    /// crash never leaves half a file.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let temp = path.with_extension("json.tmp");
        std::fs::write(&temp, text)?;
        std::fs::rename(&temp, path)
    }

    /// The shortcut to register: the saved one, or the default when the
    /// saved text isn't a shortcut.
    pub fn hotkey(&self) -> Hotkey {
        parse_hotkey(&self.hotkey).unwrap_or(hotkey::DEFAULT)
    }

    /// The folders to read: the user's list, or `defaults`.
    pub fn watched(&self, defaults: &[PathBuf]) -> Vec<PathBuf> {
        match &self.folders {
            Some(list) => list.iter().map(PathBuf::from).collect(),
            None => defaults.to_vec(),
        }
    }

    /// Adds `path` to the folders to read (starting from `defaults` if the
    /// user has not set a list yet). `false` if it was already there.
    pub fn add_watched(&mut self, defaults: &[PathBuf], path: &Path) -> bool {
        let mut list = self.watched_strings(defaults);
        if contains(&list, path) {
            return false;
        }
        list.push(path.display().to_string());
        self.folders = Some(list);
        true
    }

    /// Stops reading `path`. `false` if it wasn't in the list.
    pub fn remove_watched(&mut self, defaults: &[PathBuf], path: &Path) -> bool {
        let list = self.watched_strings(defaults);
        if !contains(&list, path) {
            return false;
        }
        self.folders = Some(without(&list, path));
        true
    }

    fn watched_strings(&self, defaults: &[PathBuf]) -> Vec<String> {
        self.watched(defaults)
            .iter()
            .map(|folder| folder.display().to_string())
            .collect()
    }

    /// Leaves `path` (and everything inside it) out. `false` if it already was.
    pub fn add_skipped(&mut self, path: &Path) -> bool {
        if contains(&self.skipped_folders, path) {
            return false;
        }
        self.skipped_folders.push(path.display().to_string());
        true
    }

    /// Reads `path` again. `false` if it wasn't skipped.
    pub fn remove_skipped(&mut self, path: &Path) -> bool {
        if !contains(&self.skipped_folders, path) {
            return false;
        }
        self.skipped_folders = without(&self.skipped_folders, path);
        true
    }

    /// Records the choice for `exe`; the exe's letter case is not significant.
    pub fn set_game_choice(&mut self, exe: &str, choice: GameChoice) {
        self.game_overrides
            .retain(|known, _| !known.eq_ignore_ascii_case(exe));
        match choice {
            GameChoice::Auto => {}
            GameChoice::Game => {
                self.game_overrides.insert(exe.to_owned(), true);
            }
            GameChoice::NotGame => {
                self.game_overrides.insert(exe.to_owned(), false);
            }
        }
    }

    /// The choice recorded for `exe`.
    pub fn game_choice(&self, exe: &str) -> GameChoice {
        self.game_overrides
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(exe))
            .map_or(GameChoice::Auto, |(_, &game)| {
                if game {
                    GameChoice::Game
                } else {
                    GameChoice::NotGame
                }
            })
    }

    /// Remembers that the user dismissed `id`.
    pub fn dismiss(&mut self, id: &str) {
        if !self.dismissed_notices.iter().any(|known| known == id) {
            self.dismissed_notices.push(id.to_owned());
        }
    }
}

/// `Win+Shift+F` back into a shortcut: the inverse of `Hotkey::label`.
pub fn parse_hotkey(text: &str) -> Option<Hotkey> {
    let mut modifiers = 0;
    let mut key = None;
    for part in text.split('+').map(str::trim) {
        let bit = match part.to_ascii_lowercase().as_str() {
            "win" => hotkey::MOD_WIN,
            "ctrl" => hotkey::MOD_CONTROL,
            "alt" => hotkey::MOD_ALT,
            "shift" => hotkey::MOD_SHIFT,
            _ => {
                if key.replace(key_code(part)?).is_some() {
                    return None;
                }
                continue;
            }
        };
        modifiers |= bit;
    }
    // A shortcut without a modifier would take over a plain key.
    (modifiers != 0).then_some(Hotkey {
        modifiers,
        vk: key?,
    })
}

/// A key's virtual-key code from its name: `A`-`Z`, `0`-`9`, `F1`-`F24`.
fn key_code(name: &str) -> Option<u32> {
    let upper = name.to_ascii_uppercase();
    let mut chars = upper.chars();
    match (chars.next()?, chars.next()) {
        (letter @ ('A'..='Z' | '0'..='9'), None) => Some(letter as u32),
        ('F', Some(_)) => match upper[1..].parse::<u32>() {
            Ok(number @ 1..=24) => Some(0x70 + number - 1),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn temp_file(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("lakta-settings-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        (dir.join("settings.json"), dir)
    }

    #[test]
    fn a_missing_file_gives_the_defaults() {
        let (path, dir) = temp_file("missing");

        let settings = Settings::load(&path);

        assert!(settings.keep_window_ready);
        assert_eq!(settings.hotkey(), hotkey::DEFAULT);
        assert!(settings.dismissed_notices.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_broken_file_gives_the_defaults_and_is_kept_aside() {
        let (path, dir) = temp_file("broken");
        std::fs::write(&path, "{ not json").unwrap();

        assert_eq!(Settings::load_reporting(&path), (Settings::default(), true));
        // Kept for the user to fix, never overwritten by the next change.
        let kept = dir.join("settings.json.bad");
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "{ not json");
        Settings::default().save(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "{ not json");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_missing_file_is_not_reported_as_broken() {
        let (path, dir) = temp_file("missing-report");

        assert_eq!(
            Settings::load_reporting(&path),
            (Settings::default(), false)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_with_some_fields_keeps_defaults_for_the_rest() {
        let (path, dir) = temp_file("partial");
        std::fs::write(&path, r#"{ "keepWindowReady": false }"#).unwrap();

        let settings = Settings::load(&path);

        assert!(!settings.keep_window_ready);
        assert_eq!(settings.hotkey(), hotkey::DEFAULT);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn saved_settings_load_back() {
        let (path, dir) = temp_file("roundtrip");
        let mut settings = Settings {
            keep_window_ready: false,
            hotkey: "Win+Shift+K".to_owned(),
            ..Settings::default()
        };
        settings.dismiss("win10");

        settings.save(&path).unwrap();

        assert_eq!(Settings::load(&path), settings);
        assert_eq!(Settings::load(&path).dismissed_notices, vec!["win10"]);
        // Only settings.json is left behind: no temp file.
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn game_overrides_load_from_the_file_and_default_to_none() {
        let (path, dir) = temp_file("overrides");
        assert!(Settings::load(&path).game_overrides.is_empty());
        std::fs::write(
            &path,
            r#"{ "gameOverrides": { "Arena.exe": true, "chrome.exe": false } }"#,
        )
        .unwrap();

        let overrides = Settings::load(&path).game_overrides;

        assert_eq!(overrides.get("Arena.exe"), Some(&true));
        assert_eq!(overrides.get("chrome.exe"), Some(&false));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_game_hint_is_on_unless_the_file_turns_it_off() {
        let (path, dir) = temp_file("hint");
        assert!(Settings::load(&path).game_hint);
        std::fs::write(&path, r#"{ "keepWindowReady": false }"#).unwrap();
        assert!(Settings::load(&path).game_hint);
        std::fs::write(&path, r#"{ "gameHint": false }"#).unwrap();
        assert!(!Settings::load(&path).game_hint);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_new_settings_default_to_the_defaults_and_load_from_the_file() {
        let (path, dir) = temp_file("ticket15");
        let settings = Settings::load(&path);
        assert_eq!(settings.folders, None);
        assert!(settings.skipped_folders.is_empty());
        assert_eq!(settings.ocr_languages, None);
        assert_eq!(settings.language, "auto");

        std::fs::write(
            &path,
            r#"{ "folders": ["D:\\A"], "skippedFolders": ["D:\\A\\B"],
                 "ocrLanguages": ["ar-SA"], "language": "ar" }"#,
        )
        .unwrap();
        let settings = Settings::load(&path);

        assert_eq!(settings.folders, Some(vec![r"D:\A".to_owned()]));
        assert_eq!(settings.skipped_folders, vec![r"D:\A\B"]);
        assert_eq!(settings.ocr_languages, Some(vec!["ar-SA".to_owned()]));
        assert_eq!(settings.language, "ar");
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn defaults() -> Vec<PathBuf> {
        vec![PathBuf::from(r"C:\Pictures\Screenshots")]
    }

    #[test]
    fn without_a_list_the_default_folders_are_read() {
        let settings = Settings::default();

        assert_eq!(settings.watched(&defaults()), defaults());
    }

    #[test]
    fn adding_a_folder_starts_from_the_defaults_and_ignores_another_spelling() {
        let mut settings = Settings::default();

        assert!(settings.add_watched(&defaults(), Path::new(r"D:\Games\Captures")));
        assert!(!settings.add_watched(&defaults(), Path::new(r"d:\GAMES\captures\")));

        assert_eq!(
            settings.watched(&[]),
            vec![
                PathBuf::from(r"C:\Pictures\Screenshots"),
                PathBuf::from(r"D:\Games\Captures")
            ]
        );
    }

    #[test]
    fn removing_a_folder_takes_it_from_the_defaults_too_and_may_leave_none() {
        let mut settings = Settings::default();

        assert!(!settings.remove_watched(&defaults(), Path::new(r"D:\Nowhere")));
        assert!(settings.remove_watched(&defaults(), Path::new(r"c:\pictures\screenshots")));

        assert_eq!(settings.folders, Some(Vec::new()));
        assert!(settings.watched(&defaults()).is_empty());
    }

    #[test]
    fn skipped_folders_are_added_and_removed_in_any_spelling() {
        let mut settings = Settings::default();

        assert!(settings.add_skipped(Path::new(r"C:\Shots\Work")));
        assert!(!settings.add_skipped(Path::new(r"c:/shots/WORK/")));
        assert_eq!(settings.skipped_folders, vec![r"C:\Shots\Work"]);
        assert!(!settings.remove_skipped(Path::new(r"C:\Shots\Play")));
        assert!(settings.remove_skipped(Path::new(r"C:\SHOTS\work")));

        assert!(settings.skipped_folders.is_empty());
    }

    #[test]
    fn a_game_choice_is_kept_per_app_whatever_the_letter_case() {
        let mut settings = Settings::default();
        assert_eq!(settings.game_choice("Arena.exe"), GameChoice::Auto);

        settings.set_game_choice("Arena.exe", GameChoice::Game);
        settings.set_game_choice("chrome.exe", GameChoice::NotGame);
        assert_eq!(settings.game_choice("arena.EXE"), GameChoice::Game);
        assert_eq!(settings.game_choice("Chrome.exe"), GameChoice::NotGame);

        // Changing it replaces it, and automatic forgets it.
        settings.set_game_choice("ARENA.exe", GameChoice::NotGame);
        assert_eq!(settings.game_overrides.len(), 2);
        assert_eq!(settings.game_choice("arena.exe"), GameChoice::NotGame);
        settings.set_game_choice("arena.exe", GameChoice::Auto);
        assert_eq!(settings.game_overrides.len(), 1);
        assert_eq!(settings.game_choice("arena.exe"), GameChoice::Auto);
    }

    #[test]
    fn game_choices_have_the_names_the_window_uses() {
        for name in ["auto", "game", "notGame"] {
            assert_eq!(GameChoice::parse(name).unwrap().name(), name);
        }
        assert_eq!(GameChoice::parse("maybe"), None);
    }

    #[test]
    fn the_language_setting_overrides_windows_unless_auto() {
        assert_eq!(effective_language("auto", "ar-EG"), "ar-EG");
        assert_eq!(effective_language("en", "ar-EG"), "en");
        assert_eq!(effective_language("ar", "en-US"), "ar");
        assert_eq!(effective_language("klingon", "en-US"), "en-US");
    }

    #[test]
    fn dismissing_twice_remembers_once() {
        let mut settings = Settings::default();

        settings.dismiss("win10");
        settings.dismiss("win10");

        assert_eq!(settings.dismissed_notices, vec!["win10"]);
    }

    #[test]
    fn a_shortcut_survives_being_written_as_text() {
        for text in ["Win+Shift+F", "Ctrl+Alt+7", "Win+Ctrl+Alt+Shift+F12"] {
            let parsed = parse_hotkey(text).unwrap();
            assert_eq!(parsed.label(), text);
        }
    }

    #[test]
    fn text_that_is_not_a_shortcut_falls_back_to_the_default() {
        for text in [
            "",
            "F",
            "Win+",
            "Win+Shift",
            "Win+AB",
            "Win+F25",
            "Win+F+G",
            "Hyper+F",
        ] {
            assert_eq!(parse_hotkey(text), None, "{text:?}");
        }
        let settings = Settings {
            hotkey: "Win+Nonsense".to_owned(),
            ..Settings::default()
        };
        assert_eq!(settings.hotkey(), hotkey::DEFAULT);
    }
}
