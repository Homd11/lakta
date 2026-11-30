//! UI strings for the tray menu, from the same `ui/i18n/*.json` files the
//! window uses, so both speak with one voice.

use std::collections::HashMap;

const EN: &str = include_str!("../ui/i18n/en.json");
const AR: &str = include_str!("../ui/i18n/ar.json");

/// The strings of one language, with English behind them.
pub struct Strings {
    chosen: HashMap<String, String>,
    english: HashMap<String, String>,
}

impl Strings {
    /// The strings for a BCP-47 tag such as `ar-EG`. Languages without a
    /// translation get English, like the window.
    pub fn for_language(tag: &str) -> Self {
        let base = tag
            .split('-')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let english = parse(EN);
        let chosen = if base == "ar" {
            parse(AR)
        } else {
            HashMap::new()
        };
        Self { chosen, english }
    }

    /// The string for `key`; the key itself if nobody has it.
    pub fn get<'a>(&'a self, key: &'a str) -> &'a str {
        self.chosen
            .get(key)
            .or_else(|| self.english.get(key))
            .map_or(key, String::as_str)
    }

    /// `get`, with `{name}` placeholders filled in.
    pub fn format(&self, key: &str, values: &[(&str, &str)]) -> String {
        values
            .iter()
            .fold(self.get(key).to_owned(), |text, (name, value)| {
                text.replace(&format!("{{{name}}}"), value)
            })
    }
}

/// Only plain strings: the window's plural tables aren't used by the tray.
fn parse(json: &str) -> HashMap<String, String> {
    serde_json::from_str::<HashMap<String, serde_json::Value>>(json)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(key, value)| Some((key, value.as_str()?.to_owned())))
        .collect()
}

/// The tray menu's text, chosen from the indexing state.
#[derive(Debug, PartialEq, Eq)]
pub struct TrayLabels {
    /// "Search", then a tab and the shortcut, which Windows draws as the
    /// menu's right-hand shortcut text.
    pub search: String,
    /// "Pause indexing" while indexing runs, "Resume indexing" while paused.
    pub pause_or_resume: String,
    /// Opens the tag review for the latest game session.
    pub review: String,
    pub shortcut: String,
    pub settings: String,
    pub quit: String,
}

impl TrayLabels {
    /// The labels for `strings`; `hotkey` is the registered shortcut's name,
    /// if there is one.
    pub fn choose(strings: &Strings, paused: bool, hotkey: Option<&str>) -> Self {
        let search = match hotkey {
            Some(hotkey) => format!("{}\t{hotkey}", strings.get("tray.search")),
            None => strings.get("tray.search").to_owned(),
        };
        let pause = if paused { "tray.resume" } else { "tray.pause" };
        Self {
            search,
            pause_or_resume: strings.get(pause).to_owned(),
            review: strings.get("tray.review").to_owned(),
            shortcut: strings.get("tray.shortcut").to_owned(),
            settings: strings.get("tray.settings").to_owned(),
            quit: strings.get("tray.quit").to_owned(),
        }
    }
}

/// The tray tooltip: the app's name, plus progress while reading.
pub fn tooltip(strings: &Strings, progress: Option<(usize, usize)>) -> String {
    let name = strings.get("tray.name");
    match progress {
        Some((done, total)) => {
            let (done, total) = (
                lakta_core::engine::thousands(done),
                lakta_core::engine::thousands(total),
            );
            let reading = strings.format("status.reading", &[("done", &done), ("total", &total)]);
            format!("{name}\n{reading}")
        }
        None => name.to_owned(),
    }
}

/// The tray tooltip while a game is in front: the app's name, and that
/// reading waits.
pub fn game_tooltip(strings: &Strings) -> String {
    format!(
        "{}\n{}",
        strings.get("tray.name"),
        strings.get("status.game")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tooltip_says_reading_waits_while_a_game_is_in_front() {
        assert_eq!(
            game_tooltip(&Strings::for_language("en")),
            "Lakta\nPaused while you play"
        );
        assert_eq!(
            game_tooltip(&Strings::for_language("ar")),
            "لقطة\nمتوقف أثناء اللعب"
        );
    }

    #[test]
    fn english_is_used_for_english_and_for_languages_we_lack() {
        for tag in ["en-US", "en", "fr-FR", ""] {
            assert_eq!(
                Strings::for_language(tag).get("tray.quit"),
                "Quit",
                "{tag:?}"
            );
        }
    }

    #[test]
    fn arabic_follows_the_windows_language() {
        for tag in ["ar-EG", "ar", "AR-sa"] {
            assert_eq!(
                Strings::for_language(tag).get("tray.quit"),
                "إنهاء",
                "{tag:?}"
            );
        }
    }

    #[test]
    fn a_string_nobody_has_shows_its_key() {
        assert_eq!(
            Strings::for_language("en").get("no.such.key"),
            "no.such.key"
        );
    }

    #[test]
    fn every_tray_string_exists_in_both_languages() {
        let (english, arabic) = (parse(EN), parse(AR));
        for key in [
            "tray.name",
            "tray.search",
            "tray.pause",
            "tray.resume",
            "tray.shortcut",
            "tray.settings",
            "tray.review",
            "tray.quit",
        ] {
            assert!(english.contains_key(key), "en: {key}");
            assert!(arabic.contains_key(key), "ar: {key}");
        }
    }

    #[test]
    fn the_search_item_shows_its_shortcut() {
        let strings = Strings::for_language("en");

        let labels = TrayLabels::choose(&strings, false, Some("Win+Shift+F"));
        assert_eq!(labels.search, "Search\tWin+Shift+F");

        let labels = TrayLabels::choose(&strings, false, None);
        assert_eq!(labels.search, "Search");
    }

    #[test]
    fn the_review_item_offers_the_game_screenshots() {
        let strings = Strings::for_language("en");

        assert_eq!(
            TrayLabels::choose(&strings, false, None).review,
            "Tag recent game screenshots"
        );
    }

    #[test]
    fn the_pause_item_turns_into_resume_while_paused() {
        let strings = Strings::for_language("en");

        assert_eq!(
            TrayLabels::choose(&strings, false, None).pause_or_resume,
            "Pause indexing"
        );
        assert_eq!(
            TrayLabels::choose(&strings, true, None).pause_or_resume,
            "Resume indexing"
        );
    }

    #[test]
    fn the_tooltip_names_the_app_and_shows_progress_while_reading() {
        let strings = Strings::for_language("en");

        assert_eq!(tooltip(&strings, None), "Lakta");
        assert_eq!(
            tooltip(&strings, Some((412, 5885))),
            "Lakta\nReading 412 of 5,885"
        );
    }

    #[test]
    fn the_arabic_tooltip_is_in_arabic() {
        let strings = Strings::for_language("ar-EG");

        assert_eq!(tooltip(&strings, None), "لقطة");
    }
}
