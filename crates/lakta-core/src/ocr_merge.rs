//! Merging the output of several OCR languages (and tiles) into one lean
//! text.
//!
//! Each Windows OCR engine also "reads" scripts it doesn't know and produces
//! garbage: the Arabic engine turns `Invoice` into `lnvoice`, the English
//! engine turns `فاتورة` into `öJ9j•lJ`. Words are therefore kept or dropped
//! by their script and position, then rebuilt into lines.

use serde::{Deserialize, Serialize};

use crate::script::{Script, WordScript, char_script, language_script, word_script};

/// A rectangle in original image coordinates, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// One recognized word and where it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub text: String,
    pub rect: Rect,
}

/// Everything one OCR language recognized in an image.
#[derive(Debug, Clone, PartialEq)]
pub struct EngineOutput {
    pub language: String,
    pub words: Vec<Word>,
}

/// One rebuilt line of text, words in reading order.
#[derive(Debug, Clone, PartialEq)]
pub struct MergedLine {
    pub words: Vec<Word>,
}

impl MergedLine {
    pub fn text(&self) -> String {
        self.words
            .iter()
            .map(|word| word.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// The merged result: lines top to bottom.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Merged {
    pub lines: Vec<MergedLine>,
}

impl Merged {
    /// All lines joined with newlines: what gets indexed and copied.
    pub fn text(&self) -> String {
        self.lines
            .iter()
            .map(MergedLine::text)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Every kept word, line by line.
    pub fn words(&self) -> impl Iterator<Item = &Word> {
        self.lines.iter().flat_map(|line| line.words.iter())
    }
}

/// Merges engine outputs, earlier languages taking priority on ties.
pub fn merge(outputs: &[EngineOutput]) -> Merged {
    let engine_scripts: Vec<Script> = outputs
        .iter()
        .map(|output| language_script(&output.language))
        .collect();

    let mut kept: Vec<Candidate<'_>> = Vec::new();
    for (engine, output) in outputs.iter().enumerate() {
        for word in &output.words {
            if word.text.trim().is_empty() {
                continue;
            }
            let script = word_script(&word.text);
            // Foreign: in a script another enabled engine reads natively.
            // Kept only where that engine produced nothing in the same spot,
            // because a rough reading beats a missing one (an error code
            // the English engine skipped but the Arabic engine read).
            let foreign = match script {
                WordScript::Mixed => continue,
                WordScript::Single(found) => {
                    found != engine_scripts[engine] && engine_scripts.contains(&found)
                }
                WordScript::Neutral => false,
            };
            // Foreign readings full of symbols are hallucinations, like the
            // Arabic engine's reversed copy `]oblectO*:t[`.
            if foreign && is_symbol_heavy(&word.text) {
                continue;
            }

            let candidate = Candidate {
                word,
                script,
                foreign,
                engine,
                latin_engine: engine_scripts[engine] == Script::Latin,
            };
            let overlapping: Vec<usize> = kept
                .iter()
                .enumerate()
                .filter(|(_, other)| overlaps(&other.word.rect, &word.rect))
                .map(|(index, _)| index)
                .collect();
            if overlapping
                .iter()
                .all(|&index| candidate.beats(&kept[index]))
            {
                for index in overlapping.into_iter().rev() {
                    kept.remove(index);
                }
                kept.push(candidate);
            }
        }
    }

    build_lines(kept.into_iter().map(|candidate| candidate.word))
}

/// A word that survived filtering, competing for its spot.
struct Candidate<'a> {
    word: &'a Word,
    script: WordScript,
    /// Read by an engine for another script than this word's.
    foreign: bool,
    /// Which engine (output index) read it.
    engine: usize,
    /// Whether that engine reads Latin script.
    latin_engine: bool,
}

impl Candidate<'_> {
    /// Whether this word should replace `older`, which occupies the same spot.
    ///
    /// 1. A native reading beats a foreign one.
    /// 2. A word with letters beats a neutral one (numbers, punctuation).
    /// 3. Between scripts, non-Latin beats Latin (Arabic over Latin junk).
    /// 4. Within one engine, the bigger box wins: a word cut off at a tile
    ///    edge is smaller than the whole word from the next tile.
    /// 5. Across engines, for numbers and punctuation a Latin-script engine
    ///    wins (the Arabic engine reverses them: `45l2`, `}2,31`); otherwise
    ///    the earlier engine keeps its word. Engines split words
    ///    differently, so box size means nothing across engines.
    fn beats(&self, older: &Candidate<'_>) -> bool {
        if self.foreign != older.foreign {
            return older.foreign;
        }
        match (self.script, older.script) {
            (WordScript::Single(_), WordScript::Neutral) => true,
            (WordScript::Neutral, WordScript::Single(_)) => false,
            (WordScript::Single(new), WordScript::Single(old)) if new != old => {
                new != Script::Latin && old == Script::Latin
            }
            _ if self.engine == older.engine => {
                area(&self.word.rect) > area(&older.word.rect) * 1.1
            }
            (WordScript::Neutral, WordScript::Neutral) => self.latin_engine && !older.latin_engine,
            _ => false,
        }
    }
}

/// Whether under 75% of a word's characters are letters or digits.
fn is_symbol_heavy(text: &str) -> bool {
    let total = text.chars().count();
    let alphanumeric = text.chars().filter(|c| c.is_alphanumeric()).count();
    alphanumeric * 4 < total * 3
}

fn area(rect: &Rect) -> f32 {
    rect.width * rect.height
}

/// Whether two boxes overlap by at least half of the smaller one.
fn overlaps(a: &Rect, b: &Rect) -> bool {
    let width = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let height = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    if width <= 0.0 || height <= 0.0 {
        return false;
    }
    let smaller = (a.width * a.height).min(b.width * b.height);
    width * height >= smaller * 0.5
}

/// A horizontal gap wider than this many times the row's typical word
/// height separates columns (side-by-side panels), not words.
const COLUMN_GAP: f32 = 2.5;

/// A row of words at the same height, matched against its first word.
struct Row {
    /// The first (topmost) word's vertical span. It never grows, so a tall
    /// word can't stretch the row over the next line's words.
    top: f32,
    bottom: f32,
    words: Vec<Word>,
}

/// Groups words into lines: rows top to bottom, each row split into columns
/// at wide gaps, each line in reading order.
fn build_lines<'a>(words: impl Iterator<Item = &'a Word>) -> Merged {
    let mut words: Vec<&Word> = words.collect();
    words.sort_by(|a, b| center_y(a).total_cmp(&center_y(b)));

    let mut rows: Vec<Row> = Vec::new();
    for word in words {
        let (top, bottom) = (word.rect.y, word.rect.y + word.rect.height);
        let row = rows.iter_mut().find(|row| {
            let shared = bottom.min(row.bottom) - top.max(row.top);
            shared >= word.rect.height.min(row.bottom - row.top) * 0.5
        });
        match row {
            Some(row) => row.words.push(word.clone()),
            None => rows.push(Row {
                top,
                bottom,
                words: vec![word.clone()],
            }),
        }
    }
    rows.sort_by(|a, b| a.top.total_cmp(&b.top));

    // A row of punctuation alone (a period sitting below its line's boxes)
    // joins the row above instead of becoming a line of its own.
    let mut joined: Vec<Row> = Vec::new();
    for mut row in rows {
        let only_punctuation = row
            .words
            .iter()
            .all(|word| !word.text.chars().any(char::is_alphanumeric));
        match joined.last_mut() {
            Some(previous) if only_punctuation => previous.words.append(&mut row.words),
            _ => joined.push(row),
        }
    }
    let rows = joined;

    let mut lines = Vec::new();
    for row in rows {
        let right_to_left = reads_right_to_left(&row.words);
        let mut columns = split_columns(row.words);
        if right_to_left {
            columns.reverse();
        }
        lines.extend(columns.into_iter().map(|column| MergedLine {
            words: reading_order(column),
        }));
    }
    Merged { lines }
}

/// Splits a row into columns at gaps much wider than a word space.
/// Each column's words are sorted left to right.
fn split_columns(mut words: Vec<Word>) -> Vec<Vec<Word>> {
    words.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
    let mut heights: Vec<f32> = words.iter().map(|word| word.rect.height).collect();
    heights.sort_by(f32::total_cmp);
    let typical_height = heights.get(heights.len() / 2).copied().unwrap_or(0.0);

    let mut columns: Vec<Vec<Word>> = Vec::new();
    for word in words {
        let starts_column =
            columns
                .last()
                .and_then(|column| column.last())
                .is_none_or(|previous| {
                    word.rect.x - (previous.rect.x + previous.rect.width)
                        > typical_height * COLUMN_GAP
                });
        if starts_column {
            columns.push(vec![word]);
        } else if let Some(column) = columns.last_mut() {
            column.push(word);
        }
    }

    // A column of punctuation alone (an Arabic sentence's final period,
    // drawn far to the left) belongs to its neighbour, not a line of its own.
    let mut merged: Vec<Vec<Word>> = Vec::new();
    let mut stray: Vec<Word> = Vec::new();
    for mut column in columns {
        if column
            .iter()
            .all(|word| !word.text.chars().any(char::is_alphanumeric))
        {
            match merged.last_mut() {
                Some(previous) => previous.append(&mut column),
                None => stray.append(&mut column),
            }
        } else {
            column.splice(0..0, stray.drain(..));
            merged.push(column);
        }
    }
    if !stray.is_empty() {
        merged.push(stray);
    }
    merged
}

/// Puts a line's words (sorted left to right) in reading order.
///
/// Right-to-left lines (see `reads_right_to_left`) are reversed, but runs of words without Arabic
/// letters inside them (English, code, numbers) keep their left-to-right
/// order, like Unicode's bidirectional text rules.
fn reading_order(words: Vec<Word>) -> Vec<Word> {
    if !reads_right_to_left(&words) {
        return words;
    }
    let mut ordered = Vec::with_capacity(words.len());
    let mut left_to_right_run: Vec<Word> = Vec::new();
    for word in words.into_iter().rev() {
        if has_arabic(&word) {
            ordered.extend(left_to_right_run.drain(..).rev());
            ordered.push(word);
        } else {
            left_to_right_run.push(word);
        }
    }
    ordered.extend(left_to_right_run.into_iter().rev());
    ordered
}

fn has_arabic(word: &Word) -> bool {
    word.text
        .chars()
        .any(|c| char_script(c) == Some(Script::Arabic))
}

fn center_y(word: &Word) -> f32 {
    word.rect.y + word.rect.height / 2.0
}

/// Whether words read right to left: their rightmost word with letters is
/// Arabic. Right-to-left text starts at the right edge, even when most of
/// its letters are Latin, as in technical Arabic full of English terms.
fn reads_right_to_left(words: &[Word]) -> bool {
    words
        .iter()
        .filter(|word| word.text.chars().any(|c| char_script(c).is_some()))
        .max_by(|a, b| a.rect.x.total_cmp(&b.rect.x))
        .is_some_and(has_arabic)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A word at column `x` of row `row`, each word 100 px wide, rows 40 px apart.
    fn word(text: &str, x: f32, row: f32) -> Word {
        Word {
            text: text.to_owned(),
            rect: Rect {
                x,
                y: row * 40.0,
                width: 100.0,
                height: 30.0,
            },
        }
    }

    fn engine(language: &str, words: Vec<Word>) -> EngineOutput {
        EngineOutput {
            language: language.to_owned(),
            words,
        }
    }

    #[test]
    fn a_single_engine_gives_its_words_in_reading_order() {
        let outputs = [engine(
            "en-US",
            vec![word("total", 120.0, 0.0), word("Invoice", 0.0, 0.0)],
        )];

        assert_eq!(merge(&outputs).text(), "Invoice total");
    }

    #[test]
    fn rows_become_lines_from_top_to_bottom() {
        let outputs = [engine(
            "en-US",
            vec![word("second", 0.0, 1.0), word("first", 0.0, 0.0)],
        )];

        assert_eq!(merge(&outputs).text(), "first\nsecond");
    }

    #[test]
    fn mixed_script_tokens_are_dropped() {
        let outputs = [engine(
            "ar-SA",
            vec![word("فاتورة", 0.0, 0.0), word("وe", 120.0, 0.0)],
        )];

        assert_eq!(merge(&outputs).text(), "فاتورة");
    }

    #[test]
    fn foreign_words_are_dropped_when_another_engine_reads_that_script() {
        let outputs = [
            engine("en-US", vec![word("Invoice", 0.0, 0.0)]),
            engine("ar-SA", vec![word("lnvoice", 0.0, 0.0)]),
        ];

        assert_eq!(merge(&outputs).text(), "Invoice");
    }

    #[test]
    fn a_latin_word_only_the_arabic_engine_read_is_kept() {
        // The English engine missed the error code entirely; the Arabic
        // engine's reading is better than nothing.
        let outputs = [
            engine("en-US", vec![word("error", 0.0, 0.0)]),
            engine(
                "ar-SA",
                vec![word("error", 0.0, 0.0), word("0x80070005", 120.0, 0.0)],
            ),
        ];

        assert_eq!(merge(&outputs).text(), "error 0x80070005");
    }

    #[test]
    fn mixed_script_junk_is_dropped_even_where_no_other_engine_read_anything() {
        // Like the Arabic engine on a game logo the English engine skipped.
        let outputs = [
            engine("en-US", vec![]),
            engine(
                "ar-SA",
                vec![word("وe", 0.0, 0.0), word("uyBإج؟", 120.0, 0.0)],
            ),
        ];

        assert_eq!(merge(&outputs).text(), "");
    }

    #[test]
    fn symbol_heavy_foreign_junk_is_dropped_even_where_nothing_else_read() {
        let outputs = [
            engine("en-US", vec![]),
            engine("ar-SA", vec![word("]oblectO*:t[", 0.0, 0.0)]),
        ];

        assert_eq!(merge(&outputs).text(), "");
    }

    #[test]
    fn a_differently_split_number_from_the_arabic_engine_does_not_replace_english_tokens() {
        // English read "[1, 2, 31}" as tokens; Arabic read one reversed blob.
        let tokens = |a: &str, b: &str| {
            vec![
                Word {
                    text: a.to_owned(),
                    rect: Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 40.0,
                        height: 16.0,
                    },
                },
                Word {
                    text: b.to_owned(),
                    rect: Rect {
                        x: 50.0,
                        y: 0.0,
                        width: 40.0,
                        height: 16.0,
                    },
                },
            ]
        };
        let blob = vec![Word {
            text: "}2,31".to_owned(),
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: 90.0,
                height: 16.0,
            },
        }];

        let english_first = [
            engine("en-US", tokens("2,", "31}")),
            engine("ar-SA", blob.clone()),
        ];
        let arabic_first = [engine("ar-SA", blob), engine("en-US", tokens("2,", "31}"))];

        assert_eq!(merge(&english_first).text(), "2, 31}");
        assert_eq!(merge(&arabic_first).text(), "2, 31}");
    }

    #[test]
    fn a_latin_word_beats_symbol_junk_in_the_same_spot() {
        let outputs = [
            engine("en-US", vec![word("Error", 0.0, 0.0)]),
            engine("ar-SA", vec![word("][:", 0.0, 0.0)]),
        ];

        assert_eq!(merge(&outputs).text(), "Error");
    }

    #[test]
    fn a_native_word_beats_a_foreign_reading_from_an_earlier_engine() {
        let outputs = [
            engine("ar-SA", vec![word("lnvoice", 0.0, 0.0)]),
            engine("en-US", vec![word("Invoice", 0.0, 0.0)]),
        ];

        assert_eq!(merge(&outputs).text(), "Invoice");
    }

    #[test]
    fn foreign_words_are_kept_when_no_engine_reads_that_script() {
        let outputs = [engine("ar-SA", vec![word("Invoice", 0.0, 0.0)])];

        assert_eq!(merge(&outputs).text(), "Invoice");
    }

    #[test]
    fn arabic_beats_overlapping_latin_junk() {
        let outputs = [
            engine("en-US", vec![word("öJ9j•lJ", 0.0, 0.0)]),
            engine("ar-SA", vec![word("فاتورة", 5.0, 0.0)]),
        ];

        assert_eq!(merge(&outputs).text(), "فاتورة");
    }

    #[test]
    fn a_number_read_by_both_engines_appears_once() {
        let outputs = [
            engine(
                "en-US",
                vec![word("Invoice", 0.0, 0.0), word("4512", 120.0, 0.0)],
            ),
            engine("ar-SA", vec![word("4512", 122.0, 0.0)]),
        ];

        assert_eq!(merge(&outputs).text(), "Invoice 4512");
    }

    #[test]
    fn an_arabic_line_reads_right_to_left() {
        // The engine reports words left to right, as they sit on screen.
        let outputs = [engine(
            "ar-SA",
            vec![
                word("4512", 0.0, 0.0),
                word("رقم", 120.0, 0.0),
                word("الكهرباء", 240.0, 0.0),
                word("فاتورة", 360.0, 0.0),
            ],
        )];

        assert_eq!(merge(&outputs).text(), "فاتورة الكهرباء رقم 4512");
    }

    /// A word with an exact box, for line-building tests.
    fn boxed(text: &str, x: f32, y: f32, width: f32, height: f32) -> Word {
        Word {
            text: text.to_owned(),
            rect: Rect {
                x,
                y,
                width,
                height,
            },
        }
    }

    #[test]
    fn an_english_run_inside_an_arabic_line_keeps_its_order() {
        // On screen, left to right: the English run, then the Arabic words.
        // Reading right to left gives the Arabic first, then the English
        // run, which must stay in its own left-to-right order.
        let visual = ["Left", "+", "(right", "-", "Left)", "/", "2", "على", "ركز"];
        let words = visual
            .iter()
            .enumerate()
            .map(|(i, text)| boxed(text, i as f32 * 60.0, 0.0, 50.0, 20.0))
            .collect();

        assert_eq!(
            merge(&[engine("ar-SA", words)]).text(),
            "ركز على Left + (right - Left) / 2"
        );
    }

    #[test]
    fn side_by_side_columns_become_separate_lines() {
        let words = vec![
            boxed("Writing", 0.0, 0.0, 80.0, 20.0),
            boxed("Review", 90.0, 0.0, 70.0, 20.0),
            boxed("Arabic", 700.0, 0.0, 70.0, 20.0),
            boxed("Aether", 780.0, 0.0, 70.0, 20.0),
        ];

        assert_eq!(
            merge(&[engine("en-US", words)]).text(),
            "Writing Review\nArabic Aether"
        );
    }

    #[test]
    fn a_tall_word_does_not_pull_the_next_line_into_its_row() {
        // "(Copilot)" is taller than its neighbours; the next line's words
        // sit just below without overlapping it much.
        let words = vec![
            boxed("signed-in", 0.0, 0.0, 100.0, 30.0),
            boxed("(Copilot)", 110.0, 0.0, 100.0, 45.0),
            boxed("still", 0.0, 28.0, 200.0, 30.0),
            boxed("waiting", 215.0, 28.0, 100.0, 30.0),
        ];

        assert_eq!(
            merge(&[engine("en-US", words)]).text(),
            "signed-in (Copilot)\nstill waiting"
        );
    }

    #[test]
    fn a_far_away_period_stays_with_its_sentence() {
        // An Arabic sentence's final period, drawn at the far left.
        let words = vec![
            boxed(".", 0.0, 0.0, 6.0, 20.0),
            boxed("وتعمل", 300.0, 0.0, 70.0, 20.0),
            boxed("اتجاه،", 380.0, 0.0, 70.0, 20.0),
        ];

        assert_eq!(merge(&[engine("ar-SA", words)]).text(), "اتجاه، وتعمل .");
    }

    #[test]
    fn a_period_sitting_below_its_line_stays_with_it() {
        let words = vec![
            boxed("وتعمل", 300.0, 0.0, 70.0, 20.0),
            boxed("اتجاه،", 380.0, 0.0, 70.0, 20.0),
            boxed(".", 0.0, 18.0, 6.0, 6.0),
        ];

        assert_eq!(merge(&[engine("ar-SA", words)]).text(), "اتجاه، وتعمل .");
    }

    #[test]
    fn an_english_column_next_to_an_arabic_one_is_not_reversed() {
        let words = vec![
            boxed("Welcome", 0.0, 0.0, 80.0, 20.0),
            boxed("to", 90.0, 0.0, 20.0, 20.0),
            boxed("Lakta", 120.0, 0.0, 60.0, 20.0),
            boxed("الكهرباء", 600.0, 0.0, 90.0, 20.0),
            boxed("فاتورة", 700.0, 0.0, 70.0, 20.0),
        ];

        let text = merge(&[engine("en-US", words.clone()), engine("ar-SA", words)]).text();

        assert!(
            text.lines().any(|line| line == "Welcome to Lakta"),
            "{text:?}"
        );
        assert!(
            text.lines().any(|line| line == "فاتورة الكهرباء"),
            "{text:?}"
        );
    }

    #[test]
    fn identical_overlapping_words_from_tiles_are_kept_once() {
        let outputs = [engine(
            "en-US",
            vec![word("Bravo", 0.0, 3.0), word("Bravo", 2.0, 3.0)],
        )];

        assert_eq!(merge(&outputs).text(), "Bravo");
    }

    #[test]
    fn a_word_cut_at_a_tile_edge_loses_to_the_whole_word() {
        let partial = Word {
            text: "Invoic".to_owned(),
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: 91.0,
                height: 29.0,
            },
        };
        let whole = Word {
            text: "Invoice".to_owned(),
            rect: Rect {
                x: 0.0,
                y: 1.0,
                width: 111.0,
                height: 29.0,
            },
        };
        let outputs = [engine("en-US", vec![partial, whole])];

        assert_eq!(merge(&outputs).text(), "Invoice");
    }

    #[test]
    fn no_output_gives_empty_text() {
        assert_eq!(merge(&[]).text(), "");
    }
}
