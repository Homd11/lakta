//! Choosing which OCR languages to run by default.

/// Picks the OCR languages Lakta enables by default.
///
/// `installed` are the OCR languages Windows reports (BCP-47 tags such as
/// `ar-SA`), `preferred` are the user's Windows languages in priority order.
pub fn default_ocr_languages(installed: &[String], preferred: &[String]) -> Vec<String> {
    let mut chosen: Vec<String> = Vec::new();
    let mut add_matching = |language: &str| {
        let wanted = primary_subtag(language);
        if let Some(tag) = installed.iter().find(|tag| primary_subtag(tag) == wanted)
            && !chosen.contains(tag)
        {
            chosen.push(tag.clone());
        }
    };

    for language in preferred {
        add_matching(language);
    }
    add_matching("en");

    if chosen.is_empty()
        && let Some(first) = installed.first()
    {
        chosen.push(first.clone());
    }
    chosen
}

/// The languages to read with: the user's `stored` choice (in its own order,
/// only languages that are still installed, spelled as Windows reports them),
/// or the default when there is no choice or none of it is installed.
pub fn chosen_ocr_languages(
    stored: Option<&[String]>,
    installed: &[String],
    preferred: &[String],
) -> Vec<String> {
    let mut chosen: Vec<String> = Vec::new();
    for wanted in stored.unwrap_or_default() {
        if let Some(tag) = installed
            .iter()
            .find(|tag| tag.eq_ignore_ascii_case(wanted))
            && !chosen.contains(tag)
        {
            chosen.push(tag.clone());
        }
    }
    if chosen.is_empty() {
        default_ocr_languages(installed, preferred)
    } else {
        chosen
    }
}

/// The language part of a BCP-47 tag, lowercased: `ar-SA` → `ar`.
fn primary_subtag(tag: &str) -> String {
    tag.split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn picks_installed_languages_matching_preferred_ones_then_english() {
        let installed = tags(&["en-US", "ar-SA"]);
        let preferred = tags(&["ar-EG", "en-GB"]);

        assert_eq!(
            default_ocr_languages(&installed, &preferred),
            tags(&["ar-SA", "en-US"])
        );
    }

    #[test]
    fn adds_english_even_when_not_preferred() {
        let installed = tags(&["fr-FR", "en-US", "de-DE"]);
        let preferred = tags(&["fr-CA"]);

        assert_eq!(
            default_ocr_languages(&installed, &preferred),
            tags(&["fr-FR", "en-US"])
        );
    }

    #[test]
    fn skips_installed_languages_the_user_does_not_use() {
        let installed = tags(&["en-US", "ja-JP", "ru-RU"]);
        let preferred = tags(&["en-US"]);

        assert_eq!(
            default_ocr_languages(&installed, &preferred),
            tags(&["en-US"])
        );
    }

    #[test]
    fn matches_language_tags_case_insensitively() {
        let installed = tags(&["AR-sa"]);
        let preferred = tags(&["ar-eg"]);

        assert_eq!(
            default_ocr_languages(&installed, &preferred),
            tags(&["AR-sa"])
        );
    }

    #[test]
    fn falls_back_to_first_installed_language_when_nothing_matches() {
        let installed = tags(&["ja-JP", "ko-KR"]);
        let preferred = tags(&["sw-KE"]);

        assert_eq!(
            default_ocr_languages(&installed, &preferred),
            tags(&["ja-JP"])
        );
    }

    #[test]
    fn a_stored_choice_is_kept_in_its_order_and_only_installed_languages_count() {
        let installed = tags(&["en-US", "ar-SA", "fr-FR"]);
        let stored = tags(&["fr-fr", "xx-XX", "ar-SA"]);

        assert_eq!(
            chosen_ocr_languages(Some(&stored), &installed, &tags(&["en-US"])),
            tags(&["fr-FR", "ar-SA"])
        );
    }

    #[test]
    fn no_stored_choice_or_none_of_it_installed_gives_the_default() {
        let installed = tags(&["en-US", "ar-SA"]);
        let preferred = tags(&["ar-EG"]);
        let default = tags(&["ar-SA", "en-US"]);

        assert_eq!(chosen_ocr_languages(None, &installed, &preferred), default);
        let gone = tags(&["fr-FR"]);
        assert_eq!(
            chosen_ocr_languages(Some(&gone), &installed, &preferred),
            default
        );
        assert_eq!(
            chosen_ocr_languages(Some(&[]), &installed, &preferred),
            default
        );
    }

    #[test]
    fn returns_nothing_when_no_ocr_language_is_installed() {
        let preferred = tags(&["ar-EG"]);

        assert!(default_ocr_languages(&[], &preferred).is_empty());
    }
}
