//! The core engine: indexes screenshots and searches them.
//!
//! This is Lakta's single test seam. It talks to the outside world only
//! through the `TextRecognizer` port, so tests drive it with a fake OCR and
//! an in-memory database.

use std::path::{Path, PathBuf};

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use crate::normalize::{normalize, normalize_with_map};
use crate::ocr_merge::{EngineOutput, Word, merge};
use crate::query::{Query, parse};

/// What one OCR language recognized in one image.
#[derive(Debug, Clone, PartialEq)]
pub struct Recognized {
    /// Original image size, before any scaling or tiling.
    pub width: u32,
    pub height: u32,
    /// Words with boxes in original image coordinates.
    pub words: Vec<Word>,
}

/// The OCR port. The real implementation wraps Windows OCR.
pub trait TextRecognizer {
    /// Enabled OCR languages, in priority order.
    fn languages(&self) -> &[String];
    /// Recognizes `path` in one language.
    fn recognize(&self, path: &Path, language: &str) -> std::result::Result<Recognized, String>;
}

/// The clock port: the current time and the user's time zone, so date
/// words like "today" mean the user's local today.
pub trait Clock {
    /// Now, in Unix seconds.
    fn now(&self) -> i64;
    /// How many seconds local time is ahead of UTC.
    fn utc_offset(&self) -> i32;
}

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("could not read {}: {message}", path.display())]
    Recognize { path: PathBuf, message: String },
    #[error("could not store word positions: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, EngineError>;

/// One search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub path: PathBuf,
    /// The line of screenshot text that matched, if the match was in the text.
    pub snippet: Option<String>,
    /// Where the query matched inside `snippet`, as character ranges
    /// (start inclusive, end exclusive), for highlighting.
    pub highlights: Vec<(usize, usize)>,
    /// When the screenshot was taken, in Unix seconds.
    pub captured_at: i64,
}

/// Indexes and searches screenshots.
pub struct Engine<R> {
    db: Connection,
    recognizer: R,
    clock: Box<dyn Clock>,
}

/// Most results a search returns.
const MAX_RESULTS: i64 = 200;

/// Bumped whenever the schema changes. An older index is rebuilt from
/// scratch: it's a cache of the screenshots, which re-indexing restores.
const SCHEMA_VERSION: i64 = 2;

const SCHEMA: &str = "
    CREATE TABLE screenshot (
        id          INTEGER PRIMARY KEY,
        path        TEXT NOT NULL UNIQUE COLLATE NOCASE,
        text        TEXT NOT NULL,
        words       TEXT NOT NULL,
        width       INTEGER NOT NULL,
        height      INTEGER NOT NULL,
        -- When the screenshot was taken, in Unix seconds.
        captured_at INTEGER NOT NULL
    );
    CREATE INDEX screenshot_captured_at ON screenshot (captured_at);
    -- Normalized copies of everything searchable; rowid = screenshot.id.
    -- app, title and tags stay empty until the tickets that fill them.
    CREATE VIRTUAL TABLE search_index
        USING fts5(name, folder, body, app, title, tags, tokenize = 'trigram');
    -- The same text split into whole words, for 1–2 character terms.
    CREATE VIRTUAL TABLE search_words
        USING fts5(name, folder, body, app, title, tags, tokenize = 'unicode61');
";

impl<R: TextRecognizer> Engine<R> {
    /// Opens (or creates) the index at `path`.
    pub fn open(path: &Path, recognizer: R, clock: impl Clock + 'static) -> Result<Self> {
        let db = Connection::open(path)?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        Self::with_connection(db, recognizer, Box::new(clock))
    }

    /// An index that lives only in memory, for tests.
    pub fn open_in_memory(recognizer: R, clock: impl Clock + 'static) -> Result<Self> {
        Self::with_connection(Connection::open_in_memory()?, recognizer, Box::new(clock))
    }

    fn with_connection(db: Connection, recognizer: R, clock: Box<dyn Clock>) -> Result<Self> {
        let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version != SCHEMA_VERSION {
            db.execute_batch(
                "DROP TABLE IF EXISTS screenshot;
                 DROP TABLE IF EXISTS search_index;
                 DROP TABLE IF EXISTS search_words;",
            )?;
            db.execute_batch(SCHEMA)?;
            db.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        Ok(Self {
            db,
            recognizer,
            clock,
        })
    }

    /// Reads `path` with every enabled OCR language and (re)indexes it.
    /// `captured_at` is when the screenshot was taken, in Unix seconds.
    pub fn index_file(&self, path: &Path, captured_at: i64) -> Result<()> {
        let mut outputs = Vec::new();
        let (mut width, mut height) = (0, 0);
        for language in self.recognizer.languages() {
            let recognized = self
                .recognizer
                .recognize(path, language)
                .map_err(|message| EngineError::Recognize {
                    path: path.to_owned(),
                    message,
                })?;
            (width, height) = (recognized.width, recognized.height);
            outputs.push(EngineOutput {
                language: language.clone(),
                words: recognized.words,
            });
        }

        let merged = merge(&outputs);
        let text = merged.text();
        let words = serde_json::to_string(&merged.words().collect::<Vec<_>>())?;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let folder = path
            .parent()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();

        let id: i64 = self.db.query_row(
            "INSERT INTO screenshot (path, text, words, width, height, captured_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (path) DO UPDATE SET
                 text = excluded.text, words = excluded.words,
                 width = excluded.width, height = excluded.height,
                 captured_at = excluded.captured_at
             RETURNING id",
            params![
                path.to_string_lossy(),
                text,
                words,
                width,
                height,
                captured_at
            ],
            |row| row.get(0),
        )?;
        let (name, folder, body) = (normalize(&name), normalize(&folder), normalize(&text));
        for table in ["search_index", "search_words"] {
            self.db
                .execute(&format!("DELETE FROM {table} WHERE rowid = ?1"), [id])?;
            self.db.execute(
                &format!(
                    "INSERT INTO {table} (rowid, name, folder, body, app, title, tags)
                     VALUES (?1, ?2, ?3, ?4, '', '', '')"
                ),
                params![id, name, folder, body],
            )?;
        }
        Ok(())
    }

    /// The merged OCR text stored for `path`, if it has been indexed.
    pub fn text(&self, path: &Path) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row(
                "SELECT text FROM screenshot WHERE path = ?1",
                [path.to_string_lossy()],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Screenshots matching what the user typed, best first.
    ///
    /// Every term must match: terms of 3+ characters anywhere (trigrams),
    /// shorter ones as whole words. Date words filter by when the
    /// screenshot was taken. An empty query lists recent screenshots.
    pub fn search(&self, text: &str) -> Result<Vec<Hit>> {
        let query = parse(text, self.clock.now(), self.clock.utc_offset());
        let ranked = !query.long_terms.is_empty();

        let mut sql = String::from("SELECT s.path, s.text, s.captured_at ");
        let mut values: Vec<Value> = Vec::new();
        if ranked {
            sql.push_str(
                "FROM search_index JOIN screenshot s ON s.id = search_index.rowid
                 WHERE search_index MATCH ?",
            );
            values.push(fts_expression(&query.long_terms).into());
        } else {
            sql.push_str("FROM screenshot s WHERE 1 = 1");
        }
        if !query.short_terms.is_empty() {
            sql.push_str(
                " AND s.id IN (SELECT rowid FROM search_words WHERE search_words MATCH ?)",
            );
            values.push(fts_expression(&query.short_terms).into());
        }
        if let Some(range) = query.range {
            sql.push_str(" AND s.captured_at >= ? AND s.captured_at < ?");
            values.push(range.start.into());
            values.push(range.end.into());
        }
        if ranked {
            sql.push_str(&format!(" ORDER BY {RANK}, s.captured_at DESC"));
        } else {
            sql.push_str(" ORDER BY s.captured_at DESC");
        }
        sql.push_str(" LIMIT ?");
        values.push(MAX_RESULTS.into());

        let mut statement = self.db.prepare(&sql)?;
        let rows = statement.query_map(params_from_iter(values), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;

        let mut hits = Vec::new();
        for row in rows {
            let (path, text, captured_at) = row?;
            let (snippet, highlights) = match matching_line(&text, &query) {
                Some((line, highlights)) => (Some(line), highlights),
                None => (None, Vec::new()),
            };
            hits.push(Hit {
                path: PathBuf::from(path),
                snippet,
                highlights,
                captured_at,
            });
        }
        Ok(hits)
    }
}

/// Relevance, best first. Column weights, in schema order: name, folder,
/// body, app, title, tags. A tag, the app or the window title is a stronger
/// signal than the file name, which beats the OCR text.
const RANK: &str = "bm25(search_index, 4.0, 1.0, 1.0, 5.0, 4.0, 8.0)";

/// An FTS5 expression requiring every term, each quoted as a literal.
fn fts_expression(terms: &[String]) -> String {
    terms
        .iter()
        .map(|term| format!("\"{}\"", term.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The first line of `text` where the query matches, with the matches as
/// character ranges in that (original, unnormalized) line.
fn matching_line(text: &str, query: &Query) -> Option<(String, Vec<(usize, usize)>)> {
    for line in text.lines() {
        let (normalized, map) = normalize_with_map(line);
        let chars: Vec<char> = normalized.chars().collect();
        let mut found: Vec<(usize, usize)> = Vec::new();
        for term in &query.long_terms {
            found.extend(occurrences(&chars, term, false));
        }
        for term in &query.short_terms {
            found.extend(occurrences(&chars, term, true));
        }
        if found.is_empty() {
            continue;
        }

        // Back to original character positions, merged where they overlap.
        let mut highlights: Vec<(usize, usize)> = found
            .into_iter()
            .map(|(start, end)| (map[start], map[end - 1] + 1))
            .collect();
        highlights.sort_unstable();
        let mut merged: Vec<(usize, usize)> = Vec::new();
        for (start, end) in highlights {
            match merged.last_mut() {
                Some(last) if start <= last.1 => last.1 = last.1.max(end),
                _ => merged.push((start, end)),
            }
        }
        return Some((line.to_owned(), merged));
    }
    None
}

/// Where `term` occurs in `chars`, as character ranges; with `whole_word`,
/// only where it isn't part of a longer word.
fn occurrences(chars: &[char], term: &str, whole_word: bool) -> Vec<(usize, usize)> {
    let term: Vec<char> = term.chars().collect();
    if term.is_empty() || term.len() > chars.len() {
        return Vec::new();
    }
    (0..=chars.len() - term.len())
        .filter(|&start| chars[start..start + term.len()] == term[..])
        .filter(|&start| {
            let end = start + term.len();
            !whole_word
                || ((start == 0 || !chars[start - 1].is_alphanumeric())
                    && (end == chars.len() || !chars[end].is_alphanumeric()))
        })
        .map(|start| (start, start + term.len()))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::ocr_merge::Rect;

    /// A fake OCR: for each file, the words each language "recognizes".
    #[derive(Default)]
    struct FakeOcr {
        languages: Vec<String>,
        files: HashMap<PathBuf, HashMap<String, Vec<Word>>>,
        failing: Vec<PathBuf>,
    }

    impl FakeOcr {
        fn new(languages: &[&str]) -> Self {
            Self {
                languages: languages.iter().map(|l| (*l).to_owned()).collect(),
                ..Self::default()
            }
        }

        /// Makes `language` read `line` (space-separated words) on row `row`.
        fn reads(mut self, path: &str, language: &str, row: u32, line: &str) -> Self {
            let words = self
                .files
                .entry(PathBuf::from(path))
                .or_default()
                .entry(language.to_owned())
                .or_default();
            for (column, text) in line.split_whitespace().enumerate() {
                words.push(Word {
                    text: text.to_owned(),
                    rect: Rect {
                        x: column as f32 * 120.0,
                        y: row as f32 * 40.0,
                        width: 100.0,
                        height: 30.0,
                    },
                });
            }
            self
        }

        fn fails_on(mut self, path: &str) -> Self {
            self.failing.push(PathBuf::from(path));
            self
        }
    }

    impl TextRecognizer for FakeOcr {
        fn languages(&self) -> &[String] {
            &self.languages
        }

        fn recognize(
            &self,
            path: &Path,
            language: &str,
        ) -> std::result::Result<Recognized, String> {
            if self.failing.iter().any(|failing| failing == path) {
                return Err("decoder error".to_owned());
            }
            let words = self
                .files
                .get(path)
                .and_then(|languages| languages.get(language))
                .cloned()
                .unwrap_or_default();
            Ok(Recognized {
                width: 1920,
                height: 1080,
                words,
            })
        }
    }

    /// 2026-11-28 15:00 in Cairo (UTC+2), as Unix seconds.
    const NOW: i64 = 1_795_870_800;
    const CAIRO: i32 = 2 * 3600;

    struct FakeClock {
        now: i64,
    }

    impl Clock for FakeClock {
        fn now(&self) -> i64 {
            self.now
        }

        fn utc_offset(&self) -> i32 {
            CAIRO
        }
    }

    fn fixed_clock() -> FakeClock {
        FakeClock { now: NOW }
    }

    #[test]
    fn the_test_clock_is_the_intended_local_time() {
        let local = NOW + i64::from(CAIRO);
        assert_eq!(
            crate::query::civil_from_days(local.div_euclid(86_400)),
            (2026, 11, 28)
        );
        assert_eq!(local.rem_euclid(86_400), 15 * 3600);
    }

    #[test]
    fn an_index_from_an_older_version_is_rebuilt() {
        let dir = std::env::temp_dir().join(format!("lakta-engine-v1-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("lakta.db");
        {
            // Ticket 02's schema, with one indexed screenshot.
            let old = Connection::open(&db).unwrap();
            old.execute_batch(
                "CREATE TABLE screenshot (id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE,
                     text TEXT NOT NULL, words TEXT NOT NULL, width INTEGER NOT NULL,
                     height INTEGER NOT NULL);
                 CREATE VIRTUAL TABLE search_index USING fts5(name, folder, body, tokenize = 'trigram');
                 INSERT INTO screenshot VALUES (1, 'C:\\old.png', 'stale', '[]', 1, 1);
                 INSERT INTO search_index (rowid, name, folder, body) VALUES (1, 'old.png', '', 'stale');",
            )
            .unwrap();
        }
        let ocr = FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice");

        let engine = Engine::open(&db, ocr, fixed_clock()).unwrap();
        engine.index_file(Path::new(BILL), NOW).unwrap();

        assert!(engine.search("stale").unwrap().is_empty());
        assert_eq!(paths(&engine.search("invoice").unwrap()), vec![BILL]);
    }

    const HOUR: i64 = 3600;

    /// An engine where each screenshot "reads" `text` (one line per `\n`)
    /// and was taken at the given time.
    fn engine_with(screenshots: &[(&str, &str, i64)]) -> Engine<FakeOcr> {
        let mut ocr = FakeOcr::new(&["en-US", "ar-SA"]);
        for (path, text, _) in screenshots {
            for (row, line) in text.lines().enumerate() {
                let language = if line.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c)) {
                    "ar-SA"
                } else {
                    "en-US"
                };
                ocr = ocr.reads(path, language, row as u32, line);
            }
        }
        let engine = Engine::open_in_memory(ocr, fixed_clock()).unwrap();
        for (path, _, captured_at) in screenshots {
            engine.index_file(Path::new(path), *captured_at).unwrap();
        }
        engine
    }

    #[test]
    fn a_two_letter_word_matches_whole_words_only() {
        let engine = engine_with(&[
            (r"C:\s\a.png", "ship the script", NOW),
            (r"C:\s\b.png", "IP address", NOW),
        ]);

        assert_eq!(paths(&engine.search("IP").unwrap()), vec![r"C:\s\b.png"]);
    }

    #[test]
    fn short_and_long_terms_must_all_match() {
        let engine = engine_with(&[
            (r"C:\s\a.png", "IP address", NOW),
            (r"C:\s\b.png", "IP only", NOW),
            (r"C:\s\c.png", "address book", NOW),
        ]);

        assert_eq!(
            paths(&engine.search("ip address").unwrap()),
            vec![r"C:\s\a.png"]
        );
    }

    #[test]
    fn several_long_terms_must_all_match() {
        let engine = engine_with(&[
            (r"C:\s\a.png", "valorant ace clutch", NOW),
            (r"C:\s\b.png", "valorant defeat", NOW),
        ]);

        assert_eq!(
            paths(&engine.search("valorant ace").unwrap()),
            vec![r"C:\s\a.png"]
        );
    }

    #[test]
    fn arabic_indic_digits_find_western_digits() {
        let engine = engine_with(&[(r"C:\s\a.png", "Invoice 345", NOW)]);

        assert_eq!(paths(&engine.search("٣٤٥").unwrap()), vec![r"C:\s\a.png"]);
    }

    #[test]
    fn accents_are_ignored() {
        let engine = engine_with(&[(r"C:\s\a.png", "Café Paris", NOW)]);

        assert_eq!(paths(&engine.search("cafe").unwrap()), vec![r"C:\s\a.png"]);
        assert_eq!(paths(&engine.search("CAFÉ").unwrap()), vec![r"C:\s\a.png"]);
    }

    #[test]
    fn a_date_word_filters_by_when_the_screenshot_was_taken() {
        let engine = engine_with(&[
            (r"C:\s\today.png", "invoice", NOW - 6 * HOUR),
            (r"C:\s\yesterday.png", "invoice", NOW - 24 * HOUR),
        ]);

        assert_eq!(
            paths(&engine.search("invoice today").unwrap()),
            vec![r"C:\s\today.png"]
        );
        assert_eq!(
            paths(&engine.search("invoice امبارح").unwrap()),
            vec![r"C:\s\yesterday.png"]
        );
    }

    #[test]
    fn a_date_word_alone_lists_that_days_screenshots_newest_first() {
        let engine = engine_with(&[
            (r"C:\s\morning.png", "coffee", NOW - 6 * HOUR),
            (r"C:\s\noon.png", "lunch", NOW - 2 * HOUR),
            (r"C:\s\yesterday.png", "dinner", NOW - 24 * HOUR),
        ]);

        assert_eq!(
            paths(&engine.search("النهارده").unwrap()),
            vec![r"C:\s\noon.png", r"C:\s\morning.png"]
        );
    }

    #[test]
    fn a_file_name_match_ranks_above_a_text_only_match() {
        let engine = engine_with(&[
            (
                r"C:\s\notes.png",
                "meeting notes about the quarterly invoice process and budget review",
                NOW,
            ),
            (r"C:\s\invoice-march.png", "", NOW - 48 * HOUR),
        ]);

        assert_eq!(
            paths(&engine.search("invoice").unwrap()),
            vec![r"C:\s\invoice-march.png", r"C:\s\notes.png"]
        );
    }

    #[test]
    fn equal_matches_list_newest_first() {
        let engine = engine_with(&[
            (r"C:\s\older.png", "invoice", NOW - 48 * HOUR),
            (r"C:\s\newer.png", "invoice", NOW - HOUR),
        ]);

        assert_eq!(
            paths(&engine.search("invoice").unwrap()),
            vec![r"C:\s\newer.png", r"C:\s\older.png"]
        );
    }

    #[test]
    fn an_empty_query_lists_recent_screenshots_newest_first() {
        let engine = engine_with(&[
            (r"C:\s\a.png", "one", NOW - 3 * HOUR),
            (r"C:\s\b.png", "two", NOW - HOUR),
            (r"C:\s\c.png", "three", NOW - 2 * HOUR),
        ]);

        assert_eq!(
            paths(&engine.search("  ").unwrap()),
            vec![r"C:\s\b.png", r"C:\s\c.png", r"C:\s\a.png"]
        );
    }

    #[test]
    fn a_hit_says_when_the_screenshot_was_taken() {
        let engine = engine_with(&[(r"C:\s\a.png", "invoice", NOW - HOUR)]);

        assert_eq!(engine.search("invoice").unwrap()[0].captured_at, NOW - HOUR);
    }

    #[test]
    fn the_snippet_highlights_the_match() {
        let engine = engine_with(&[(r"C:\s\a.png", "Electricity invoice due", NOW)]);

        assert_eq!(
            engine.search("invoice").unwrap()[0].highlights,
            vec![(12, 19)]
        );
    }

    #[test]
    fn highlights_point_into_the_original_text() {
        let engine = engine_with(&[(r"C:\s\a.png", "الفاتورة", NOW)]);

        let hit = &engine.search("فاتوره").unwrap()[0];

        assert_eq!(hit.snippet.as_deref(), Some("الفاتورة"));
        assert_eq!(hit.highlights, vec![(2, 8)]);
    }

    #[test]
    fn a_short_term_snippet_skips_partial_words() {
        let engine = engine_with(&[(r"C:\s\a.png", "ship it now\nIP address", NOW)]);

        let hit = &engine.search("ip").unwrap()[0];

        assert_eq!(hit.snippet.as_deref(), Some("IP address"));
        assert_eq!(hit.highlights, vec![(0, 2)]);
    }

    #[test]
    fn results_are_capped() {
        let screenshots: Vec<(String, i64)> = (0..205)
            .map(|i| (format!(r"C:\s\shot{i}.png"), NOW - i64::from(i) * HOUR))
            .collect();
        let refs: Vec<(&str, &str, i64)> = screenshots
            .iter()
            .map(|(path, time)| (path.as_str(), "common words", *time))
            .collect();
        let engine = engine_with(&refs);

        assert_eq!(engine.search("common").unwrap().len(), 200);
    }

    fn paths(hits: &[Hit]) -> Vec<String> {
        hits.iter()
            .map(|hit| hit.path.display().to_string())
            .collect()
    }

    const BILL: &str = r"C:\Shots\Screenshot 2026-11-27 150700.png";
    const CHAT: &str = r"C:\Shots\Screenshot 2026-11-26 221035.png";

    #[test]
    fn finds_a_screenshot_by_a_word_in_it() {
        let ocr = FakeOcr::new(&["en-US"])
            .reads(BILL, "en-US", 0, "Electricity invoice")
            .reads(CHAT, "en-US", 0, "See you tomorrow");
        let engine = Engine::open_in_memory(ocr, fixed_clock()).unwrap();
        engine.index_file(Path::new(BILL), NOW).unwrap();
        engine.index_file(Path::new(CHAT), NOW).unwrap();

        assert_eq!(paths(&engine.search("invoice").unwrap()), vec![BILL]);
    }

    #[test]
    fn finds_a_screenshot_by_its_file_name() {
        let path = r"C:\Shots\valorant-ace.png";
        let engine = Engine::open_in_memory(FakeOcr::new(&["en-US"]), fixed_clock()).unwrap();
        engine.index_file(Path::new(path), NOW).unwrap();

        assert_eq!(paths(&engine.search("valorant").unwrap()), vec![path]);
    }

    #[test]
    fn a_word_in_no_screenshot_finds_nothing() {
        let ocr = FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "Electricity invoice");
        let engine = Engine::open_in_memory(ocr, fixed_clock()).unwrap();
        engine.index_file(Path::new(BILL), NOW).unwrap();

        assert!(engine.search("receipt").unwrap().is_empty());
    }

    #[test]
    fn an_arabic_word_finds_it_with_the_attached_al() {
        let ocr = FakeOcr::new(&["ar-SA"]).reads(BILL, "ar-SA", 0, "الفاتورة");
        let engine = Engine::open_in_memory(ocr, fixed_clock()).unwrap();
        engine.index_file(Path::new(BILL), NOW).unwrap();

        assert_eq!(paths(&engine.search("فاتورة").unwrap()), vec![BILL]);
    }

    #[test]
    fn arabic_spelling_variants_find_each_other() {
        let ocr = FakeOcr::new(&["ar-SA"]).reads(BILL, "ar-SA", 0, "إيصال");
        let engine = Engine::open_in_memory(ocr, fixed_clock()).unwrap();
        engine.index_file(Path::new(BILL), NOW).unwrap();

        assert_eq!(paths(&engine.search("ايصال").unwrap()), vec![BILL]);
    }

    #[test]
    fn indexing_the_same_file_twice_gives_one_result() {
        let ocr = FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice");
        let engine = Engine::open_in_memory(ocr, fixed_clock()).unwrap();
        engine.index_file(Path::new(BILL), NOW).unwrap();
        engine.index_file(Path::new(BILL), NOW).unwrap();

        assert_eq!(engine.search("invoice").unwrap().len(), 1);
    }

    #[test]
    fn latin_junk_over_arabic_text_is_not_searchable() {
        let ocr = FakeOcr::new(&["en-US", "ar-SA"])
            .reads(BILL, "en-US", 0, "öJ9j•lJ")
            .reads(BILL, "ar-SA", 0, "فاتورة");
        let engine = Engine::open_in_memory(ocr, fixed_clock()).unwrap();
        engine.index_file(Path::new(BILL), NOW).unwrap();

        assert!(engine.search("öJ9j").unwrap().is_empty());
        assert_eq!(paths(&engine.search("فاتورة").unwrap()), vec![BILL]);
    }

    #[test]
    fn the_snippet_is_the_line_that_matched() {
        let ocr = FakeOcr::new(&["en-US"])
            .reads(BILL, "en-US", 0, "Account overview")
            .reads(BILL, "en-US", 1, "Electricity invoice due");
        let engine = Engine::open_in_memory(ocr, fixed_clock()).unwrap();
        engine.index_file(Path::new(BILL), NOW).unwrap();

        let hits = engine.search("invoice").unwrap();

        assert_eq!(hits[0].snippet.as_deref(), Some("Electricity invoice due"));
    }

    #[test]
    fn a_file_name_match_has_no_snippet() {
        let path = r"C:\Shots\valorant-ace.png";
        let engine = Engine::open_in_memory(FakeOcr::new(&["en-US"]), fixed_clock()).unwrap();
        engine.index_file(Path::new(path), NOW).unwrap();

        assert_eq!(engine.search("valorant").unwrap()[0].snippet, None);
    }

    #[test]
    fn an_ocr_failure_names_the_file() {
        let engine =
            Engine::open_in_memory(FakeOcr::new(&["en-US"]).fails_on(BILL), fixed_clock()).unwrap();

        let error = engine.index_file(Path::new(BILL), NOW).unwrap_err();

        assert!(matches!(error, EngineError::Recognize { path, .. } if path == Path::new(BILL)));
    }

    #[test]
    fn stores_the_merged_text_of_a_screenshot() {
        let ocr = FakeOcr::new(&["en-US", "ar-SA"])
            .reads(BILL, "en-US", 0, "Invoice 4512")
            .reads(BILL, "ar-SA", 0, "lnvoice 4512");
        let engine = Engine::open_in_memory(ocr, fixed_clock()).unwrap();
        engine.index_file(Path::new(BILL), NOW).unwrap();

        assert_eq!(
            engine.text(Path::new(BILL)).unwrap().as_deref(),
            Some("Invoice 4512")
        );
    }

    #[test]
    fn an_unindexed_file_has_no_text() {
        let engine = Engine::open_in_memory(FakeOcr::new(&["en-US"]), fixed_clock()).unwrap();

        assert_eq!(engine.text(Path::new(BILL)).unwrap(), None);
    }

    #[test]
    fn the_index_survives_reopening() {
        let dir = std::env::temp_dir().join(format!("lakta-engine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("lakta.db");
        let ocr = || FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice");

        Engine::open(&db, ocr(), fixed_clock())
            .unwrap()
            .index_file(Path::new(BILL), NOW)
            .unwrap();
        let reopened = Engine::open(&db, ocr(), fixed_clock()).unwrap();

        assert_eq!(paths(&reopened.search("invoice").unwrap()), vec![BILL]);
    }
}
