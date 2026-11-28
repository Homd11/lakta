//! Text normalization, applied identically when indexing and searching, so
//! spelling variants match.
//!
//! Contributors: language-specific rules live here, in one place.

use unicode_normalization::char::{decompose_canonical, is_combining_mark};

use crate::script::{Script, char_script};

/// Normalizes text and maps each normalized character to the index of the
/// original character it came from, so matches can be highlighted in the
/// original text.
pub fn normalize_with_map(text: &str) -> (String, Vec<usize>) {
    let mut normalized = String::with_capacity(text.len());
    let mut map = Vec::with_capacity(text.len());
    // The script of the last base letter, to know whether a following
    // combining mark is an accent to drop.
    let mut base_script: Option<Script> = None;

    for (index, c) in text.chars().enumerate() {
        let mut push = |s: &str| {
            for out in s.chars() {
                normalized.push(out);
                map.push(index);
            }
        };

        if let Some(replacement) = arabic_rule(c) {
            push(replacement);
            base_script = Some(Script::Arabic);
            continue;
        }
        if let Some(digit) = eastern_digit(c) {
            push(digit);
            base_script = None;
            continue;
        }
        if let Some(folded) = latin_fold(c) {
            push(folded);
            base_script = Some(Script::Latin);
            continue;
        }
        if is_combining_mark(c) {
            // Accents on Latin letters and marks on Arabic letters go;
            // other scripts (Devanagari, Thai, …) need their marks.
            if !matches!(base_script, Some(Script::Latin | Script::Arabic)) {
                push(&c.to_string());
            }
            continue;
        }

        // Split precomposed letters (é → e + ´) and drop Latin accents.
        let mut decomposed = String::new();
        decompose_canonical(c, |part| decomposed.push(part));
        let base = decomposed.chars().next().unwrap_or(c);
        base_script = char_script(base);
        if base_script == Some(Script::Latin) {
            let letters: String = decomposed
                .chars()
                .filter(|part| !is_combining_mark(*part))
                .flat_map(char::to_lowercase)
                .collect();
            push(&letters);
        } else {
            push(&c.to_lowercase().collect::<String>());
        }
    }
    (normalized, map)
}

/// Normalizes text for matching.
pub fn normalize(text: &str) -> String {
    normalize_with_map(text).0
}

/// Arabic (and Persian/Urdu letter form) rules: `Some("")` removes `c`.
fn arabic_rule(c: char) -> Option<&'static str> {
    Some(match c {
        // Diacritics (harakat), maddah and hamza marks, superscript alef,
        // and tatweel.
        '\u{064B}'..='\u{0655}' | '\u{0670}' | '\u{0640}' => "",
        'أ' | 'إ' | 'آ' | 'ٱ' => "ا",
        'ة' => "ه",
        'ى' | 'ئ' | 'ی' => "ي",
        'ؤ' => "و",
        'ک' => "ك",
        'ھ' => "ه",
        _ => return None,
    })
}

/// Arabic-Indic and Persian digits as ASCII digits.
fn eastern_digit(c: char) -> Option<&'static str> {
    const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    match c {
        '\u{0660}'..='\u{0669}' => Some(DIGITS[c as usize - 0x0660]),
        '\u{06F0}'..='\u{06F9}' => Some(DIGITS[c as usize - 0x06F0]),
        _ => None,
    }
}

/// Latin letters with no plain-letter decomposition.
fn latin_fold(c: char) -> Option<&'static str> {
    Some(match c {
        'ß' | 'ẞ' => "ss",
        'Ł' | 'ł' => "l",
        'Ø' | 'ø' => "o",
        'Đ' | 'đ' => "d",
        'Æ' | 'æ' => "ae",
        'Œ' | 'œ' => "oe",
        'Þ' | 'þ' => "th",
        'ı' => "i",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowercases_latin_text() {
        assert_eq!(normalize("Invoice ERROR"), "invoice error");
    }

    #[test]
    fn unifies_alef_forms() {
        assert_eq!(normalize("أإآٱا"), "ااااا");
    }

    #[test]
    fn unifies_ta_marbuta_alef_maqsura_and_hamza_seats() {
        assert_eq!(normalize("شاشة"), "شاشه");
        assert_eq!(normalize("مستشفى"), "مستشفي");
        assert_eq!(normalize("مؤتمر"), "موتمر");
        assert_eq!(normalize("رئيس"), "رييس");
    }

    #[test]
    fn removes_diacritics_and_tatweel() {
        assert_eq!(normalize("مُحَمَّد"), "محمد");
        assert_eq!(normalize("كـــتاب"), "كتاب");
    }

    #[test]
    fn spelling_variants_normalize_the_same() {
        assert_eq!(normalize("إيصال"), normalize("ايصال"));
        assert_eq!(normalize("الفاتورة"), normalize("الفاتوره"));
    }

    #[test]
    fn removes_latin_accents() {
        assert_eq!(
            normalize("Café Résumé naïve Ångström"),
            "cafe resume naive angstrom"
        );
    }

    #[test]
    fn removes_accents_typed_as_separate_marks() {
        // "e" followed by a combining acute accent.
        assert_eq!(normalize("Cafe\u{0301}"), "cafe");
    }

    #[test]
    fn folds_letters_without_a_plain_form() {
        assert_eq!(normalize("Straße STRAßE"), "strasse strasse");
        assert_eq!(normalize("Łódź Øre"), "lodz ore");
    }

    #[test]
    fn converts_arabic_indic_and_persian_digits() {
        assert_eq!(normalize("٣٤٥ ۱۲"), "345 12");
    }

    #[test]
    fn unifies_persian_letter_forms() {
        assert_eq!(normalize("کی"), "كي");
    }

    #[test]
    fn a_hamza_typed_as_a_separate_mark_matches_the_precomposed_letter() {
        assert_eq!(normalize("ا\u{0654}"), normalize("أ"));
    }

    #[test]
    fn keeps_marks_that_other_scripts_need() {
        assert_eq!(normalize("हिंदी"), "हिंदी");
    }

    #[test]
    fn maps_normalized_characters_back_to_the_original() {
        assert_eq!(
            normalize_with_map("Café"),
            ("cafe".to_owned(), vec![0, 1, 2, 3])
        );
        assert_eq!(
            normalize_with_map("مُحَمَّد"),
            ("محمد".to_owned(), vec![0, 2, 4, 7])
        );
        assert_eq!(
            normalize_with_map("Straße"),
            ("strasse".to_owned(), vec![0, 1, 2, 3, 4, 4, 5])
        );
    }
}
