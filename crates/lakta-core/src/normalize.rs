//! Text normalization, applied identically when indexing and searching, so
//! spelling variants match.
//!
//! Contributors: language-specific rules live here, in one place.

/// Normalizes text for matching.
pub fn normalize(text: &str) -> String {
    let mut normalized = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            // Arabic diacritics (harakat, superscript alef) and tatweel.
            '\u{064B}'..='\u{0652}' | '\u{0670}' | '\u{0640}' => {}
            'أ' | 'إ' | 'آ' | 'ٱ' => normalized.push('ا'),
            'ة' => normalized.push('ه'),
            'ى' | 'ئ' => normalized.push('ي'),
            'ؤ' => normalized.push('و'),
            _ => normalized.extend(c.to_lowercase()),
        }
    }
    normalized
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
}
