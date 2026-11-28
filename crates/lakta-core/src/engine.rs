//! The core engine: indexes screenshots and searches them.
//!
//! This is Lakta's single test seam. It talks to the outside world only
//! through the `TextRecognizer` port, so tests drive it with a fake OCR and
//! an in-memory database.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

use crate::normalize::normalize;
use crate::ocr_merge::{EngineOutput, Word, merge};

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
}

/// Indexes and searches screenshots.
pub struct Engine<R> {
    db: Connection,
    recognizer: R,
}

/// Most results a search returns.
const MAX_RESULTS: i64 = 200;

/// Trigram search can't match terms shorter than this (ticket 03 adds a
/// whole-word index for them).
const MIN_TERM_CHARS: usize = 3;

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS screenshot (
        id     INTEGER PRIMARY KEY,
        path   TEXT NOT NULL UNIQUE COLLATE NOCASE,
        text   TEXT NOT NULL,
        words  TEXT NOT NULL,
        width  INTEGER NOT NULL,
        height INTEGER NOT NULL
    );
    -- Normalized copies of everything searchable; rowid = screenshot.id.
    CREATE VIRTUAL TABLE IF NOT EXISTS search_index
        USING fts5(name, folder, body, tokenize = 'trigram');
";

impl<R: TextRecognizer> Engine<R> {
    /// Opens (or creates) the index at `path`.
    pub fn open(path: &Path, recognizer: R) -> Result<Self> {
        let db = Connection::open(path)?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        Self::with_connection(db, recognizer)
    }

    /// An index that lives only in memory, for tests.
    pub fn open_in_memory(recognizer: R) -> Result<Self> {
        Self::with_connection(Connection::open_in_memory()?, recognizer)
    }

    fn with_connection(db: Connection, recognizer: R) -> Result<Self> {
        db.execute_batch(SCHEMA)?;
        Ok(Self { db, recognizer })
    }

    /// Reads `path` with every enabled OCR language and (re)indexes it.
    pub fn index_file(&self, path: &Path) -> Result<()> {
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
            "INSERT INTO screenshot (path, text, words, width, height)
                 VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (path) DO UPDATE SET
                 text = excluded.text, words = excluded.words,
                 width = excluded.width, height = excluded.height
             RETURNING id",
            params![path.to_string_lossy(), text, words, width, height],
            |row| row.get(0),
        )?;
        self.db
            .execute("DELETE FROM search_index WHERE rowid = ?1", [id])?;
        self.db.execute(
            "INSERT INTO search_index (rowid, name, folder, body) VALUES (?1, ?2, ?3, ?4)",
            params![id, normalize(&name), normalize(&folder), normalize(&text)],
        )?;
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

    /// Screenshots matching every term of `query`, best first.
    pub fn search(&self, query: &str) -> Result<Vec<Hit>> {
        let normalized = normalize(query);
        let terms: Vec<&str> = normalized
            .split_whitespace()
            .filter(|term| term.chars().count() >= MIN_TERM_CHARS)
            .collect();
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let expression = terms
            .iter()
            .map(|term| format!("\"{}\"", term.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(" ");

        let mut statement = self.db.prepare(
            "SELECT screenshot.path, screenshot.text
               FROM search_index JOIN screenshot ON screenshot.id = search_index.rowid
              WHERE search_index MATCH ?1
              ORDER BY rank
              LIMIT ?2",
        )?;
        let rows = statement.query_map(params![expression, MAX_RESULTS], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;

        let mut hits = Vec::new();
        for row in rows {
            let (path, text) = row?;
            hits.push(Hit {
                path: PathBuf::from(path),
                snippet: matching_line(&text, &terms),
            });
        }
        Ok(hits)
    }
}

/// The first line of `text` containing one of the (normalized) `terms`.
fn matching_line(text: &str, terms: &[&str]) -> Option<String> {
    text.lines()
        .find(|line| {
            let line = normalize(line);
            terms.iter().any(|term| line.contains(term))
        })
        .map(str::to_owned)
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
        let engine = Engine::open_in_memory(ocr).unwrap();
        engine.index_file(Path::new(BILL)).unwrap();
        engine.index_file(Path::new(CHAT)).unwrap();

        assert_eq!(paths(&engine.search("invoice").unwrap()), vec![BILL]);
    }

    #[test]
    fn finds_a_screenshot_by_its_file_name() {
        let path = r"C:\Shots\valorant-ace.png";
        let engine = Engine::open_in_memory(FakeOcr::new(&["en-US"])).unwrap();
        engine.index_file(Path::new(path)).unwrap();

        assert_eq!(paths(&engine.search("valorant").unwrap()), vec![path]);
    }

    #[test]
    fn a_word_in_no_screenshot_finds_nothing() {
        let ocr = FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "Electricity invoice");
        let engine = Engine::open_in_memory(ocr).unwrap();
        engine.index_file(Path::new(BILL)).unwrap();

        assert!(engine.search("receipt").unwrap().is_empty());
    }

    #[test]
    fn an_arabic_word_finds_it_with_the_attached_al() {
        let ocr = FakeOcr::new(&["ar-SA"]).reads(BILL, "ar-SA", 0, "الفاتورة");
        let engine = Engine::open_in_memory(ocr).unwrap();
        engine.index_file(Path::new(BILL)).unwrap();

        assert_eq!(paths(&engine.search("فاتورة").unwrap()), vec![BILL]);
    }

    #[test]
    fn arabic_spelling_variants_find_each_other() {
        let ocr = FakeOcr::new(&["ar-SA"]).reads(BILL, "ar-SA", 0, "إيصال");
        let engine = Engine::open_in_memory(ocr).unwrap();
        engine.index_file(Path::new(BILL)).unwrap();

        assert_eq!(paths(&engine.search("ايصال").unwrap()), vec![BILL]);
    }

    #[test]
    fn indexing_the_same_file_twice_gives_one_result() {
        let ocr = FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice");
        let engine = Engine::open_in_memory(ocr).unwrap();
        engine.index_file(Path::new(BILL)).unwrap();
        engine.index_file(Path::new(BILL)).unwrap();

        assert_eq!(engine.search("invoice").unwrap().len(), 1);
    }

    #[test]
    fn latin_junk_over_arabic_text_is_not_searchable() {
        let ocr = FakeOcr::new(&["en-US", "ar-SA"])
            .reads(BILL, "en-US", 0, "öJ9j•lJ")
            .reads(BILL, "ar-SA", 0, "فاتورة");
        let engine = Engine::open_in_memory(ocr).unwrap();
        engine.index_file(Path::new(BILL)).unwrap();

        assert!(engine.search("öJ9j").unwrap().is_empty());
        assert_eq!(paths(&engine.search("فاتورة").unwrap()), vec![BILL]);
    }

    #[test]
    fn the_snippet_is_the_line_that_matched() {
        let ocr = FakeOcr::new(&["en-US"])
            .reads(BILL, "en-US", 0, "Account overview")
            .reads(BILL, "en-US", 1, "Electricity invoice due");
        let engine = Engine::open_in_memory(ocr).unwrap();
        engine.index_file(Path::new(BILL)).unwrap();

        let hits = engine.search("invoice").unwrap();

        assert_eq!(hits[0].snippet.as_deref(), Some("Electricity invoice due"));
    }

    #[test]
    fn a_file_name_match_has_no_snippet() {
        let path = r"C:\Shots\valorant-ace.png";
        let engine = Engine::open_in_memory(FakeOcr::new(&["en-US"])).unwrap();
        engine.index_file(Path::new(path)).unwrap();

        assert_eq!(engine.search("valorant").unwrap()[0].snippet, None);
    }

    #[test]
    fn an_ocr_failure_names_the_file() {
        let engine = Engine::open_in_memory(FakeOcr::new(&["en-US"]).fails_on(BILL)).unwrap();

        let error = engine.index_file(Path::new(BILL)).unwrap_err();

        assert!(matches!(error, EngineError::Recognize { path, .. } if path == Path::new(BILL)));
    }

    #[test]
    fn stores_the_merged_text_of_a_screenshot() {
        let ocr = FakeOcr::new(&["en-US", "ar-SA"])
            .reads(BILL, "en-US", 0, "Invoice 4512")
            .reads(BILL, "ar-SA", 0, "lnvoice 4512");
        let engine = Engine::open_in_memory(ocr).unwrap();
        engine.index_file(Path::new(BILL)).unwrap();

        assert_eq!(
            engine.text(Path::new(BILL)).unwrap().as_deref(),
            Some("Invoice 4512")
        );
    }

    #[test]
    fn an_unindexed_file_has_no_text() {
        let engine = Engine::open_in_memory(FakeOcr::new(&["en-US"])).unwrap();

        assert_eq!(engine.text(Path::new(BILL)).unwrap(), None);
    }

    #[test]
    fn the_index_survives_reopening() {
        let dir = std::env::temp_dir().join(format!("lakta-engine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("lakta.db");
        let ocr = || FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice");

        Engine::open(&db, ocr())
            .unwrap()
            .index_file(Path::new(BILL))
            .unwrap();
        let reopened = Engine::open(&db, ocr()).unwrap();

        assert_eq!(paths(&reopened.search("invoice").unwrap()), vec![BILL]);
    }
}
