//! Turning raw OCR benchmark measurements into aggregate numbers.
//!
//! Reports carry counts and timings only, never recognized text, so they're
//! safe to share or commit.

use std::time::Duration;

use crate::stats::{TimingSummary, summarize};

/// One OCR pass over one image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageResult {
    pub language: String,
    pub duration: Duration,
    /// Characters recognized; 0 means no text was found.
    pub text_chars: usize,
    pub failed: bool,
}

/// Aggregate numbers for one OCR language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageReport {
    pub language: String,
    pub total: usize,
    pub failed: usize,
    pub with_text: usize,
    /// Timings of successful passes only.
    pub timings: Option<TimingSummary>,
}

/// How many images have different merged text in two runs (`None` is an
/// image that couldn't be read). Aggregate only: never returns the text.
pub fn count_different(a: &[Option<String>], b: &[Option<String>]) -> usize {
    a.iter().zip(b).filter(|(a, b)| a != b).count()
}

/// Groups results by language, in the order languages first appear.
pub fn per_language(results: &[ImageResult]) -> Vec<LanguageReport> {
    let mut languages: Vec<&str> = Vec::new();
    for result in results {
        if !languages.contains(&result.language.as_str()) {
            languages.push(&result.language);
        }
    }

    languages
        .into_iter()
        .map(|language| {
            let passes: Vec<&ImageResult> = results
                .iter()
                .filter(|result| result.language == language)
                .collect();
            let successful: Vec<Duration> = passes
                .iter()
                .filter(|pass| !pass.failed)
                .map(|pass| pass.duration)
                .collect();
            LanguageReport {
                language: language.to_owned(),
                total: passes.len(),
                failed: passes.iter().filter(|pass| pass.failed).count(),
                with_text: passes.iter().filter(|pass| pass.text_chars > 0).count(),
                timings: summarize(&successful),
            }
        })
        .collect()
}

/// How an image's shape affects OCR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// Typical screen proportions.
    Normal,
    /// At least 4 times longer than wide (or the reverse), like scrolling
    /// screenshots; Windows OCR gets unreliable on these.
    Long,
    /// A side exceeds the OCR engine's maximum, so it must be scaled down.
    OverMax,
}

/// Classifies an image of `width` x `height` against the engine maximum.
pub fn classify_shape(width: u32, height: u32, max_dimension: u32) -> Shape {
    let (long_side, short_side) = (width.max(height), width.min(height).max(1));
    if long_side > max_dimension {
        Shape::OverMax
    } else if long_side >= short_side * 4 {
        Shape::Long
    } else {
        Shape::Normal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_images_whose_text_differs_between_two_runs() {
        let one = [Some("Invoice 12".to_owned()), None, Some("a".to_owned())];
        let four = [Some("Invoic 12".to_owned()), None, Some("a".to_owned())];

        assert_eq!(count_different(&one, &four), 1);
        assert_eq!(count_different(&one, &one), 0);
    }

    #[test]
    fn an_image_read_in_one_run_only_counts_as_different() {
        let one = [Some("a".to_owned())];
        let other = [None];

        assert_eq!(count_different(&one, &other), 1);
    }

    fn result(language: &str, ms: u64, text_chars: usize, failed: bool) -> ImageResult {
        ImageResult {
            language: language.to_owned(),
            duration: Duration::from_millis(ms),
            text_chars,
            failed,
        }
    }

    #[test]
    fn groups_by_language_in_first_seen_order() {
        let results = [
            result("ar-SA", 10, 5, false),
            result("en-US", 20, 5, false),
            result("ar-SA", 30, 5, false),
        ];

        let languages: Vec<_> = per_language(&results)
            .into_iter()
            .map(|report| (report.language, report.total))
            .collect();

        assert_eq!(
            languages,
            vec![("ar-SA".to_owned(), 2), ("en-US".to_owned(), 1)]
        );
    }

    #[test]
    fn counts_images_with_text_and_failures() {
        let results = [
            result("en-US", 10, 12, false),
            result("en-US", 10, 0, false),
            result("en-US", 10, 0, true),
        ];

        let report = &per_language(&results)[0];

        assert_eq!(report.with_text, 1);
        assert_eq!(report.failed, 1);
    }

    #[test]
    fn failed_passes_are_left_out_of_timings() {
        let results = [result("en-US", 10, 1, false), result("en-US", 999, 0, true)];

        let timings = per_language(&results)[0].timings.unwrap();

        assert_eq!(timings.count, 1);
        assert_eq!(timings.mean, Duration::from_millis(10));
    }

    #[test]
    fn a_language_where_every_pass_failed_has_no_timings() {
        let results = [result("en-US", 10, 0, true)];

        assert_eq!(per_language(&results)[0].timings, None);
    }

    #[test]
    fn screen_shaped_images_are_normal() {
        assert_eq!(classify_shape(1920, 1080, 10_000), Shape::Normal);
        assert_eq!(classify_shape(5120, 1440, 10_000), Shape::Normal);
        assert_eq!(classify_shape(1080, 2400, 10_000), Shape::Normal);
    }

    #[test]
    fn thin_images_are_long() {
        assert_eq!(classify_shape(1080, 4400, 10_000), Shape::Long);
        assert_eq!(classify_shape(4000, 900, 10_000), Shape::Long);
    }

    #[test]
    fn images_over_the_engine_maximum_are_over_max() {
        assert_eq!(classify_shape(1080, 12_000, 10_000), Shape::OverMax);
        assert_eq!(classify_shape(12_000, 4000, 10_000), Shape::OverMax);
    }
}
