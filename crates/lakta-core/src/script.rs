//! Which writing system (script) characters, words and languages use.

/// A writing system, as far as Lakta needs to tell them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Script {
    Latin,
    Arabic,
    /// Any other script (Cyrillic, CJK, …), treated as one group for now.
    Other,
}

/// The script of a letter, or `None` for digits, punctuation and spaces.
pub fn char_script(c: char) -> Option<Script> {
    if !c.is_alphabetic() {
        return None;
    }
    Some(match u32::from(c) {
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => {
            Script::Arabic
        }
        _ if c.is_ascii_alphabetic() => Script::Latin,
        0x00C0..=0x024F | 0x1E00..=0x1EFF => Script::Latin,
        _ => Script::Other,
    })
}

/// What scripts a single word (no spaces) is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordScript {
    /// No letters at all: numbers, symbols.
    Neutral,
    /// All letters are in one script.
    Single(Script),
    /// Letters from two or more scripts, like `وe`: almost always OCR noise.
    Mixed,
}

pub fn word_script(word: &str) -> WordScript {
    let mut found: Option<Script> = None;
    for script in word.chars().filter_map(char_script) {
        match found {
            None => found = Some(script),
            Some(seen) if seen != script => return WordScript::Mixed,
            Some(_) => {}
        }
    }
    found.map_or(WordScript::Neutral, WordScript::Single)
}

/// The script an OCR language reads, from its BCP-47 tag.
///
/// Contributors: add languages here when adding OCR support for them.
pub fn language_script(tag: &str) -> Script {
    const ARABIC: &[&str] = &["ar", "fa", "ur", "ps", "ug", "sd", "ckb"];
    const LATIN: &[&str] = &[
        "af", "ca", "cs", "cy", "da", "de", "en", "es", "et", "eu", "fi", "fr", "ga", "gl", "hr",
        "hu", "id", "is", "it", "lt", "lv", "ms", "mt", "nb", "nl", "nn", "no", "pl", "pt", "ro",
        "sk", "sl", "sq", "sv", "sw", "tl", "tr", "vi",
    ];
    let language = tag
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if ARABIC.contains(&language.as_str()) {
        Script::Arabic
    } else if LATIN.contains(&language.as_str()) {
        Script::Latin
    } else {
        Script::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_letters() {
        assert_eq!(char_script('a'), Some(Script::Latin));
        assert_eq!(char_script('É'), Some(Script::Latin));
        assert_eq!(char_script('ف'), Some(Script::Arabic));
        assert_eq!(char_script('ی'), Some(Script::Arabic)); // Persian yeh
        assert_eq!(char_script('я'), Some(Script::Other));
        assert_eq!(char_script('日'), Some(Script::Other));
    }

    #[test]
    fn digits_punctuation_and_spaces_have_no_script() {
        for c in ['4', '٣', '۵', '.', '؟', '،', ' ', '•', '-'] {
            assert_eq!(char_script(c), None, "{c:?}");
        }
    }

    #[test]
    fn classifies_words() {
        assert_eq!(word_script("Invoice"), WordScript::Single(Script::Latin));
        assert_eq!(word_script("الفاتورة"), WordScript::Single(Script::Arabic));
        assert_eq!(word_script("4512"), WordScript::Neutral);
        assert_eq!(word_script("0x80070005"), WordScript::Single(Script::Latin));
        assert_eq!(word_script("(4512)"), WordScript::Neutral);
    }

    #[test]
    fn letters_from_two_scripts_in_one_word_are_mixed() {
        assert_eq!(word_script("وe"), WordScript::Mixed);
        assert_eq!(word_script("uyBإج؟"), WordScript::Mixed);
    }

    #[test]
    fn maps_languages_to_scripts() {
        assert_eq!(language_script("ar-SA"), Script::Arabic);
        assert_eq!(language_script("fa-IR"), Script::Arabic);
        assert_eq!(language_script("en-US"), Script::Latin);
        assert_eq!(language_script("fr-FR"), Script::Latin);
        assert_eq!(language_script("ru-RU"), Script::Other);
        assert_eq!(language_script("ja"), Script::Other);
    }
}
