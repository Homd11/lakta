//! The core engine: indexes screenshots and searches them.
//!
//! This is Lakta's single test seam. It talks to the outside world only
//! through the `TextRecognizer` port, so tests drive it with a fake OCR and
//! an in-memory database.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

use crate::normalize::{normalize, normalize_with_map};
use crate::ocr_merge::{EngineOutput, Word, merge};
use crate::query::Query;

mod clue;
mod game;
mod live;
mod search;
mod tags;

pub use clue::WindowEvent;
pub use live::{FileProbe, FileStat, Job, JobResult, Next, Outcome, Status, thousands};
pub use search::{IndexCounts, MarkedText, Screenshot, Searcher, SeenApp};
pub use tags::{GameSession, Review, Tagger};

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
    /// The offset in effect at Unix second `unix_secs`: it changes with
    /// daylight saving, so old screenshots need their own date's offset.
    fn utc_offset_at(&self, _unix_secs: i64) -> i32 {
        self.utc_offset()
    }
    /// Now, in Unix milliseconds: retry delays are shorter than a second.
    fn now_millis(&self) -> i64 {
        self.now() * 1000
    }
    /// Milliseconds from some fixed start that never go backwards, for the
    /// queue's due times: the wall clock can be set back, which would stall
    /// every retry. The default is the wall clock, for fake clocks.
    fn monotonic_millis(&self) -> i64 {
        self.now_millis()
    }
}

/// What every enabled OCR language found in one image.
#[derive(Debug, Clone)]
pub struct Recognition {
    /// Original image width and height.
    pub width: u32,
    pub height: u32,
    /// One output per language, in priority order.
    pub outputs: Vec<EngineOutput>,
}

/// Runs every language of `recognizer` over `path`. This is the slow part of
/// indexing, and the only part that needs no database, so workers run it.
pub fn recognize_all<R: TextRecognizer>(
    recognizer: &R,
    path: &Path,
) -> std::result::Result<Recognition, String> {
    let mut outputs = Vec::new();
    let (mut width, mut height) = (0, 0);
    for language in recognizer.languages() {
        let recognized = recognizer.recognize(path, language)?;
        (width, height) = (recognized.width, recognized.height);
        outputs.push(EngineOutput {
            language: language.clone(),
            words: recognized.words,
        });
    }
    Ok(Recognition {
        width,
        height,
        outputs,
    })
}

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("could not read {}: {message}", path.display())]
    Recognize { path: PathBuf, message: String },
    #[error("could not store word positions: {0}")]
    Json(#[from] serde_json::Error),
    /// The index holds the user's tags, so it is never dropped to cope.
    #[error("this index was made by a newer Lakta (version {0}); update Lakta to use it")]
    NewerVersion(i64),
    #[error("the index is not ready yet")]
    NotReady,
    #[error("a tag must be 1 to 40 characters")]
    BadTag,
}

pub type Result<T> = std::result::Result<T, EngineError>;

/// One search result.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    /// The screenshot's id in the index, for `Searcher::marks` and `screenshot`.
    pub id: i64,
    pub path: PathBuf,
    /// The image size in pixels.
    pub width: u32,
    pub height: u32,
    /// Where the matched words sit, as `[x, y, w, h]` fractions of the image.
    /// `None` when not computed yet: ask `Searcher::marks`.
    pub marks: Option<Vec<[f32; 4]>>,
    /// The line of screenshot text that matched, if the match was in the text.
    pub snippet: Option<String>,
    /// Where the query matched inside `snippet`, as character ranges
    /// (start inclusive, end exclusive), for highlighting.
    pub highlights: Vec<(usize, usize)>,
    /// When the screenshot was taken, in Unix seconds.
    pub captured_at: i64,
    /// The app that was in front when it was taken (its friendly name), for
    /// screenshots that appeared while Lakta ran.
    pub app: Option<String>,
    /// The window title that was in front, unless it was a private window.
    pub title: Option<String>,
    /// Where the query matched inside `title`, as character ranges.
    pub title_highlights: Vec<(usize, usize)>,
    /// The tags, as first typed, in the order they were added.
    pub tags: Vec<String>,
}

/// Indexes and searches screenshots.
pub struct Engine<R> {
    db: Connection,
    recognizer: R,
    clock: Box<dyn Clock>,
    probe: Box<dyn FileProbe>,
    /// Files waiting to be indexed or removed (see `live`).
    queue: RefCell<live::Queue>,
    /// Files whose OCR has been handed out and not yet completed.
    in_flight: RefCell<std::collections::HashMap<String, live::Task>>,
    paused: std::cell::Cell<bool>,
    /// Backlog files queued since the backlog last drained (see `status`).
    backlog_total: std::cell::Cell<usize>,
    /// The recent foreground windows, for the app clue (see `clue`).
    windows: RefCell<clue::History>,
    /// A game is in front: OCR waits (see `game`).
    in_game: std::cell::Cell<bool>,
    /// The process of the game in front, so its exit ends the pause.
    game_pid: std::cell::Cell<Option<u32>>,
    /// Rows recorded while in a game, waiting for `next_job` to report them.
    taken_in_game: std::cell::Cell<Vec<i64>>,
    /// The user's per-app game choices, exe names in lower case.
    game_overrides: RefCell<std::collections::HashMap<String, bool>>,
    /// Which folders are read at all (see `set_scope`).
    scope: RefCell<live::Scope>,
}

/// Most results a search returns.
const MAX_RESULTS: i64 = 200;

/// Bumped whenever the schema changes. From version 8 the index holds the
/// user's tags, which can't be rebuilt: change it only by migrating in place,
/// and refuse (never drop) an index from a newer version. Versions below 5
/// predate any user data and are still rebuilt.
const SCHEMA_VERSION: i64 = 10;

/// Version 5 to 6, in place: the app clue columns. Rebuilding would mean
/// reading every screenshot again, which takes minutes.
const MIGRATE_5_TO_6: &str = "
    ALTER TABLE screenshot ADD COLUMN app TEXT;
    ALTER TABLE screenshot ADD COLUMN app_exe TEXT;
    ALTER TABLE screenshot ADD COLUMN title TEXT;
";

const SCHEMA: &str = "
    CREATE TABLE screenshot (
        id          INTEGER PRIMARY KEY,
        path        TEXT NOT NULL UNIQUE COLLATE NOCASE,
        text        TEXT NOT NULL,
        words       TEXT NOT NULL,
        width       INTEGER NOT NULL,
        height      INTEGER NOT NULL,
        -- When the screenshot was taken, in Unix seconds.
        captured_at INTEGER NOT NULL,
        -- What the file looked like when it was read (modified in Unix
        -- milliseconds): if size and modified
        -- time still match, the file hasn't changed and isn't read again.
        size        INTEGER NOT NULL DEFAULT 0,
        modified    INTEGER NOT NULL DEFAULT 0,
        -- 'failed' files keep a record so the next startup retries them;
        -- 'skipped_cloud' files are known but cloud-only, never read.
        -- 'pending' files were recorded while a game was in front: known by
        -- name and app, their text comes after the game.
        status     TEXT NOT NULL DEFAULT 'indexed'
                    CHECK (status IN ('pending', 'indexed', 'failed', 'skipped_cloud')),
        -- Hash of the file's bytes, computed once per file version. It finds
        -- a renamed or moved file's record again. NULL when never hashed.
        content_hash TEXT,
        -- The app and window title in front when a new screenshot was taken:
        -- friendly name, exe file name, title (NULL for none, or a private
        -- window). Screenshots found by reconciling have none.
        app         TEXT,
        app_exe     TEXT,
        title       TEXT,
        -- The game session it was taken in (see `game`).
        game_session_id INTEGER
    );
    CREATE INDEX screenshot_captured_at ON screenshot (captured_at);
    CREATE INDEX screenshot_content_hash ON screenshot (content_hash);
    CREATE INDEX screenshot_game_session ON screenshot (game_session_id);
    CREATE TABLE game_session (
        id         INTEGER PRIMARY KEY,
        exe        TEXT NOT NULL COLLATE NOCASE,
        app        TEXT NOT NULL,
        pid        INTEGER NOT NULL,
        -- Unix seconds; ended_at is NULL while the game's process runs.
        started_at INTEGER NOT NULL,
        ended_at   INTEGER,
        -- Whether the user has been through its screenshots (ticket 13).
        reviewed   INTEGER NOT NULL DEFAULT 0
    );
    -- Normalized copies of everything searchable; rowid = screenshot.id.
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
        // A searcher on another connection reads while this one writes.
        db.busy_timeout(search::BUSY_TIMEOUT)?;
        Self::with_connection(db, recognizer, Box::new(clock))
    }

    /// An index that lives only in memory, for tests.
    pub fn open_in_memory(recognizer: R, clock: impl Clock + 'static) -> Result<Self> {
        Self::with_connection(Connection::open_in_memory()?, recognizer, Box::new(clock))
    }

    fn with_connection(db: Connection, recognizer: R, clock: Box<dyn Clock>) -> Result<Self> {
        let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(EngineError::NewerVersion(version));
        }
        if (5..SCHEMA_VERSION).contains(&version) {
            let tx = db.unchecked_transaction()?;
            if version == 5 {
                db.execute_batch(MIGRATE_5_TO_6)?;
            }
            if version <= 6 {
                db.execute_batch(game::MIGRATE_6_TO_7)?;
            }
            if version <= 7 {
                db.execute_batch(tags::MIGRATE_7_TO_8)?;
            }
            if version <= 8 {
                db.execute_batch(live::MIGRATE_8_TO_9)?;
            }
            db.execute_batch(live::MIGRATE_9_TO_10)?;
            db.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            tx.commit()?;
        } else if version != SCHEMA_VERSION {
            // Below 5: from before any user data existed.
            let tx = db.unchecked_transaction()?;
            db.execute_batch(
                "DROP TABLE IF EXISTS game_session;
                 DROP TABLE IF EXISTS screenshot;
                 DROP TABLE IF EXISTS search_index;
                 DROP TABLE IF EXISTS search_words;",
            )?;
            db.execute_batch(SCHEMA)?;
            db.execute_batch(tags::MIGRATE_7_TO_8)?;
            db.execute_batch(live::MIGRATE_8_TO_9)?;
            db.execute_batch(live::MIGRATE_9_TO_10)?;
            db.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            tx.commit()?;
        }
        Ok(Self {
            db,
            recognizer,
            clock,
            probe: Box::new(live::NoFiles),
            queue: RefCell::default(),
            in_flight: RefCell::default(),
            paused: std::cell::Cell::default(),
            backlog_total: std::cell::Cell::default(),
            windows: RefCell::default(),
            in_game: std::cell::Cell::default(),
            game_pid: std::cell::Cell::default(),
            taken_in_game: std::cell::Cell::default(),
            game_overrides: RefCell::default(),
            scope: RefCell::default(),
        })
    }

    /// The foreground window changed, or its title did. Screenshots that
    /// appear afterwards are matched to the window that was in front when the
    /// file was created, so keep these coming in order.
    pub fn window_changed(&self, event: WindowEvent) {
        self.track_game(&event);
        self.windows.borrow_mut().push(event);
    }

    /// Uses `probe` to look at the file system. Without one, the engine
    /// sees no files, which is all a search-only caller needs.
    #[must_use]
    pub fn with_probe(mut self, probe: impl FileProbe + 'static) -> Self {
        self.probe = Box::new(probe);
        self
    }

    /// Reads `path` with every enabled OCR language and (re)indexes it.
    /// `captured_at` is when the screenshot was taken, in Unix seconds.
    pub fn index_file(&self, path: &Path, captured_at: i64) -> Result<()> {
        // Remember the file's size and time, so a later `reconcile` can tell
        // it hasn't changed. A caller without a probe gets zeros and one
        // extra read at the next reconcile.
        let stat = self.probe.stat(path).ok().flatten();
        let (size, modified) =
            stat.map_or((0, captured_at * 1000), |stat| (stat.size, stat.modified));
        // Hash local files so a later rename can be recognised. Never a
        // cloud-only file: reading it would download it.
        let hash = stat
            .filter(|stat| !crate::files::is_cloud_only(stat.attributes))
            .and_then(|_| self.probe.content_hash(path).ok());
        self.read_and_store(path, size, modified, captured_at, hash.as_deref())
    }

    /// OCRs `path` and stores the result as indexed.
    fn read_and_store(
        &self,
        path: &Path,
        size: u64,
        modified: i64,
        captured_at: i64,
        content_hash: Option<&str>,
    ) -> Result<()> {
        let recognition =
            recognize_all(&self.recognizer, path).map_err(|message| EngineError::Recognize {
                path: path.to_owned(),
                message,
            })?;
        self.store(
            path,
            &recognition,
            size,
            modified,
            captured_at,
            content_hash,
            None,
        )
        .map(|_| ())
    }

    /// Stores what OCR found in `path` as indexed. A new `clue` is recorded;
    /// without one, whatever clue the file already has is kept. `false` when
    /// nothing was stored: the user took this file out of search.
    #[allow(clippy::too_many_arguments)]
    fn store(
        &self,
        path: &Path,
        recognition: &Recognition,
        size: u64,
        modified: i64,
        captured_at: i64,
        content_hash: Option<&str>,
        clue: Option<&clue::Clue>,
    ) -> Result<bool> {
        let (width, height) = (recognition.width, recognition.height);
        let merged = merge(&recognition.outputs);
        let text = merged.text();
        let words = serde_json::to_string(&merged.words().collect::<Vec<_>>())?;
        let (name, folder) = name_and_folder(path);

        // One transaction: the row, and the search rows that go with it, are
        // all written or none are. (Otherwise stopping between statements
        // could leave a file marked indexed that search cannot find.)
        let tx = self.db.unchecked_transaction()?;
        // Unless the file was taken out of search, checked in this same
        // write: the removal may have just been committed by the tagger.
        let stored: Option<(i64, StoredClue)> = self
            .db
            .query_row(
                &format!(
                    "INSERT INTO screenshot
                     (path, text, words, width, height, captured_at, size, modified, status,
                      content_hash, app, app_exe, title)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'indexed', ?9, ?10, ?11, ?12
                 WHERE {}
             ON CONFLICT (path) DO UPDATE SET
                 text = excluded.text, words = excluded.words,
                 width = excluded.width, height = excluded.height,
                 captured_at = excluded.captured_at, size = excluded.size,
                 modified = excluded.modified, status = 'indexed',
                 content_hash = excluded.content_hash,
                 app = COALESCE(excluded.app, app),
                 app_exe = COALESCE(excluded.app_exe, app_exe),
                 title = COALESCE(excluded.title, title)
             RETURNING id, app, app_exe, title",
                    live::not_removed(13, 7, 8)
                ),
                params![
                    path.to_string_lossy(),
                    text,
                    words,
                    width,
                    height,
                    captured_at,
                    size as i64,
                    modified,
                    content_hash,
                    // An unknown app (a protected process) is stored as none.
                    clue.map(|clue| &clue.app).filter(|app| !app.is_empty()),
                    clue.map(|clue| &clue.exe).filter(|exe| !exe.is_empty()),
                    clue.and_then(|clue| clue.title.as_ref()),
                    live::key(path),
                ],
                |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?, row.get(3)?))),
            )
            .optional()?;
        let Some((id, (app, app_exe, title))) = stored else {
            return Ok(false);
        };
        let (name, folder, body) = (normalize(&name), normalize(&folder), normalize(&text));
        // The search rows follow the stored clue, which may be an older one.
        let app = app.map_or_else(String::new, |app| {
            clue::searchable_app(&app, app_exe.as_deref().unwrap_or_default())
        });
        let title = title.map_or_else(String::new, |title| normalize(&title));
        self.delete_search_rows(id)?;
        write_search_rows(&self.db, id, &name, &folder, &body, &app, &title)?;
        if let Some(exe) = app_exe.as_deref() {
            self.link_session(id, exe, captured_at)?;
        }
        tx.commit()?;
        Ok(true)
    }

    fn delete_search_rows(&self, id: i64) -> Result<()> {
        for table in ["search_index", "search_words"] {
            self.db
                .execute(&format!("DELETE FROM {table} WHERE rowid = ?1"), [id])?;
        }
        Ok(())
    }

    /// The merged OCR text stored for `path`, if it has been indexed.
    pub fn text(&self, path: &Path) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row(
                "SELECT text FROM screenshot WHERE path = ?1 AND status = 'indexed'",
                [path.to_string_lossy()],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Screenshots matching what the user typed, best first. See [`Searcher`].
    pub fn search(&self, text: &str) -> Result<Vec<Hit>> {
        search::search(&self.db, &*self.clock, text, MAX_RESULTS)
    }

    /// Where the matched words sit in each of `ids`. See [`Searcher::marks`].
    pub fn marks(&self, text: &str, ids: &[i64]) -> Result<Vec<(i64, Vec<[f32; 4]>)>> {
        search::marks(&self.db, &*self.clock, text, ids)
    }
}

/// The app clue a stored screenshot ends up with: app, exe and title.
type StoredClue = (Option<String>, Option<String>, Option<String>);

/// Adds screenshot `id` to both search tables. All text is already normalized.
fn write_search_rows(
    db: &Connection,
    id: i64,
    name: &str,
    folder: &str,
    body: &str,
    app: &str,
    title: &str,
) -> Result<()> {
    // A re-read file keeps its tags: they live in their own tables.
    let tags = tags::searchable(db, id)?;
    for table in ["search_index", "search_words"] {
        db.execute(
            &format!(
                "INSERT INTO {table} (rowid, name, folder, body, app, title, tags)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)"
            ),
            params![id, name, folder, body, app, title, tags],
        )?;
    }
    Ok(())
}

/// The file name and its folder's name, as stored for searching.
fn name_and_folder(path: &Path) -> (String, String) {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let folder = path
        .parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    (name, folder)
}

/// Relevance, best first, from FTS5 table `table`. Column weights, in schema
/// order: name, folder, body, app, title, tags. A tag, the app or the window
/// title is a stronger signal than the file name, which beats the OCR text.
fn rank(table: &str) -> String {
    format!("bm25({table}, 4.0, 1.0, 1.0, 5.0, 4.0, 8.0)")
}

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
    text.lines().find_map(|line| {
        let highlights = line_highlights(line, query);
        (!highlights.is_empty()).then(|| (line.to_owned(), highlights))
    })
}

/// Every match of `query` in all of `text`, as character ranges in the
/// original text, for showing a screenshot's whole OCR text highlighted.
fn text_highlights(text: &str, query: &Query) -> Vec<(usize, usize)> {
    let mut highlights = Vec::new();
    let mut offset = 0;
    for line in text.split('\n') {
        highlights.extend(
            line_highlights(line, query)
                .into_iter()
                .map(|(start, end)| (start + offset, end + offset)),
        );
        offset += line.chars().count() + 1;
    }
    highlights
}

/// Where `query` matches in one line, as character ranges in the original
/// (unnormalized) line, merged where they overlap.
fn line_highlights(line: &str, query: &Query) -> Vec<(usize, usize)> {
    let (normalized, map) = normalize_with_map(line);
    let chars: Vec<char> = normalized.chars().collect();
    let mut found: Vec<(usize, usize)> = Vec::new();
    for term in &query.long_terms {
        let boundary = if is_word_start_term(term) {
            Boundary::WordStart
        } else {
            Boundary::Anywhere
        };
        found.extend(occurrences(&chars, term, boundary));
    }
    for term in &query.short_terms {
        found.extend(occurrences(&chars, term, Boundary::WholeWord));
    }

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
    merged
}

/// Where a term has to sit in a word to count as a match.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Boundary {
    /// Anywhere: Arabic words take attached prefixes (`ال`, `و`, `ب`), and
    /// digits can be part of a longer code.
    Anywhere,
    /// At the start of a word: English has no such prefixes, and "play"
    /// shouldn't find "display".
    WordStart,
    /// Exactly a whole word.
    WholeWord,
}

/// Whether `term` has Latin letters, so it must start a word.
fn is_word_start_term(term: &str) -> bool {
    term.chars()
        .any(|c| c.is_ascii_alphabetic() || ('\u{00C0}'..='\u{024F}').contains(&c))
}

/// Where `term` occurs in `chars`, as character ranges, under `boundary`.
fn occurrences(chars: &[char], term: &str, boundary: Boundary) -> Vec<(usize, usize)> {
    let term: Vec<char> = term.chars().collect();
    if term.is_empty() || term.len() > chars.len() {
        return Vec::new();
    }
    (0..=chars.len() - term.len())
        .filter(|&start| chars[start..start + term.len()] == term[..])
        .filter(|&start| {
            let end = start + term.len();
            let starts_word = start == 0 || !chars[start - 1].is_alphanumeric();
            let ends_word = end == chars.len() || !chars[end].is_alphanumeric();
            match boundary {
                Boundary::Anywhere => true,
                Boundary::WordStart => starts_word,
                Boundary::WholeWord => starts_word && ends_word,
            }
        })
        .map(|start| (start, start + term.len()))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::ocr_merge::Rect;
    use crate::query::parse;

    #[test]
    fn the_whole_text_is_highlighted_line_after_line() {
        let query = parse("invoice", 0, |_| 0);
        let text = "first line\nan invoice here\nInvoice again";

        let highlights = text_highlights(text, &query);

        let chars: Vec<char> = text.chars().collect();
        let marked: Vec<String> = highlights
            .iter()
            .map(|&(start, end)| chars[start..end].iter().collect())
            .collect();
        assert_eq!(marked, ["invoice", "Invoice"]);
    }

    #[test]
    fn whole_text_highlights_count_arabic_characters_not_bytes() {
        let query = parse("فاتورة", 0, |_| 0);
        let text = "رسالة جديدة\nوصلت الفاتورة";

        let highlights = text_highlights(text, &query);

        let chars: Vec<char> = text.chars().collect();
        let marked: Vec<String> = highlights
            .iter()
            .map(|&(start, end)| chars[start..end].iter().collect())
            .collect();
        assert_eq!(marked, ["فاتورة"]);
    }

    /// A fake OCR: for each file, the words each language "recognizes".
    #[derive(Default)]
    struct FakeOcr {
        languages: Vec<String>,
        files: HashMap<PathBuf, HashMap<String, Vec<Word>>>,
        failing: Vec<PathBuf>,
        /// Files whose next N recognitions fail, then succeed.
        flaky: RefCell<HashMap<PathBuf, usize>>,
        /// How many times `recognize` has been called.
        calls: std::cell::Cell<usize>,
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

        /// Like a half-written file: the first `times` reads of it fail.
        fn fails_times(self, path: &str, times: usize) -> Self {
            self.flaky.borrow_mut().insert(PathBuf::from(path), times);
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
            self.calls.set(self.calls.get() + 1);
            if self.failing.iter().any(|failing| failing == path) {
                return Err("decoder error".to_owned());
            }
            if let Some(left) = self.flaky.borrow_mut().get_mut(path) {
                if *left > 0 {
                    *left -= 1;
                    return Err("not a complete image yet".to_owned());
                }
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

    /// A scratch folder that is deleted when dropped (the tests would
    /// otherwise leave one behind per run).
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn join(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_test_temp_dir_is_removed_when_dropped() {
        let path = {
            let dir = TempDir::new("lakta-engine-guard");
            std::fs::write(dir.join("a.db"), b"x").unwrap();
            dir.0.clone()
        };

        assert!(!path.exists(), "{} was left behind", path.display());
    }

    #[test]
    fn an_index_from_an_older_version_is_rebuilt() {
        let dir = TempDir::new("lakta-engine-v1");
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

    #[test]
    fn an_english_term_matches_at_the_start_of_a_word() {
        let engine = engine_with(&[
            (r"C:\s\a.png", "PlayStation 5", NOW),
            (r"C:\s\b.png", "the players", NOW),
            (r"C:\s\c.png", "Display settings", NOW),
            (r"C:\s\d.png", "now displaying", NOW),
        ]);

        let mut found = paths(&engine.search("play").unwrap());
        found.sort();

        assert_eq!(found, vec![r"C:\s\a.png", r"C:\s\b.png"]);
    }

    #[test]
    fn an_english_term_matches_after_a_non_letter() {
        let engine = engine_with(&[(r"C:\s\a.png", "open-play_mode", NOW)]);

        assert_eq!(paths(&engine.search("play").unwrap()).len(), 1);
    }

    #[test]
    fn arabic_and_digit_terms_still_match_inside_words() {
        let engine = engine_with(&[
            (r"C:\s\a.png", "الفاتورة", NOW),
            (r"C:\s\b.png", "INV4512", NOW),
        ]);

        assert_eq!(
            paths(&engine.search("فاتورة").unwrap()),
            vec![r"C:\s\a.png"]
        );
        assert_eq!(paths(&engine.search("4512").unwrap()), vec![r"C:\s\b.png"]);
    }

    #[test]
    fn a_word_start_term_combines_with_a_date_word() {
        let engine = engine_with(&[
            (r"C:\s\new.png", "PlayStation", NOW - HOUR),
            (r"C:\s\old.png", "PlayStation", NOW - 48 * HOUR),
            (r"C:\s\new2.png", "display", NOW - HOUR),
        ]);

        assert_eq!(
            paths(&engine.search("play today").unwrap()),
            vec![r"C:\s\new.png"]
        );
    }

    #[test]
    fn the_snippet_skips_lines_where_the_term_is_inside_a_word() {
        let engine = engine_with(&[(r"C:\s\a.png", "display mode\nPlayStation 5", NOW)]);

        let hit = &engine.search("play").unwrap()[0];

        assert_eq!(hit.snippet.as_deref(), Some("PlayStation 5"));
        assert_eq!(hit.highlights, vec![(0, 4)]);
    }

    #[test]
    fn filtering_happens_before_the_result_cap() {
        // 150 newer "display" screenshots must not crowd out the 100 real ones.
        let mut screenshots: Vec<(String, &str, i64)> = Vec::new();
        for i in 0..150 {
            screenshots.push((format!(r"C:\s\d{i}.png"), "display", NOW - i64::from(i)));
        }
        for i in 0..100 {
            screenshots.push((
                format!(r"C:\s\p{i}.png"),
                "playing",
                NOW - 1000 - i64::from(i),
            ));
        }
        let refs: Vec<(&str, &str, i64)> = screenshots
            .iter()
            .map(|(path, text, time)| (path.as_str(), *text, *time))
            .collect();
        let engine = engine_with(&refs);

        assert_eq!(engine.search("play").unwrap().len(), 100);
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

    // ---- Live indexing: a fake file system and a clock the test advances.

    use std::cell::Cell;
    use std::collections::BTreeMap;
    use std::rc::Rc;

    const SHOTS: &str = r"C:\Shots";
    const ATTR_ARCHIVE: u32 = 0x20;
    const ATTR_PINNED: u32 = 0x0008_0000;
    const ATTR_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
    const T0: i64 = 1_795_800_000;

    /// A fake disk the test edits; clones share the same files.
    #[derive(Clone, Default)]
    struct FakeDisk {
        files: Rc<RefCell<BTreeMap<PathBuf, FileStat>>>,
        unlistable: Rc<RefCell<Vec<PathBuf>>>,
        /// Files whose `stat` fails with an error other than "missing".
        unreadable: Rc<RefCell<Vec<PathBuf>>>,
        /// What each file holds; equal contents hash equal. By default a
        /// file holds its own path, so two files differ unless the test says so.
        contents: Rc<RefCell<BTreeMap<PathBuf, String>>>,
        /// Every file whose bytes were read (hashed), in order.
        hashed: Rc<RefCell<Vec<PathBuf>>>,
    }

    impl FakeDisk {
        /// A file last modified at `modified` Unix seconds.
        fn put(&self, path: &str, size: u64, modified: i64) {
            self.put_ms(path, size, modified * 1000);
        }

        /// A file last modified at `modified_ms` Unix milliseconds.
        fn put_ms(&self, path: &str, size: u64, modified_ms: i64) {
            let stat = FileStat {
                size,
                modified: modified_ms,
                created: modified_ms,
                attributes: ATTR_ARCHIVE,
            };
            self.files.borrow_mut().insert(PathBuf::from(path), stat);
            self.contents
                .borrow_mut()
                .entry(PathBuf::from(path))
                .or_insert_with(|| path.to_owned());
        }

        /// Renames or moves a file; its contents and times go with it.
        fn rename(&self, from: &str, to: &str) {
            let stat = self.files.borrow_mut().remove(Path::new(from));
            let content = self.contents.borrow_mut().remove(Path::new(from));
            if let (Some(stat), Some(content)) = (stat, content) {
                self.files.borrow_mut().insert(PathBuf::from(to), stat);
                self.contents
                    .borrow_mut()
                    .insert(PathBuf::from(to), content);
            }
        }

        /// How many times a file's bytes have been read.
        fn hash_count(&self) -> usize {
            self.hashed.borrow().len()
        }

        fn set_attributes(&self, path: &str, attributes: u32) {
            if let Some(stat) = self.files.borrow_mut().get_mut(Path::new(path)) {
                stat.attributes = attributes;
            }
        }

        fn set_created(&self, path: &str, created_ms: i64) {
            if let Some(stat) = self.files.borrow_mut().get_mut(Path::new(path)) {
                stat.created = created_ms;
            }
        }

        fn delete(&self, path: &str) {
            self.files.borrow_mut().remove(Path::new(path));
        }

        fn make_unreadable(&self, path: &str) {
            self.unreadable.borrow_mut().push(PathBuf::from(path));
        }

        fn make_readable(&self, path: &str) {
            self.unreadable
                .borrow_mut()
                .retain(|p| p != Path::new(path));
        }

        fn make_unlistable(&self, folder: &str) {
            self.unlistable.borrow_mut().push(PathBuf::from(folder));
        }
    }

    impl FileProbe for FakeDisk {
        fn stat(&self, path: &Path) -> std::result::Result<Option<FileStat>, String> {
            if self.unreadable.borrow().iter().any(|p| p == path) {
                return Err("access denied".to_owned());
            }
            Ok(self.files.borrow().get(path).copied())
        }

        fn list(&self, folder: &Path) -> std::result::Result<Vec<PathBuf>, String> {
            if self.unlistable.borrow().iter().any(|f| f == folder) {
                return Err("the folder is not available".to_owned());
            }
            Ok(self
                .files
                .borrow()
                .keys()
                .filter(|path| path.parent() == Some(folder))
                .cloned()
                .collect())
        }

        fn content_hash(&self, path: &Path) -> std::result::Result<String, String> {
            self.hashed.borrow_mut().push(path.to_owned());
            self.contents
                .borrow()
                .get(path)
                .cloned()
                .ok_or_else(|| "no such file".to_owned())
        }
    }

    /// A clock the test moves forward, in milliseconds.
    #[derive(Clone)]
    struct StepClock(Rc<Cell<i64>>);

    impl Clock for StepClock {
        fn now(&self) -> i64 {
            self.0.get().div_euclid(1000)
        }

        fn utc_offset(&self) -> i32 {
            CAIRO
        }

        fn now_millis(&self) -> i64 {
            self.0.get()
        }
    }

    /// An engine over a fake disk and a fake clock.
    struct Live {
        engine: Engine<FakeOcr>,
        disk: FakeDisk,
        clock: StepClock,
    }

    impl Live {
        fn new(ocr: FakeOcr) -> Self {
            Self::with_engine(ocr, |ocr, clock| {
                Engine::open_in_memory(ocr, clock).unwrap()
            })
        }

        /// On a database file, for tests that tag (a tagger has its own connection).
        fn at(db: &Path, ocr: FakeOcr) -> Self {
            Self::with_engine(ocr, |ocr, clock| Engine::open(db, ocr, clock).unwrap())
        }

        fn with_engine(
            ocr: FakeOcr,
            open: impl FnOnce(FakeOcr, StepClock) -> Engine<FakeOcr>,
        ) -> Self {
            let disk = FakeDisk::default();
            let clock = StepClock(Rc::new(Cell::new(NOW * 1000)));
            let engine = open(ocr, clock.clone()).with_probe(disk.clone());
            Self {
                engine,
                disk,
                clock,
            }
        }

        fn advance(&self, millis: i64) {
            self.clock.0.set(self.clock.0.get() + millis);
        }

        /// Moves time forward `millis`, then does what's due.
        fn step(&self, millis: i64) -> Vec<Outcome> {
            self.advance(millis);
            self.engine.process_due().unwrap()
        }

        /// Lets `millis` of time pass in 250 ms ticks, like the real loop.
        /// Returns each outcome with the time it came, since the start.
        fn run_for(&self, millis: i64) -> Vec<(i64, Outcome)> {
            let mut outcomes = Vec::new();
            let mut elapsed = 0;
            for outcome in self.engine.process_due().unwrap() {
                outcomes.push((elapsed, outcome));
            }
            while elapsed < millis {
                elapsed += 250;
                for outcome in self.step(250) {
                    outcomes.push((elapsed, outcome));
                }
            }
            outcomes
        }

        fn ocr_calls(&self) -> usize {
            self.engine.recognizer.calls.get()
        }
    }

    fn only(outcomes: Vec<(i64, Outcome)>) -> Vec<Outcome> {
        outcomes.into_iter().map(|(_, outcome)| outcome).collect()
    }

    fn indexed(path: &str) -> Outcome {
        Outcome::Indexed(PathBuf::from(path))
    }

    fn removed(path: &str) -> Outcome {
        Outcome::Removed(PathBuf::from(path))
    }

    fn moved(from: &str, to: &str) -> Outcome {
        Outcome::Moved {
            from: PathBuf::from(from),
            to: PathBuf::from(to),
        }
    }

    fn skipped(path: &str) -> Outcome {
        Outcome::SkippedCloud(PathBuf::from(path))
    }

    const RENAMED: &str = r"C:\Shots\invoice.png";

    /// A file indexed from `BILL`, reading "electricity invoice".
    fn live_with_bill() -> Live {
        let live = Live::new(
            FakeOcr::new(&["en-US"])
                .reads(BILL, "en-US", 0, "electricity invoice")
                .reads(RENAMED, "en-US", 0, "WRONG fresh read"),
        );
        live.disk.put(BILL, 4000, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        live.run_for(5000);
        assert_eq!(live.ocr_calls(), 1);
        live
    }

    #[test]
    fn a_cloud_only_file_is_skipped_without_reading_its_bytes() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.disk.set_attributes(BILL, ATTR_RECALL_ON_DATA_ACCESS);

        live.engine.file_changed(Path::new(BILL)).unwrap();

        assert_eq!(only(live.run_for(5000)), vec![skipped(BILL)]);
        assert_eq!(live.ocr_calls(), 0);
        assert_eq!(live.disk.hash_count(), 0);
        assert!(live.engine.search("invoice").unwrap().is_empty());
        assert!(live.engine.search("").unwrap().is_empty());
        // Known, so the next startup leaves it alone.
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();
        assert!(live.run_for(5000).is_empty());
        assert_eq!(live.disk.hash_count(), 0);
    }

    #[test]
    fn a_cloud_only_file_that_becomes_local_gets_indexed() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.disk.set_attributes(BILL, ATTR_RECALL_ON_DATA_ACCESS);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        assert_eq!(only(live.run_for(5000)), vec![skipped(BILL)]);

        // OneDrive downloads it: same size and time, attributes change.
        live.disk.set_attributes(BILL, ATTR_ARCHIVE);
        live.engine.file_changed(Path::new(BILL)).unwrap();

        assert_eq!(only(live.run_for(5000)), vec![indexed(BILL)]);
        assert_eq!(paths(&live.engine.search("invoice").unwrap()), vec![BILL]);
        assert_eq!(live.engine.search("").unwrap().len(), 1);
    }

    #[test]
    fn a_cloud_only_file_that_becomes_local_while_off_is_indexed_at_startup() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.disk.set_attributes(BILL, ATTR_RECALL_ON_DATA_ACCESS);
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();
        assert_eq!(only(live.run_for(5000)), vec![skipped(BILL)]);

        live.disk.set_attributes(BILL, ATTR_ARCHIVE);
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();

        assert_eq!(only(live.run_for(5000)), vec![indexed(BILL)]);
    }

    #[test]
    fn a_renamed_file_keeps_its_text_without_a_new_ocr_call() {
        let live = live_with_bill();

        live.disk.rename(BILL, RENAMED);
        live.engine.file_removed(Path::new(BILL)).unwrap();
        live.engine.file_changed(Path::new(RENAMED)).unwrap();

        assert_eq!(only(live.run_for(10_000)), vec![moved(BILL, RENAMED)]);
        assert_eq!(live.ocr_calls(), 1);
        assert_eq!(
            paths(&live.engine.search("electricity").unwrap()),
            vec![RENAMED]
        );
        assert_eq!(
            paths(&live.engine.search("invoice.png").unwrap()),
            vec![RENAMED]
        );
        assert_eq!(
            live.engine.text(Path::new(RENAMED)).unwrap().as_deref(),
            Some("electricity invoice")
        );
        assert_eq!(live.engine.text(Path::new(BILL)).unwrap(), None);
        // When it was taken follows the file, not the rename.
        assert_eq!(
            live.engine.search("electricity").unwrap()[0].captured_at,
            T0
        );
    }

    #[test]
    fn a_rename_is_noticed_even_if_the_new_name_is_seen_first() {
        let live = live_with_bill();

        live.disk.rename(BILL, RENAMED);
        live.engine.file_changed(Path::new(RENAMED)).unwrap();
        live.engine.file_removed(Path::new(BILL)).unwrap();

        assert_eq!(only(live.run_for(10_000)), vec![moved(BILL, RENAMED)]);
        assert_eq!(live.ocr_calls(), 1);
    }

    #[test]
    fn a_file_moved_to_another_watched_folder_keeps_its_text() {
        let live = live_with_bill();
        let elsewhere = r"C:\Moved\Screenshot 2026-11-27 150700.png";

        live.disk.rename(BILL, elsewhere);
        live.engine.file_removed(Path::new(BILL)).unwrap();
        live.engine.file_changed(Path::new(elsewhere)).unwrap();

        assert_eq!(only(live.run_for(10_000)), vec![moved(BILL, elsewhere)]);
        assert_eq!(live.ocr_calls(), 1);
        assert_eq!(
            paths(&live.engine.search("moved").unwrap()),
            vec![elsewhere]
        );
    }

    #[test]
    fn a_file_renamed_while_lakta_was_off_keeps_its_text() {
        let live = live_with_bill();

        live.disk.rename(BILL, RENAMED);
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();

        assert_eq!(only(live.run_for(10_000)), vec![moved(BILL, RENAMED)]);
        assert_eq!(live.ocr_calls(), 1);
        assert_eq!(
            paths(&live.engine.search("electricity").unwrap()),
            vec![RENAMED]
        );
    }

    #[test]
    fn startup_removals_wait_behind_a_long_backlog_so_moves_are_still_found() {
        let live = live_with_bill();
        let renamed = r"C:\Shots\zz renamed.png";
        for i in 0..20 {
            live.disk
                .put(&format!(r"C:\Shots\new{i:02}.png"), 100, T0 + 10);
        }

        live.disk.rename(BILL, renamed);
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();
        let outcomes = only(live.run_for(30_000));

        assert!(outcomes.contains(&moved(BILL, renamed)), "{outcomes:?}");
        assert!(!outcomes.contains(&removed(BILL)), "{outcomes:?}");
        assert_eq!(live.ocr_calls(), 1 + 20, "the rename needed no OCR");
    }

    #[test]
    fn a_startup_removal_never_runs_while_a_file_is_still_waiting_to_be_indexed() {
        let live = live_with_bill();
        live.disk.put(RENAMED, 100, T0 + 10);
        live.disk.delete(BILL);
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();

        // The new file keeps growing for well over the grace delay.
        for size in 0..24 {
            live.disk.put(RENAMED, 100 + size, T0 + 10);
            let got = live.step(250);
            assert!(got.is_empty(), "at size {size}: {got:?}");
        }

        let outcomes = only(live.run_for(10_000));
        assert!(outcomes.contains(&removed(BILL)), "{outcomes:?}");
    }

    #[test]
    fn a_removal_waits_for_the_new_names_readiness_look() {
        let live = live_with_bill();

        live.disk.delete(BILL);
        live.engine.file_removed(Path::new(BILL)).unwrap();

        // Gone, but not yet forgotten: a rename's new name may still show up.
        assert!(live.step(1000).is_empty());
        assert_eq!(live.engine.search("electricity").unwrap().len(), 1);
        assert_eq!(only(live.run_for(10_000)), vec![removed(BILL)]);
    }

    #[test]
    fn a_different_new_file_is_not_mistaken_for_a_move() {
        let live = live_with_bill();

        live.disk.delete(BILL);
        live.disk.put(RENAMED, 4000, T0 + 5);
        live.engine.file_removed(Path::new(BILL)).unwrap();
        live.engine.file_changed(Path::new(RENAMED)).unwrap();

        let outcomes = only(live.run_for(10_000));

        assert!(outcomes.contains(&indexed(RENAMED)), "{outcomes:?}");
        assert!(outcomes.contains(&removed(BILL)), "{outcomes:?}");
        assert_eq!(live.ocr_calls(), 2);
    }

    #[test]
    fn a_copy_is_indexed_and_the_original_stays() {
        let live = live_with_bill();

        live.disk.put(RENAMED, 4000, T0);
        live.disk
            .contents
            .borrow_mut()
            .insert(PathBuf::from(RENAMED), BILL.to_owned());
        live.engine.file_changed(Path::new(RENAMED)).unwrap();

        assert_eq!(only(live.run_for(10_000)), vec![indexed(RENAMED)]);
        assert_eq!(live.engine.search("").unwrap().len(), 2);
    }

    #[test]
    fn reconcile_does_not_hash_files_that_have_not_changed() {
        let live = live_with_bill();
        assert_eq!(live.disk.hash_count(), 1, "hashed once, when indexed");

        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();
        live.run_for(5000);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        live.run_for(5000);

        assert_eq!(live.disk.hash_count(), 1);
    }

    #[test]
    fn a_file_that_appears_gets_indexed_within_a_second() {
        let live =
            Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "Electricity invoice"));
        live.disk.put(BILL, 4000, T0);

        live.engine.file_changed(Path::new(BILL)).unwrap();
        let outcomes = live.run_for(5000);

        assert_eq!(outcomes.len(), 1, "{outcomes:?}");
        assert_eq!(outcomes[0].1, indexed(BILL));
        assert!(outcomes[0].0 <= 1000, "took {} ms", outcomes[0].0);
        let hits = live.engine.search("invoice").unwrap();
        assert_eq!(paths(&hits), vec![BILL]);
        assert_eq!(hits[0].captured_at, T0, "captured_at is the modified time");
    }

    #[test]
    fn next_due_says_how_long_until_the_queue_has_work() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        assert_eq!(live.engine.next_due(), None, "nothing queued");

        live.engine.file_changed(Path::new(BILL)).unwrap();
        let first = live.engine.next_due().unwrap();
        assert!(first <= std::time::Duration::from_secs(1), "{first:?}");

        live.advance(1000);
        assert_eq!(live.engine.next_due(), Some(std::time::Duration::ZERO));

        live.run_for(5000);
        assert_eq!(live.engine.next_due(), None, "all done");
    }

    #[test]
    fn next_due_ignores_work_that_is_paused() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();

        live.engine.pause();

        assert_eq!(live.engine.next_due(), None);
    }

    /// A clock whose wall time the test can set backwards while the
    /// monotonic time only moves forward.
    #[derive(Clone)]
    struct SplitClock {
        wall: Rc<Cell<i64>>,
        mono: Rc<Cell<i64>>,
    }

    impl Clock for SplitClock {
        fn now(&self) -> i64 {
            self.wall.get().div_euclid(1000)
        }

        fn utc_offset(&self) -> i32 {
            CAIRO
        }

        fn now_millis(&self) -> i64 {
            self.wall.get()
        }

        fn monotonic_millis(&self) -> i64 {
            self.mono.get()
        }
    }

    #[test]
    fn a_wall_clock_that_steps_back_does_not_stall_the_queue() {
        let clock = SplitClock {
            wall: Rc::new(Cell::new(NOW * 1000)),
            mono: Rc::new(Cell::new(0)),
        };
        let disk = FakeDisk::default();
        disk.put(BILL, 4000, T0);
        let ocr = FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice");
        let engine = Engine::open_in_memory(ocr, clock.clone())
            .unwrap()
            .with_probe(disk);
        engine.file_changed(Path::new(BILL)).unwrap();

        // The user sets the clock back an hour; real time keeps passing.
        clock.wall.set(clock.wall.get() - 3_600_000);
        let mut outcomes = Vec::new();
        for _ in 0..20 {
            clock.mono.set(clock.mono.get() + 250);
            outcomes.extend(engine.process_due().unwrap());
        }

        assert_eq!(outcomes, vec![indexed(BILL)]);
    }

    #[test]
    fn repeated_events_for_one_file_index_it_once() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);

        for _ in 0..3 {
            live.engine.file_changed(Path::new(BILL)).unwrap();
        }
        live.run_for(5000);

        assert_eq!(live.ocr_calls(), 1);
    }

    #[test]
    fn a_file_still_growing_waits_until_its_size_settles() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 1000, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        assert!(live.engine.process_due().unwrap().is_empty());

        live.disk.put(BILL, 2000, T0);
        assert!(live.step(250).is_empty(), "still growing");
        live.disk.put(BILL, 3000, T0);
        assert!(live.step(250).is_empty(), "still growing");
        assert_eq!(live.ocr_calls(), 0, "never read while the size changes");

        assert_eq!(live.run_for(5000).len(), 1);
        assert_eq!(live.ocr_calls(), 1);
    }

    #[test]
    fn a_write_that_fails_partway_leaves_the_file_to_be_read_again() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        // Break the second search table, so the write fails after the
        // screenshot row and the first search table were written (as if
        // Lakta were stopped between the statements).
        live.engine
            .db
            .execute_batch("DROP TABLE search_words")
            .unwrap();
        live.engine.file_changed(Path::new(BILL)).unwrap();
        let mut failed = false;
        for _ in 0..20 {
            live.advance(250);
            failed |= live.engine.process_due().is_err();
        }
        assert!(failed, "the broken write should surface as an error");

        // Repaired; the next start must not believe the file is indexed.
        live.engine
            .db
            .execute_batch(
                "CREATE VIRTUAL TABLE search_words
                 USING fts5(name, folder, body, app, title, tags, tokenize = 'unicode61')",
            )
            .unwrap();
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();

        assert_eq!(only(live.run_for(5000)), vec![indexed(BILL)]);
        assert_eq!(live.ocr_calls(), 2);
        assert_eq!(paths(&live.engine.search("invoice").unwrap()), vec![BILL]);
    }

    #[test]
    fn a_deleted_folder_takes_its_records_out_of_search() {
        let other = r"C:\Other\z.png";
        let ocr = FakeOcr::new(&["en-US"])
            .reads(BILL, "en-US", 0, "invoice")
            .reads(other, "en-US", 0, "zulu");
        let live = Live::new(ocr);
        for path in [BILL, other] {
            live.disk.put(path, 100, T0);
            live.engine.file_changed(Path::new(path)).unwrap();
        }
        live.run_for(5000);

        // The Screenshots folder was recycled.
        live.disk.delete(BILL);
        live.engine.forget_folder(Path::new(SHOTS)).unwrap();

        assert_eq!(only(live.run_for(5000)), vec![removed(BILL)]);
        assert!(live.engine.search("invoice").unwrap().is_empty());
        assert_eq!(live.engine.search("zulu").unwrap().len(), 1);
    }

    #[test]
    fn forgetting_a_folder_keeps_files_that_still_exist() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 100, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        live.run_for(5000);

        // An unplugged drive's files can't be seen, but they aren't gone.
        live.engine.forget_folder(Path::new(SHOTS)).unwrap();

        assert!(live.run_for(2000).is_empty());
        assert_eq!(live.engine.search("invoice").unwrap().len(), 1);
    }

    #[test]
    fn a_probe_error_is_not_taken_for_a_deletion() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        live.run_for(5000);

        // The file exists, but Windows won't say (a long path, a sharing
        // violation, a flaky network drive): that's not "deleted".
        live.disk.make_unreadable(BILL);
        live.engine.file_removed(Path::new(BILL)).unwrap();
        live.engine.file_changed(Path::new(BILL)).unwrap();
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();

        assert!(live.run_for(5000).is_empty());
        assert_eq!(live.engine.search("invoice").unwrap().len(), 1);
    }

    #[test]
    fn a_file_that_comes_back_before_its_removal_runs_stays_indexed() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        live.run_for(5000);

        // Deleted and recreated (an editor's save) within one drain.
        live.disk.delete(BILL);
        live.engine.file_removed(Path::new(BILL)).unwrap();
        live.disk.put(BILL, 4000, T0);

        assert!(live.run_for(5000).is_empty(), "removal must re-check");
        assert_eq!(live.engine.search("invoice").unwrap().len(), 1);
    }

    #[test]
    fn a_change_event_cancels_a_pending_removal() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        live.run_for(5000);

        live.disk.delete(BILL);
        live.engine.file_removed(Path::new(BILL)).unwrap();
        live.disk.put(BILL, 4000, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();

        assert!(live.run_for(5000).is_empty());
        assert_eq!(live.engine.search("invoice").unwrap().len(), 1);
    }

    #[test]
    fn a_long_backlog_wait_does_not_count_toward_giving_up() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 1000, T0);
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();

        // The startup backlog took over a minute to get to this file.
        live.advance(90_000);
        assert!(live.engine.process_due().unwrap().is_empty(), "first look");
        live.disk.put(BILL, 2000, T0 + 1);
        assert!(live.step(250).is_empty(), "changed once: not a failure");

        assert_eq!(only(live.run_for(2000)), vec![indexed(BILL)]);
    }

    #[test]
    fn a_slow_write_is_read_soon_after_it_stops_growing() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 1000, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        live.engine.process_due().unwrap();

        // Two seconds of growing: a look every 250 ms sees a new size.
        for i in 1..=8 {
            live.disk.put(BILL, 1000 + i * 500, T0);
            assert!(live.step(250).is_empty(), "still growing at step {i}");
        }
        assert_eq!(live.ocr_calls(), 0);

        // The writer closes the file. It must not wait out a long backoff.
        let outcomes = live.run_for(2000);
        assert_eq!(outcomes.len(), 1, "{outcomes:?}");
        assert_eq!(outcomes[0].1, indexed(BILL));
        assert!(
            outcomes[0].0 <= 500,
            "took {} ms after it stopped",
            outcomes[0].0
        );
    }

    #[test]
    fn a_file_that_never_stops_changing_fails_only_after_a_long_while() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 1000, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();

        let mut failed_after = None;
        for i in 1..=400_i64 {
            live.disk.put(BILL, 1000 + i as u64, T0);
            let outcomes = live.step(250);
            if let [Outcome::Failed { path, .. }] = outcomes.as_slice() {
                assert_eq!(path, Path::new(BILL));
                failed_after = Some(i * 250);
                break;
            }
            assert!(outcomes.is_empty(), "{outcomes:?}");
        }

        let failed_after = failed_after.expect("never marked failed");
        assert!(failed_after >= 60_000, "gave up after {failed_after} ms");
        assert!(failed_after <= 62_000, "gave up after {failed_after} ms");
        assert_eq!(live.ocr_calls(), 0, "never read while changing");
        assert!(live.engine.search("").unwrap().is_empty());
    }

    #[test]
    fn a_file_that_cannot_be_read_yet_is_retried_then_indexed() {
        let ocr = FakeOcr::new(&["en-US"])
            .reads(BILL, "en-US", 0, "invoice")
            .fails_times(BILL, 2);
        let live = Live::new(ocr);
        live.disk.put(BILL, 4000, T0);

        live.engine.file_changed(Path::new(BILL)).unwrap();
        let outcomes = only(live.run_for(30_000));

        assert_eq!(outcomes, vec![indexed(BILL)]);
        assert_eq!(live.ocr_calls(), 3);
        assert_eq!(paths(&live.engine.search("invoice").unwrap()), vec![BILL]);
    }

    #[test]
    fn a_file_that_keeps_failing_is_marked_failed_and_retried_on_reconcile() {
        let ocr = FakeOcr::new(&["en-US"])
            .reads(BILL, "en-US", 0, "invoice")
            .fails_times(BILL, 6);
        let live = Live::new(ocr);
        live.disk.put(BILL, 4000, T0);

        live.engine.file_changed(Path::new(BILL)).unwrap();
        let outcomes = only(live.run_for(60_000));

        assert!(
            matches!(outcomes.as_slice(), [Outcome::Failed { path, .. }] if path == Path::new(BILL)),
            "{outcomes:?}"
        );
        assert_eq!(live.ocr_calls(), 6, "gives up after six attempts");
        assert!(live.engine.search("invoice").unwrap().is_empty());
        assert!(live.engine.search("").unwrap().is_empty(), "not listed");

        // No more attempts on their own...
        assert!(live.run_for(60_000).is_empty());
        assert_eq!(live.ocr_calls(), 6);
        // ...but the next start tries again.
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();
        assert_eq!(only(live.run_for(5000)), vec![indexed(BILL)]);
        assert_eq!(paths(&live.engine.search("invoice").unwrap()), vec![BILL]);
    }

    #[test]
    fn a_deleted_file_disappears_from_search() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        live.run_for(5000);
        assert_eq!(live.engine.search("invoice").unwrap().len(), 1);

        live.disk.delete(BILL);
        live.engine.file_removed(Path::new(BILL)).unwrap();

        assert_eq!(only(live.run_for(5000)), vec![removed(BILL)]);
        assert!(live.engine.search("invoice").unwrap().is_empty());
        assert_eq!(live.engine.text(Path::new(BILL)).unwrap(), None);
    }

    #[test]
    fn a_change_event_for_a_file_that_is_gone_removes_it() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        live.run_for(5000);

        live.disk.delete(BILL);
        live.engine.file_changed(Path::new(BILL)).unwrap();

        assert_eq!(only(live.run_for(5000)), vec![removed(BILL)]);
    }

    #[test]
    fn a_removal_event_for_a_file_that_still_exists_changes_nothing() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        live.run_for(5000);

        live.engine.file_removed(Path::new(BILL)).unwrap();

        assert!(live.run_for(5000).is_empty());
        assert_eq!(live.engine.search("invoice").unwrap().len(), 1);
    }

    #[test]
    fn a_file_deleted_before_it_was_read_is_never_indexed() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();

        live.disk.delete(BILL);
        live.engine.file_removed(Path::new(BILL)).unwrap();

        assert!(live.run_for(5000).is_empty());
        assert_eq!(live.ocr_calls(), 0);
    }

    #[test]
    fn reconcile_catches_files_added_changed_and_removed_while_off() {
        let ocr = FakeOcr::new(&["en-US"])
            .reads(r"C:\Shots\a.png", "en-US", 0, "alpha")
            .reads(r"C:\Shots\b.png", "en-US", 0, "bravo")
            .reads(r"C:\Shots\d.png", "en-US", 0, "delta")
            .reads(r"C:\Shots\e.png", "en-US", 0, "echo");
        let live = Live::new(ocr);
        for name in ["a", "d", "e"] {
            let path = format!(r"C:\Shots\{name}.png");
            live.disk.put(&path, 100, T0);
            live.engine.file_changed(Path::new(&path)).unwrap();
        }
        live.run_for(5000);
        assert_eq!(live.ocr_calls(), 3);

        // While Lakta was off: a was deleted, b appeared, d was edited.
        live.disk.delete(r"C:\Shots\a.png");
        live.disk.put(r"C:\Shots\b.png", 100, T0 + 60);
        live.disk.put(r"C:\Shots\d.png", 100, T0 + 120);
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();
        let mut outcomes = only(live.run_for(5000));
        outcomes.sort_by_key(|outcome| format!("{outcome:?}"));

        assert_eq!(
            outcomes,
            vec![
                indexed(r"C:\Shots\b.png"),
                indexed(r"C:\Shots\d.png"),
                removed(r"C:\Shots\a.png"),
            ]
        );
        assert_eq!(live.ocr_calls(), 5, "the untouched file is not read again");
        assert!(live.engine.search("alpha").unwrap().is_empty());
        assert_eq!(live.engine.search("bravo").unwrap().len(), 1);
        assert_eq!(live.engine.search("echo").unwrap().len(), 1);
    }

    #[test]
    fn reconcile_only_touches_the_folders_it_is_given() {
        let other = r"C:\Other\z.png";
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(other, "en-US", 0, "zulu"));
        live.disk.put(other, 100, T0);
        live.engine.file_changed(Path::new(other)).unwrap();
        live.run_for(5000);

        live.disk.delete(other);
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();

        assert!(live.run_for(5000).is_empty());
        assert_eq!(live.engine.search("zulu").unwrap().len(), 1);
    }

    #[test]
    fn a_folder_that_cannot_be_listed_keeps_its_records() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        live.run_for(5000);

        // An unplugged drive looks like an empty folder, not a deletion.
        live.disk.delete(BILL);
        live.disk.make_unlistable(SHOTS);
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();

        assert!(live.run_for(5000).is_empty());
        assert_eq!(live.engine.search("invoice").unwrap().len(), 1);
    }

    #[test]
    fn non_image_files_are_ignored() {
        let live = Live::new(FakeOcr::new(&["en-US"]));
        live.disk.put(r"C:\Shots\notes.txt", 100, T0);
        live.disk.put(r"C:\Shots\clip.mp4", 100, T0);

        live.engine
            .file_changed(Path::new(r"C:\Shots\notes.txt"))
            .unwrap();
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();

        assert!(live.run_for(5000).is_empty());
        assert_eq!(live.ocr_calls(), 0);
        assert!(live.engine.search("").unwrap().is_empty());
    }

    #[test]
    fn an_attribute_only_change_triggers_no_ocr() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        live.run_for(5000);
        assert_eq!(live.ocr_calls(), 1);

        // OneDrive pins the file: same bytes, same times, new attributes.
        live.disk.set_attributes(BILL, ATTR_ARCHIVE | ATTR_PINNED);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();

        assert!(live.run_for(5000).is_empty());
        assert_eq!(live.ocr_calls(), 1);
    }

    #[test]
    fn a_same_size_rewrite_within_the_same_second_is_read_again() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put_ms(BILL, 4000, T0 * 1000 + 100);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        live.run_for(5000);

        live.disk.put_ms(BILL, 4000, T0 * 1000 + 700);
        live.engine.file_changed(Path::new(BILL)).unwrap();

        assert_eq!(only(live.run_for(5000)), vec![indexed(BILL)]);
        assert_eq!(live.ocr_calls(), 2);
        let hits = live.engine.search("invoice").unwrap();
        assert_eq!(hits[0].captured_at, T0, "captured_at stays in seconds");
    }

    #[test]
    fn a_changed_file_is_read_again() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        live.run_for(5000);

        live.disk.put(BILL, 5000, T0 + 30);
        live.engine.file_changed(Path::new(BILL)).unwrap();

        assert_eq!(only(live.run_for(5000)), vec![indexed(BILL)]);
        assert_eq!(live.ocr_calls(), 2);
        assert_eq!(live.engine.search("invoice").unwrap().len(), 1);
    }

    #[test]
    fn cloud_only_files_are_never_read() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.disk.set_attributes(BILL, ATTR_RECALL_ON_DATA_ACCESS);

        live.engine.file_changed(Path::new(BILL)).unwrap();
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();

        assert_eq!(only(live.run_for(5000)), vec![skipped(BILL)]);
        assert_eq!(live.ocr_calls(), 0);
    }

    #[test]
    fn a_file_that_turns_cloud_only_while_waiting_is_not_read() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();

        live.disk.set_attributes(BILL, ATTR_RECALL_ON_DATA_ACCESS);

        assert_eq!(only(live.run_for(5000)), vec![skipped(BILL)]);
        assert_eq!(live.ocr_calls(), 0);
    }

    #[test]
    fn a_file_indexed_by_index_file_is_up_to_date_for_reconcile() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.engine.index_file(Path::new(BILL), T0).unwrap();

        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();

        assert!(live.run_for(5000).is_empty());
        assert_eq!(live.ocr_calls(), 1);
    }

    #[test]
    fn new_screenshots_go_ahead_of_the_startup_backlog() {
        let live = Live::new(FakeOcr::new(&["en-US"]));
        for i in 0..5 {
            live.disk.put(&format!(r"C:\Shots\old{i}.png"), 100, T0);
        }
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();
        live.disk.put(r"C:\Shots\fresh.png", 100, T0 + 10);
        live.engine
            .file_changed(Path::new(r"C:\Shots\fresh.png"))
            .unwrap();

        let outcomes = only(live.run_for(10_000));

        assert_eq!(outcomes.len(), 6);
        assert_eq!(outcomes[0], indexed(r"C:\Shots\fresh.png"));
    }

    // ---- Handing out jobs: OCR runs elsewhere, the engine only decides.

    impl Live {
        /// Asks for up to `n` jobs, one per 250 ms tick, without finishing
        /// any: like workers that are all busy.
        fn take_jobs(&self, n: usize, within_ms: i64) -> Vec<Job> {
            let mut jobs = Vec::new();
            for _ in 0..=(within_ms / 250) {
                if let Some(job) = self.engine.next_job().unwrap().job {
                    jobs.push(job);
                }
                if jobs.len() == n {
                    break;
                }
                self.advance(250);
            }
            jobs
        }

        /// What a worker does with a job: run OCR, hand the result back.
        fn finish(&self, job: Job) -> Vec<Outcome> {
            let result = job.run(&self.engine.recognizer);
            self.engine.complete_job(result).unwrap()
        }
    }

    fn job_paths(jobs: &[Job]) -> Vec<&Path> {
        jobs.iter().map(|job| job.path.as_path()).collect()
    }

    #[test]
    fn the_backlog_is_handed_out_newest_first() {
        let live = Live::new(FakeOcr::new(&["en-US"]));
        live.disk.put(r"C:\Shots\a old.png", 100, T0);
        live.disk.put(r"C:\Shots\b newest.png", 100, T0 + 200);
        live.disk.put(r"C:\Shots\c middle.png", 100, T0 + 100);
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();

        let jobs = live.take_jobs(3, 5000);

        assert_eq!(
            job_paths(&jobs),
            [
                Path::new(r"C:\Shots\b newest.png"),
                Path::new(r"C:\Shots\c middle.png"),
                Path::new(r"C:\Shots\a old.png")
            ]
        );
    }

    #[test]
    fn a_new_file_is_the_next_job_even_with_all_workers_busy_and_a_big_backlog() {
        let live = Live::new(FakeOcr::new(&["en-US"]));
        for i in 0..30 {
            live.disk.put(&format!(r"C:\Shots\old{i:02}.png"), 100, T0);
        }
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();
        let busy = live.take_jobs(2, 5000);
        assert_eq!(busy.len(), 2);

        // Both workers are occupied when the new screenshot lands.
        live.disk.put(r"C:\Shots\fresh.png", 100, T0 + 10);
        live.engine
            .file_changed(Path::new(r"C:\Shots\fresh.png"))
            .unwrap();
        let next = live.take_jobs(3, 5000);

        // Its two looks (250 ms apart) are all it waits for: only one
        // backlog job can slip in before it.
        let fresh = Path::new(r"C:\Shots\fresh.png");
        assert!(
            job_paths(&next).iter().position(|p| *p == fresh) <= Some(1),
            "{:?}",
            job_paths(&next)
        );
    }

    #[test]
    fn the_progress_line_groups_thousands() {
        let status = Status {
            backlog_done: 1234,
            backlog_total: 5857,
            ..Status::default()
        };
        assert_eq!(status.backlog_line(), "backlog: 1,234 / 5,857");
        assert_eq!(Status::default().backlog_line(), "backlog: 0 / 0");
    }

    #[test]
    fn the_progress_counts_follow_the_backlog() {
        let live = Live::new(FakeOcr::new(&["en-US"]));
        for i in 0..3 {
            live.disk.put(&format!(r"C:\Shots\old{i}.png"), 100, T0 + i);
        }
        assert_eq!(live.engine.status(), Status::default());
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();
        assert_eq!(live.engine.status().backlog_total, 3);
        assert_eq!(live.engine.status().backlog_done, 0);

        let mut jobs = live.take_jobs(2, 5000);
        let status = live.engine.status();
        assert_eq!((status.backlog_done, status.in_flight), (0, 2));

        live.finish(jobs.remove(0));
        let status = live.engine.status();
        assert_eq!(
            (status.backlog_done, status.backlog_total, status.in_flight),
            (1, 3, 1)
        );

        // A live file is counted apart from the backlog.
        live.disk.put(r"C:\Shots\fresh.png", 100, T0 + 10);
        live.engine
            .file_changed(Path::new(r"C:\Shots\fresh.png"))
            .unwrap();
        assert_eq!(live.engine.status().live_pending, 1);
        assert_eq!(live.engine.status().backlog_total, 3);

        live.finish(jobs.remove(0));
        for job in live.take_jobs(2, 5000) {
            live.finish(job);
        }
        let status = live.engine.status();
        assert_eq!(
            (
                status.backlog_done,
                status.backlog_total,
                status.live_pending
            ),
            (3, 3, 0)
        );
        assert_eq!(status.in_flight, 0);
    }

    #[test]
    fn nothing_is_handed_out_while_paused_and_work_continues_after_resume() {
        let live = Live::new(FakeOcr::new(&["en-US"]));
        for i in 0..3 {
            live.disk.put(&format!(r"C:\Shots\old{i}.png"), 100, T0 + i);
        }
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();
        let first = live.take_jobs(1, 5000);
        assert_eq!(first.len(), 1);

        live.engine.pause();
        assert!(live.engine.status().paused);
        assert!(live.take_jobs(1, 10_000).is_empty());
        // A job already out may finish, and its result is kept.
        let outcomes = live.finish(first.into_iter().next().unwrap());
        assert_eq!(outcomes.len(), 1);
        assert!(live.take_jobs(1, 10_000).is_empty());
        assert_eq!(live.ocr_calls(), 1, "only the job handed out before");

        live.engine.resume();
        assert!(!live.engine.status().paused);
        let jobs = live.take_jobs(2, 5000);
        assert_eq!(jobs.len(), 2);
    }

    #[test]
    fn a_file_changed_while_its_job_was_out_is_queued_again_not_stored_stale() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        let job = live.take_jobs(1, 5000).remove(0);

        // Same size, later modified time; then a different size.
        live.disk.put(BILL, 4000, T0 + 5);
        assert!(live.finish(job).is_empty());
        assert!(live.engine.search("invoice").unwrap().is_empty());

        let job = live.take_jobs(1, 5000).remove(0);
        live.disk.put(BILL, 4001, T0 + 5);
        assert!(live.finish(job).is_empty());
        assert!(live.engine.search("invoice").unwrap().is_empty());

        let job = live.take_jobs(1, 5000).remove(0);
        assert_eq!(live.finish(job), vec![indexed(BILL)]);
        assert_eq!(paths(&live.engine.search("invoice").unwrap()), vec![BILL]);
    }

    #[test]
    fn a_probe_error_is_retried_then_reported() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.disk.make_unreadable(BILL);

        live.engine.file_changed(Path::new(BILL)).unwrap();
        let outcomes = only(live.run_for(60_000));

        assert!(
            matches!(outcomes.as_slice(), [Outcome::Failed { path, .. }] if path == Path::new(BILL)),
            "{outcomes:?}"
        );
        assert_eq!(live.ocr_calls(), 0);
    }

    #[test]
    fn a_probe_error_that_clears_up_is_indexed() {
        let live = Live::new(FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice"));
        live.disk.put(BILL, 4000, T0);
        live.disk.make_unreadable(BILL);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        assert!(live.run_for(1000).is_empty());

        live.disk.make_readable(BILL);

        assert_eq!(only(live.run_for(5000)), vec![indexed(BILL)]);
    }

    #[test]
    fn a_live_removal_runs_after_its_grace_delay_despite_a_backlog() {
        let live = live_with_bill();
        for i in 0..40 {
            live.disk
                .put(&format!(r"C:\Shots\new{i:02}.png"), 100, T0 + 10);
        }
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();
        live.disk.delete(BILL);
        live.engine.file_removed(Path::new(BILL)).unwrap();

        let outcomes = live.run_for(4000);

        let removal = outcomes
            .iter()
            .position(|(_, outcome)| *outcome == removed(BILL))
            .expect("removed");
        let indexed_before = outcomes[..removal]
            .iter()
            .filter(|(_, outcome)| matches!(outcome, Outcome::Indexed(_)))
            .count();
        assert!(outcomes[removal].0 >= 3000, "after the grace delay");
        assert!(indexed_before < 40, "the backlog was not finished first");
    }

    #[test]
    fn a_pool_of_workers_indexes_the_backlog_through_pump() {
        let live = Live::new(FakeOcr::new(&["en-US"]));
        for i in 0..20 {
            live.disk
                .put(&format!(r"C:\Shots\old{i:02}.png"), 100, T0 + i);
        }
        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();
        let pool = crate::pool::WorkerPool::start(3, || Ok(FakeOcr::new(&["en-US"]))).unwrap();

        let mut indexed_files = 0;
        for _ in 0..400 {
            live.advance(250);
            let outcomes =
                crate::pool::pump(&live.engine, &pool, std::time::Duration::from_millis(5))
                    .unwrap();
            indexed_files += outcomes
                .iter()
                .filter(|outcome| matches!(outcome, Outcome::Indexed(_)))
                .count();
            assert!(live.engine.status().in_flight <= 3);
            if live.engine.status().backlog_done == 20 {
                break;
            }
        }

        assert_eq!(indexed_files, 20);
        assert_eq!(live.engine.status().backlog_total, 20);
    }

    // ---- The read-only searcher and word marks.

    /// A file-backed index with a writer, plus a searcher on its own connection.
    fn writer_and_searcher(ocr: FakeOcr, dir: &TempDir) -> (Engine<FakeOcr>, Searcher) {
        let db = dir.join("lakta.db");
        let engine = Engine::open(&db, ocr, fixed_clock()).unwrap();
        let searcher = Searcher::open(&db, fixed_clock()).unwrap();
        (engine, searcher)
    }

    #[test]
    fn a_searcher_sees_what_the_writer_indexes_afterwards() {
        let dir = TempDir::new("lakta-searcher");
        let ocr = FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "Electricity invoice");
        let (engine, searcher) = writer_and_searcher(ocr, &dir);
        assert!(searcher.search("invoice").unwrap().is_empty());

        engine.index_file(Path::new(BILL), NOW).unwrap();

        let hits = searcher.search("invoice").unwrap();
        assert_eq!(paths(&hits), vec![BILL]);
        assert_eq!(paths(&engine.search("invoice").unwrap()), vec![BILL]);
    }

    #[test]
    fn a_searcher_can_move_between_threads() {
        // The app keeps it in Tauri state, which needs `Send`.
        fn assert_send<T: Send>() {}
        assert_send::<Searcher>();
    }

    #[test]
    fn a_searcher_on_a_missing_index_fails_without_creating_one() {
        let dir = TempDir::new("lakta-searcher-missing");
        let db = dir.join("lakta.db");

        assert!(Searcher::open(&db, fixed_clock()).is_err());
        assert!(!db.exists());
    }

    #[test]
    fn a_hit_carries_its_id_and_image_size() {
        let dir = TempDir::new("lakta-searcher-hit");
        let ocr = FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice");
        let (engine, searcher) = writer_and_searcher(ocr, &dir);
        engine.index_file(Path::new(BILL), NOW).unwrap();

        let hit = &searcher.search("invoice").unwrap()[0];

        assert_eq!((hit.width, hit.height), (1920, 1080));
        let shot = searcher.screenshot(hit.id).unwrap().unwrap();
        assert_eq!(shot.path, PathBuf::from(BILL));
        assert_eq!((shot.width, shot.height), (1920, 1080));
        assert!(searcher.screenshot(hit.id + 1000).unwrap().is_none());
    }

    #[test]
    fn only_the_first_forty_hits_come_with_marks() {
        let screenshots: Vec<(String, &str, i64)> = (0..45)
            .map(|i| (format!(r"C:\s\i{i}.png"), "invoice", NOW - i64::from(i)))
            .collect();
        let refs: Vec<(&str, &str, i64)> = screenshots
            .iter()
            .map(|(path, text, at)| (path.as_str(), *text, *at))
            .collect();
        let engine = engine_with(&refs);

        let hits = engine.search("invoice").unwrap();

        assert_eq!(hits.len(), 45);
        assert!(hits[..40].iter().all(|hit| hit.marks.is_some()));
        assert!(hits[40..].iter().all(|hit| hit.marks.is_none()));
        let later: Vec<i64> = hits[40..].iter().map(|hit| hit.id).collect();
        let rest = engine.marks("invoice", &later).unwrap();
        assert_eq!(rest.len(), 5);
        assert!(rest.iter().all(|(_, marks)| marks.len() == 1));
    }

    #[test]
    fn recent_lists_indexed_screenshots_newest_first_with_empty_marks() {
        let dir = TempDir::new("lakta-searcher-recent");
        let ocr = FakeOcr::new(&["en-US"])
            .reads(BILL, "en-US", 0, "invoice")
            .reads(CHAT, "en-US", 0, "hello");
        let (engine, searcher) = writer_and_searcher(ocr, &dir);
        engine.index_file(Path::new(CHAT), NOW - HOUR).unwrap();
        engine.index_file(Path::new(BILL), NOW).unwrap();

        let all = searcher.recent(10).unwrap();
        assert_eq!(paths(&all), vec![BILL, CHAT]);
        assert!(all.iter().all(|hit| hit.marks == Some(Vec::new())));
        assert_eq!(searcher.recent(1).unwrap().len(), 1);
    }

    /// The marks of the one screenshot in `engine` for `query`.
    fn marks_of(engine: &Engine<FakeOcr>, query: &str) -> Vec<[f32; 4]> {
        let hit = &engine.search("").unwrap()[0];
        engine.marks(query, &[hit.id]).unwrap().remove(0).1
    }

    fn near(actual: &[[f32; 4]], expected: &[[f32; 4]]) {
        assert_eq!(actual.len(), expected.len(), "{actual:?}");
        for (a, e) in actual.iter().zip(expected) {
            for i in 0..4 {
                assert!((a[i] - e[i]).abs() < 1e-4, "{actual:?} vs {expected:?}");
            }
        }
    }

    #[test]
    fn marks_are_the_matched_word_boxes_as_fractions_of_the_image() {
        let engine = engine_with(&[(r"C:\s\a.png", "total invoice due\nsecond line", NOW)]);

        // Word 2 of row 0: x = 120, y = 0, 100 x 30 in a 1920 x 1080 image.
        near(
            &marks_of(&engine, "invoice"),
            &[[120.0 / 1920.0, 0.0, 100.0 / 1920.0, 30.0 / 1080.0]],
        );
        near(
            &marks_of(&engine, "line"),
            &[[120.0 / 1920.0, 40.0 / 1080.0, 100.0 / 1920.0, 30.0 / 1080.0]],
        );
        assert_eq!(marks_of(&engine, "total due").len(), 2);
    }

    #[test]
    fn marks_follow_the_boundary_rules_of_snippet_highlights() {
        let engine = engine_with(&[(
            r"C:\s\a.png",
            "display PlayStation ship script ip INV4512 الفاتورة",
            NOW,
        )]);

        assert_eq!(marks_of(&engine, "play").len(), 1, "word start only");
        assert_eq!(marks_of(&engine, "ip").len(), 1, "short terms: whole words");
        assert_eq!(marks_of(&engine, "4512").len(), 1, "digits anywhere");
        assert_eq!(marks_of(&engine, "فاتورة").len(), 1, "Arabic anywhere");
    }

    #[test]
    fn a_word_with_punctuation_is_marked_for_a_term_inside_it() {
        let engine = engine_with(&[(r"C:\s\a.png", "see invoice: send_invoice(order:", NOW)]);

        assert_eq!(marks_of(&engine, "invoice").len(), 2);
        assert_eq!(marks_of(&engine, "order").len(), 1);
    }

    #[test]
    fn a_match_outside_the_text_has_no_marks() {
        let engine = engine_with(&[(r"C:\s\invoice.png", "hello", NOW)]);

        assert!(marks_of(&engine, "invoice").is_empty(), "name match only");
        assert!(marks_of(&engine, "today").is_empty(), "date only");
        assert!(marks_of(&engine, "").is_empty());
    }

    /// Timing on a generated index; run with
    /// `cargo test -p lakta-core search_timing -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn search_timing() {
        let vocabulary = [
            "display",
            "playlist",
            "player",
            "replay",
            "displayed",
            "settings",
            "invoice",
            "payment",
            "screen",
            "window",
            "button",
            "message",
            "account",
            "network",
            "update",
            "download",
            "battery",
            "camera",
            "gallery",
            "profile",
            "search",
            "history",
        ];
        let mut rng = fastrand::Rng::with_seed(7);
        let mut ocr = FakeOcr::new(&["en-US"]);
        let paths: Vec<String> = (0..4000).map(|i| format!(r"C:\s\shot{i}.png")).collect();
        for path in &paths {
            let line: Vec<&str> = (0..30)
                .map(|_| vocabulary[rng.usize(..vocabulary.len())])
                .collect();
            ocr = ocr.reads(path, "en-US", 0, &line.join(" "));
        }
        let engine = Engine::open_in_memory(ocr, fixed_clock()).unwrap();
        for (i, path) in paths.iter().enumerate() {
            engine.index_file(Path::new(path), NOW - i as i64).unwrap();
        }
        for query in ["play", "disp", "inv pay", "settings"] {
            let started = std::time::Instant::now();
            let hits = engine.search(query).unwrap();
            println!(
                "search {query:?}: {} hits in {:?}",
                hits.len(),
                started.elapsed()
            );
        }
    }

    #[test]
    fn the_index_survives_reopening() {
        let dir = TempDir::new("lakta-engine");
        let db = dir.join("lakta.db");
        let ocr = || FakeOcr::new(&["en-US"]).reads(BILL, "en-US", 0, "invoice");

        Engine::open(&db, ocr(), fixed_clock())
            .unwrap()
            .index_file(Path::new(BILL), NOW)
            .unwrap();
        let reopened = Engine::open(&db, ocr(), fixed_clock()).unwrap();

        assert_eq!(paths(&reopened.search("invoice").unwrap()), vec![BILL]);
    }

    // ---- the app clue ----

    /// When the fake clock starts, in Unix milliseconds.
    const BASE: i64 = NOW * 1000;
    const SNIP: &str = r"C:\Shots\Screenshot 2026-11-28 150000.png";

    fn win(at: i64, exe: &str, app: &str, title: &str) -> WindowEvent {
        WindowEvent {
            at,
            exe: exe.to_owned(),
            app: app.to_owned(),
            title: title.to_owned(),
            class: "Chrome_WidgetWin_1".to_owned(),
            pid: 1,
            fullscreen: false,
        }
    }

    /// A screenshot file created at `created_ms` shows up and is indexed.
    fn snip_at(live: &Live, path: &str, created_ms: i64) {
        live.disk.put_ms(path, 4000, created_ms);
        live.engine.file_changed(Path::new(path)).unwrap();
        live.run_for(5000);
    }

    fn only_hit(live: &Live, query: &str) -> Hit {
        let mut hits = live.engine.search(query).unwrap();
        assert_eq!(hits.len(), 1, "search {query:?}");
        hits.remove(0)
    }

    fn live_blank() -> Live {
        Live::new(FakeOcr::new(&["en-US"]))
    }

    #[test]
    fn switching_away_while_the_snip_is_saved_keeps_the_snipped_window() {
        // Win+Shift+S brings its overlay up first. Snipping Tool saves the
        // file about 140 ms after the snip, and a fast Alt+Tab can come
        // before that (seen live).
        let live = live_blank();
        let edge = |at| win(at, "msedge.exe", "Microsoft Edge", "Ocelot clue page");
        live.engine.window_changed(edge(BASE - 5000));
        live.engine
            .window_changed(win(BASE - 3000, "ScreenClippingHost.exe", "", "Snip"));
        live.engine.window_changed(edge(BASE - 200));
        live.engine
            .window_changed(win(BASE - 100, "explorer.exe", "File Explorer", "Pangolin"));

        snip_at(&live, SNIP, BASE);

        assert_eq!(
            only_hit(&live, "ocelot").app.as_deref(),
            Some("Microsoft Edge")
        );
        assert!(live.engine.search("pangolin").unwrap().is_empty());
    }

    #[test]
    fn an_old_snip_overlay_does_not_decide_a_later_screenshot() {
        // A snip cancelled two minutes ago says nothing about a Game Bar
        // capture now.
        let live = live_blank();
        live.engine.window_changed(win(
            BASE - 200_000,
            "msedge.exe",
            "Microsoft Edge",
            "Old page",
        ));
        live.engine
            .window_changed(win(BASE - 120_000, "ScreenClippingHost.exe", "", "Snip"));
        live.engine
            .window_changed(win(BASE - 1000, "game.exe", "Arena", "Arena"));

        snip_at(&live, SNIP, BASE);

        assert_eq!(only_hit(&live, "arena").app.as_deref(), Some("Arena"));
    }

    #[test]
    fn a_window_whose_app_is_unknown_still_replaces_the_previous_app() {
        // Windows refuses even the limited exe query for a few protected
        // processes. The window is still the one in front, so a screenshot
        // of it must not get the app that was in front before.
        let live = live_blank();
        live.engine
            .window_changed(win(BASE - 5000, "chrome.exe", "Google Chrome", "Mail"));
        live.engine
            .window_changed(win(BASE - 1000, "", "", "Protected settings"));

        snip_at(&live, SNIP, BASE);

        let hit = only_hit(&live, "protected");
        assert_eq!(hit.app, None);
        assert_eq!(hit.title.as_deref(), Some("Protected settings"));
        assert!(live.engine.search("chrome").unwrap().is_empty());
    }

    #[test]
    fn a_new_screenshot_is_found_by_its_app_and_its_window_title() {
        let live = live_blank();
        live.engine.window_changed(win(
            BASE - 5000,
            "chrome.exe",
            "Google Chrome",
            "Aces compilation - YouTube",
        ));

        snip_at(&live, SNIP, BASE);

        for query in ["chrome", "google", "compilation", "aces youtube"] {
            assert_eq!(paths(&live.engine.search(query).unwrap()), vec![SNIP]);
        }
        let hit = only_hit(&live, "compilation");
        assert_eq!(hit.app.as_deref(), Some("Google Chrome"));
        assert_eq!(hit.title.as_deref(), Some("Aces compilation - YouTube"));
        assert_eq!(hit.title_highlights, vec![(5, 16)]);
    }

    #[test]
    fn the_exe_name_is_searchable_too() {
        let live = live_blank();
        live.engine.window_changed(win(
            BASE - 5000,
            "VALORANT-Win64-Shipping.exe",
            "Riot Client",
            "",
        ));

        snip_at(&live, SNIP, BASE);

        let hit = only_hit(&live, "valorant");
        assert_eq!(hit.app.as_deref(), Some("Riot Client"));
        assert_eq!(hit.title, None);
        assert_eq!(paths(&live.engine.search("riot").unwrap()), vec![SNIP]);
    }

    #[test]
    fn alt_tabbing_right_after_the_snip_does_not_change_the_clue() {
        let live = live_blank();
        live.engine
            .window_changed(win(BASE - 5000, "game.exe", "Game A", ""));
        live.engine
            .window_changed(win(BASE + 100, "chat.exe", "Chat B", ""));

        snip_at(&live, SNIP, BASE);

        assert_eq!(paths(&live.engine.search("game").unwrap()), vec![SNIP]);
        assert!(live.engine.search("chat").unwrap().is_empty());
    }

    #[test]
    fn a_tab_switch_just_before_the_snip_gives_the_new_title() {
        let live = live_blank();
        live.engine
            .window_changed(win(BASE - 9000, "chrome.exe", "Google Chrome", "Tab one"));
        live.engine
            .window_changed(win(BASE - 300, "chrome.exe", "Google Chrome", "Tab two"));

        snip_at(&live, SNIP, BASE);

        assert_eq!(only_hit(&live, "chrome").title.as_deref(), Some("Tab two"));
        assert!(live.engine.search("one").unwrap().is_empty());
    }

    #[test]
    fn the_title_as_it_was_at_the_snip_is_kept_not_the_later_one() {
        let live = live_blank();
        live.engine
            .window_changed(win(BASE - 9000, "chrome.exe", "Google Chrome", "Tab one"));
        live.engine
            .window_changed(win(BASE + 200, "chrome.exe", "Google Chrome", "Tab two"));

        snip_at(&live, SNIP, BASE);

        assert_eq!(only_hit(&live, "chrome").title.as_deref(), Some("Tab one"));
    }

    #[test]
    fn the_snipping_overlay_appearing_just_before_the_file_is_ignored() {
        let live = live_blank();
        live.engine
            .window_changed(win(BASE - 5000, "game.exe", "Game A", "Round 3"));
        for (exe, class) in [
            ("SnippingTool.exe", "Windows.UI.Core.CoreWindow"),
            ("ScreenClippingHost.exe", "Windows.UI.Core.CoreWindow"),
            ("explorer.exe", "Shell_TrayWnd"),
            ("LAKTA-APP.EXE", "WebView2"),
        ] {
            let mut event = win(BASE - 400, exe, "Overlay", "Snipping");
            event.class = class.to_owned();
            live.engine.window_changed(event);
        }

        snip_at(&live, SNIP, BASE);

        let hit = only_hit(&live, "game");
        assert_eq!(hit.title.as_deref(), Some("Round 3"));
        assert!(live.engine.search("overlay").unwrap().is_empty());
    }

    #[test]
    fn a_file_explorer_window_is_a_real_app() {
        let live = live_blank();
        let mut event = win(BASE - 500, "explorer.exe", "File Explorer", "Downloads");
        event.class = "CabinetWClass".to_owned();
        live.engine.window_changed(event);

        snip_at(&live, SNIP, BASE);

        assert_eq!(
            only_hit(&live, "explorer").title.as_deref(),
            Some("Downloads")
        );
    }

    #[test]
    fn a_private_window_keeps_the_app_and_drops_the_title() {
        for (index, title) in [
            "Bank statements - Incognito",
            "Bank statements - Microsoft Edge [InPrivate]",
            "Bank statements - Private Browsing",
            "Bank statements - Mozilla Firefox (Private Browsing)",
            "كشف الحساب - التصفح المتخفي",
        ]
        .into_iter()
        .enumerate()
        {
            let live = live_blank();
            live.engine
                .window_changed(win(BASE - 500, "msedge.exe", "Microsoft Edge", title));

            snip_at(&live, SNIP, BASE);

            let hit = only_hit(&live, "edge");
            assert_eq!(hit.app.as_deref(), Some("Microsoft Edge"), "case {index}");
            assert_eq!(hit.title, None, "case {index}");
            assert!(live.engine.search("statements").unwrap().is_empty());
        }
    }

    #[test]
    fn a_reconciled_file_has_no_clue() {
        let live = live_blank();
        live.engine
            .window_changed(win(BASE - 500, "chrome.exe", "Google Chrome", "A page"));
        live.disk.put_ms(SNIP, 4000, BASE);

        live.engine.reconcile(&[PathBuf::from(SHOTS)]).unwrap();
        live.run_for(5000);

        let hits = live.engine.search("").unwrap();
        assert_eq!(paths(&hits), vec![SNIP]);
        assert_eq!((hits[0].app.clone(), hits[0].title.clone()), (None, None));
        assert!(live.engine.search("chrome").unwrap().is_empty());
    }

    #[test]
    fn a_file_changed_after_the_snip_keeps_its_clue() {
        let live = live_blank();
        live.engine
            .window_changed(win(BASE - 500, "chrome.exe", "Google Chrome", "A page"));
        snip_at(&live, SNIP, BASE);
        // The user switches window, then edits the screenshot.
        live.engine
            .window_changed(win(BASE + 20_000, "paint.exe", "Paint", "Untitled"));

        live.disk.put_ms(SNIP, 5000, BASE + 30_000);
        live.engine.file_changed(Path::new(SNIP)).unwrap();
        live.run_for(5000);

        assert_eq!(only_hit(&live, "chrome").title.as_deref(), Some("A page"));
        assert!(live.engine.search("paint").unwrap().is_empty());
    }

    #[test]
    fn a_moved_screenshot_keeps_its_clue() {
        let live = live_blank();
        live.engine
            .window_changed(win(BASE - 500, "chrome.exe", "Google Chrome", "A page"));
        snip_at(&live, SNIP, BASE);
        live.engine
            .window_changed(win(BASE + 4_000, "paint.exe", "Paint", "Untitled"));

        live.disk.rename(SNIP, RENAMED);
        live.engine.file_removed(Path::new(SNIP)).unwrap();
        live.engine.file_changed(Path::new(RENAMED)).unwrap();
        assert_eq!(only(live.run_for(10_000)), vec![moved(SNIP, RENAMED)]);

        let hit = only_hit(&live, "chrome");
        assert_eq!(hit.path, PathBuf::from(RENAMED));
        assert_eq!(hit.title.as_deref(), Some("A page"));
        assert!(live.engine.search("paint").unwrap().is_empty());
    }

    #[test]
    fn a_file_with_no_creation_time_uses_when_it_arrived() {
        let live = live_blank();
        live.engine
            .window_changed(win(BASE - 500, "chrome.exe", "Google Chrome", "A page"));
        live.disk.put_ms(SNIP, 4000, BASE);
        live.disk.set_created(SNIP, 0);
        live.engine.file_changed(Path::new(SNIP)).unwrap();
        live.run_for(5000);

        assert_eq!(paths(&live.engine.search("chrome").unwrap()), vec![SNIP]);
    }

    #[test]
    fn a_file_created_long_before_the_history_reaches_has_no_clue() {
        let live = live_blank();
        live.engine
            .window_changed(win(BASE - 500, "chrome.exe", "Google Chrome", "A page"));

        // A file moved in from elsewhere keeps its old creation time.
        snip_at(&live, SNIP, BASE - 3_600_000);

        assert!(live.engine.search("chrome").unwrap().is_empty());
    }

    #[test]
    fn a_window_in_front_for_a_long_time_still_counts() {
        let live = live_blank();
        live.engine
            .window_changed(win(BASE - 20 * 60_000, "game.exe", "Game A", "Menu"));
        live.engine
            .window_changed(win(BASE - 15 * 60_000, "game.exe", "Game A", "Match"));
        snip_at(&live, SNIP, BASE);

        assert_eq!(only_hit(&live, "game").title.as_deref(), Some("Match"));
    }

    #[test]
    fn a_screenshot_before_any_window_was_seen_has_no_clue() {
        let live = live_blank();
        live.engine
            .window_changed(win(BASE + 100, "chrome.exe", "Google Chrome", "Later"));

        snip_at(&live, SNIP, BASE);

        assert_eq!(live.engine.search("").unwrap()[0].app, None);
    }

    /// Ticket 05's schema (version 5): no clue columns.
    const SCHEMA_V5: &str = "
        CREATE TABLE screenshot (
            id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE COLLATE NOCASE,
            text TEXT NOT NULL, words TEXT NOT NULL, width INTEGER NOT NULL,
            height INTEGER NOT NULL, captured_at INTEGER NOT NULL,
            size INTEGER NOT NULL DEFAULT 0, modified INTEGER NOT NULL DEFAULT 0,
            status TEXT NOT NULL DEFAULT 'indexed'
                CHECK (status IN ('pending', 'indexed', 'failed', 'skipped_cloud')),
            content_hash TEXT);
        CREATE VIRTUAL TABLE search_index
            USING fts5(name, folder, body, app, title, tags, tokenize = 'trigram');
        CREATE VIRTUAL TABLE search_words
            USING fts5(name, folder, body, app, title, tags, tokenize = 'unicode61');
        INSERT INTO screenshot (id, path, text, words, width, height, captured_at)
            VALUES (1, 'C:\\Shots\\old.png', 'electricity invoice', '[]', 10, 10, 1000);
        INSERT INTO search_index (rowid, name, folder, body, app, title, tags)
            VALUES (1, 'old.png', 'shots', 'electricity invoice', '', '', '');
        INSERT INTO search_words (rowid, name, folder, body, app, title, tags)
            VALUES (1, 'old.png', 'shots', 'electricity invoice', '', '', '');
        PRAGMA user_version = 5;";

    #[test]
    fn a_version_5_index_is_migrated_in_place_and_keeps_its_rows() {
        let dir = TempDir::new("lakta-engine-v5");
        let db = dir.join("lakta.db");
        Connection::open(&db)
            .unwrap()
            .execute_batch(SCHEMA_V5)
            .unwrap();

        let engine = Engine::open(&db, FakeOcr::new(&["en-US"]), fixed_clock()).unwrap();

        let hits = engine.search("electricity").unwrap();
        assert_eq!(paths(&hits), vec![r"C:\Shots\old.png"]);
        assert_eq!(hits[0].snippet.as_deref(), Some("electricity invoice"));
        assert_eq!(hits[0].app, None);
        drop(engine);

        // The clue columns work on the migrated index, and it stays migrated.
        let disk = FakeDisk::default();
        disk.put_ms(SNIP, 4000, BASE);
        let clock = StepClock(Rc::new(Cell::new(BASE)));
        let engine = Engine::open(&db, FakeOcr::new(&["en-US"]), clock.clone())
            .unwrap()
            .with_probe(disk);
        engine.window_changed(win(BASE - 500, "chrome.exe", "Google Chrome", "Page"));
        engine.file_changed(Path::new(SNIP)).unwrap();
        for _ in 0..4 {
            clock.0.set(clock.0.get() + 250);
            engine.process_due().unwrap();
        }
        assert_eq!(paths(&engine.search("chrome").unwrap()), vec![SNIP]);
        assert_eq!(engine.search("electricity").unwrap().len(), 1);
    }

    // ---- games: detection, pausing and sessions ----

    fn game_win(at: i64, exe: &str, pid: u32, fullscreen: bool) -> WindowEvent {
        let mut event = win(at, exe, "Arena", "Arena");
        event.pid = pid;
        event.fullscreen = fullscreen;
        event
    }

    fn live_reading_snip() -> Live {
        Live::new(FakeOcr::new(&["en-US"]).reads(SNIP, "en-US", 0, "match report"))
    }

    fn ended(id: i64, screenshots: usize) -> Outcome {
        Outcome::GameSessionEnded { id, screenshots }
    }

    #[test]
    fn the_game_exiting_ends_the_pause_even_with_an_ignored_window_in_front() {
        // Seen live: the game closed, Lakta's own review window came to the
        // front (ignored, like the snipping tools), and "in game" stuck.
        let live = live_blank();
        live.engine
            .window_changed(game_win(BASE - 5000, "arena.exe", 42, true));
        live.engine
            .window_changed(game_win(BASE - 4000, "lakta-app.exe", 7, false));
        assert!(live.engine.status().in_game, "an overlay keeps the game");

        live.engine.processes_alive(&[]).unwrap();

        assert!(!live.engine.status().in_game);
    }

    #[test]
    fn a_game_still_running_keeps_the_pause() {
        let live = live_blank();
        live.engine
            .window_changed(game_win(BASE - 5000, "arena.exe", 42, true));

        live.engine.processes_alive(&[42]).unwrap();

        assert!(live.engine.status().in_game);
    }

    #[test]
    fn the_game_in_front_is_checked_even_when_its_session_was_not_recorded() {
        // Another game's session is open, and this one's write failed (the
        // index was busy): its process must still be among those checked,
        // or the pause ends while it is being played.
        let live = live_blank();
        live.engine
            .window_changed(game_win(BASE - 5000, "arena.exe", 42, true));
        live.engine
            .window_changed(game_win(BASE - 4000, "other.exe", 7, true));
        live.engine
            .db
            .execute("DELETE FROM game_session WHERE pid = 7", [])
            .unwrap();

        assert_eq!(live.engine.watched_pids().unwrap(), vec![42, 7]);
        live.engine.processes_alive(&[42, 7]).unwrap();
        assert!(live.engine.status().in_game);
    }

    #[test]
    fn no_ocr_runs_while_in_game_and_it_resumes_after() {
        let live = live_reading_snip();
        live.engine
            .window_changed(game_win(BASE - 5000, "arena.exe", 42, true));
        assert!(live.engine.status().in_game);

        live.disk.put_ms(SNIP, 4000, BASE);
        live.engine.file_changed(Path::new(SNIP)).unwrap();
        live.run_for(5000);
        assert_eq!(live.ocr_calls(), 0);
        assert_eq!(live.engine.next_due(), None);

        live.engine
            .window_changed(game_win(BASE + 6000, "chrome.exe", 7, false));
        assert!(!live.engine.status().in_game);
        live.run_for(2000);
        assert_eq!(live.ocr_calls(), 1);
    }

    #[test]
    fn a_screenshot_taken_in_game_is_found_by_its_app_now_and_by_its_text_later() {
        let live = live_reading_snip();
        live.engine
            .window_changed(game_win(BASE - 5000, "arena.exe", 42, true));
        live.disk.put_ms(SNIP, 4000, BASE);
        live.engine.file_changed(Path::new(SNIP)).unwrap();
        live.run_for(5000);

        let hit = only_hit(&live, "arena");
        assert_eq!(hit.path, PathBuf::from(SNIP));
        assert_eq!((hit.snippet, hit.highlights), (None, vec![]));
        assert_eq!(paths(&live.engine.search("").unwrap()), vec![SNIP]);
        assert!(live.engine.search("report").unwrap().is_empty());

        live.engine
            .window_changed(game_win(BASE + 6000, "chrome.exe", 7, false));
        live.run_for(2000);

        let hit = only_hit(&live, "report");
        assert_eq!(hit.snippet.as_deref(), Some("match report"));
        assert_eq!(hit.app.as_deref(), Some("Arena"));
        assert_eq!(live.engine.search("arena").unwrap().len(), 1);
    }

    #[test]
    fn the_image_server_can_serve_a_screenshot_still_waiting_for_its_text() {
        let dir = TempDir::new("lakta-engine-game");
        let db = dir.join("lakta.db");
        let disk = FakeDisk::default();
        disk.put_ms(SNIP, 4000, BASE);
        let clock = StepClock(Rc::new(Cell::new(BASE)));
        let engine = Engine::open(&db, FakeOcr::new(&["en-US"]), clock.clone())
            .unwrap()
            .with_probe(disk);
        engine.window_changed(game_win(BASE - 5000, "arena.exe", 42, true));
        engine.file_changed(Path::new(SNIP)).unwrap();
        engine.process_due().unwrap();

        let searcher = Searcher::open(&db, fixed_clock()).unwrap();
        let hits = searcher.recent(10).unwrap();
        assert_eq!(paths(&hits), vec![SNIP]);
        let shot = searcher.screenshot(hits[0].id).unwrap().unwrap();
        assert_eq!(shot.path, PathBuf::from(SNIP));
    }

    #[test]
    fn a_screenshot_taken_in_game_is_reported_once_with_its_id() {
        let live = live_reading_snip();
        live.engine
            .window_changed(game_win(BASE - 5000, "arena.exe", 42, true));
        live.disk.put_ms(SNIP, 4000, BASE);
        live.engine.file_changed(Path::new(SNIP)).unwrap();
        let outcomes = only(live.run_for(5000));

        let id = id_of(&live.engine, SNIP);
        assert_eq!(outcomes, vec![Outcome::TakenInGame { id }]);
    }

    #[test]
    fn a_screenshot_taken_outside_a_game_is_not_reported_as_taken_in_game() {
        let live = live_reading_snip();
        live.disk.put_ms(SNIP, 4000, BASE);
        live.engine.file_changed(Path::new(SNIP)).unwrap();
        let outcomes = only(live.run_for(5000));

        assert!(
            outcomes
                .iter()
                .all(|outcome| !matches!(outcome, Outcome::TakenInGame { .. })),
            "{outcomes:?}"
        );
    }

    #[test]
    fn the_quick_tag_box_can_read_and_tag_a_screenshot_still_waiting_for_its_text() {
        let dir = TempDir::new("lakta-engine-quicktag");
        let db = dir.join("lakta.db");
        let disk = FakeDisk::default();
        disk.put_ms(SNIP, 4000, BASE);
        let clock = StepClock(Rc::new(Cell::new(BASE)));
        let engine = Engine::open(&db, FakeOcr::new(&["en-US"]), clock)
            .unwrap()
            .with_probe(disk);
        engine.window_changed(game_win(BASE - 5000, "arena.exe", 42, true));
        engine.file_changed(Path::new(SNIP)).unwrap();
        let outcomes = engine.process_due().unwrap();
        let [Outcome::TakenInGame { id }] = outcomes.as_slice() else {
            panic!("{outcomes:?}");
        };

        let searcher = Searcher::open(&db, fixed_clock()).unwrap();
        assert_eq!(
            searcher.screenshot(*id).unwrap().unwrap().path,
            PathBuf::from(SNIP)
        );
        let tagger = Tagger::open(&db).unwrap();
        assert_eq!(tagger.suggestions(*id).unwrap(), Vec::<String>::new());
        let added = tagger.add(&[*id], "Win").unwrap();
        assert_eq!(added, vec![(*id, vec!["Win".to_owned()])]);
        assert_eq!(tagger.suggestions(*id).unwrap(), vec!["Win"]);
    }

    #[test]
    fn the_quick_tag_box_gets_a_waiting_screenshot_with_its_tags() {
        let dir = TempDir::new("lakta-engine-quicktag-shot");
        let db = dir.join("lakta.db");
        let disk = FakeDisk::default();
        disk.put_ms(SNIP, 4000, BASE);
        let clock = StepClock(Rc::new(Cell::new(BASE)));
        let engine = Engine::open(&db, FakeOcr::new(&["en-US"]), clock)
            .unwrap()
            .with_probe(disk);
        engine.window_changed(game_win(BASE - 5000, "arena.exe", 42, true));
        engine.file_changed(Path::new(SNIP)).unwrap();
        let outcomes = engine.process_due().unwrap();
        let [Outcome::TakenInGame { id }] = outcomes.as_slice() else {
            panic!("{outcomes:?}");
        };
        let tagger = Tagger::open(&db).unwrap();
        tagger.add(&[*id], "Win").unwrap();

        let shot = tagger.shot(*id).unwrap().unwrap();

        assert_eq!(shot.path, PathBuf::from(SNIP));
        assert_eq!(shot.app.as_deref(), Some("Arena"));
        assert_eq!(shot.tags, vec!["Win"]);
        assert_eq!(tagger.shot(*id + 100).unwrap(), None);
    }

    #[test]
    fn a_session_ends_when_its_process_is_gone_with_its_screenshots_linked() {
        let live = live_reading_snip();
        live.engine
            .window_changed(game_win(BASE - 5000, "arena.exe", 42, true));
        live.disk.put_ms(SNIP, 4000, BASE);
        live.engine.file_changed(Path::new(SNIP)).unwrap();
        live.run_for(1000);
        assert_eq!(live.engine.open_session_pids().unwrap(), vec![42]);

        assert_eq!(live.engine.processes_alive(&[42, 5]).unwrap(), vec![]);
        assert_eq!(
            live.engine.processes_alive(&[5]).unwrap(),
            vec![ended(1, 1)]
        );
        assert!(live.engine.open_session_pids().unwrap().is_empty());
        assert_eq!(live.engine.processes_alive(&[]).unwrap(), vec![]);
    }

    #[test]
    fn a_session_without_screenshots_is_not_reported() {
        let live = live_blank();
        live.engine
            .window_changed(game_win(BASE - 5000, "arena.exe", 42, true));

        assert_eq!(live.engine.processes_alive(&[]).unwrap(), vec![]);
        assert!(live.engine.open_session_pids().unwrap().is_empty());
    }

    #[test]
    fn a_fullscreen_browser_or_video_player_is_not_a_game() {
        for exe in [
            "chrome.exe",
            "MSEDGE.EXE",
            "vlc.exe",
            "Microsoft.Media.Player.exe",
            "POWERPNT.EXE",
        ] {
            let live = live_blank();
            live.engine
                .window_changed(game_win(BASE - 5000, exe, 42, true));

            assert!(!live.engine.status().in_game, "{exe}");
            assert!(live.engine.open_session_pids().unwrap().is_empty());
        }
    }

    #[test]
    fn a_fullscreen_chat_or_call_app_is_not_a_game() {
        // Fullscreen there means watching a stream or a shared screen.
        for exe in ["Discord.exe", "Zoom.exe", "ms-teams.exe"] {
            let live = live_blank();
            live.engine
                .window_changed(game_win(BASE - 5000, exe, 42, true));

            assert!(!live.engine.status().in_game, "{exe}");
            assert!(live.engine.open_session_pids().unwrap().is_empty());
        }
    }

    #[test]
    fn a_window_that_does_not_cover_its_monitor_is_not_a_game() {
        let live = live_blank();
        live.engine
            .window_changed(game_win(BASE - 5000, "arena.exe", 42, false));

        assert!(!live.engine.status().in_game);
    }

    #[test]
    fn a_user_override_wins_both_ways() {
        let live = live_blank();
        live.engine.set_game_overrides(
            [
                ("Chrome.exe".to_owned(), true),
                ("arena.exe".to_owned(), false),
            ]
            .into(),
        );

        live.engine
            .window_changed(game_win(BASE - 5000, "chrome.exe", 7, false));
        assert!(live.engine.status().in_game);

        live.engine
            .window_changed(game_win(BASE - 4000, "ARENA.exe", 42, true));
        assert!(!live.engine.status().in_game);
        assert_eq!(live.engine.open_session_pids().unwrap(), vec![7]);
    }

    #[test]
    fn alt_tabbing_out_of_a_game_and_back_reuses_its_session() {
        let live = live_reading_snip();
        live.engine
            .window_changed(game_win(BASE - 5000, "arena.exe", 42, true));
        live.engine
            .window_changed(game_win(BASE - 4000, "chat.exe", 7, false));
        assert!(!live.engine.status().in_game);
        live.engine
            .window_changed(game_win(BASE - 3000, "arena.exe", 42, true));
        assert!(live.engine.status().in_game);
        assert_eq!(live.engine.open_session_pids().unwrap(), vec![42]);

        live.disk.put_ms(SNIP, 4000, BASE);
        live.engine.file_changed(Path::new(SNIP)).unwrap();
        live.run_for(1000);

        // A relaunch is a new process, so a new session.
        live.engine
            .window_changed(game_win(BASE + 1000, "arena.exe", 43, true));
        assert_eq!(live.engine.open_session_pids().unwrap(), vec![42, 43]);
        assert_eq!(
            live.engine.processes_alive(&[43]).unwrap(),
            vec![ended(1, 1)]
        );
    }

    #[test]
    fn the_snipping_overlay_does_not_take_the_player_out_of_the_game() {
        let live = live_blank();
        live.engine
            .window_changed(game_win(BASE - 5000, "arena.exe", 42, true));
        live.engine
            .window_changed(game_win(BASE - 4000, "ScreenClippingHost.exe", 9, false));

        assert!(live.engine.status().in_game);
    }

    #[test]
    fn clicking_the_desktop_leaves_the_game() {
        // The desktop covers the whole monitor too, and is explorer.exe.
        let live = live_blank();
        live.engine
            .window_changed(game_win(BASE - 5000, "arena.exe", 42, true));
        let mut desktop = game_win(BASE - 4000, "explorer.exe", 8, true);
        desktop.class = "Progman".to_owned();
        live.engine.window_changed(desktop);

        assert!(!live.engine.status().in_game);
    }

    /// Version 6: the app clue columns, before game sessions.
    const SCHEMA_V6: &str = "
        CREATE TABLE screenshot (
            id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE COLLATE NOCASE,
            text TEXT NOT NULL, words TEXT NOT NULL, width INTEGER NOT NULL,
            height INTEGER NOT NULL, captured_at INTEGER NOT NULL,
            size INTEGER NOT NULL DEFAULT 0, modified INTEGER NOT NULL DEFAULT 0,
            status TEXT NOT NULL DEFAULT 'indexed'
                CHECK (status IN ('pending', 'indexed', 'failed', 'skipped_cloud')),
            content_hash TEXT, app TEXT, app_exe TEXT, title TEXT);
        CREATE VIRTUAL TABLE search_index
            USING fts5(name, folder, body, app, title, tags, tokenize = 'trigram');
        CREATE VIRTUAL TABLE search_words
            USING fts5(name, folder, body, app, title, tags, tokenize = 'unicode61');
        INSERT INTO screenshot (id, path, text, words, width, height, captured_at, app, app_exe)
            VALUES (1, 'C:\\Shots\\old.png', 'electricity invoice', '[]', 10, 10, 1000,
                    'Arena', 'arena.exe');
        INSERT INTO search_index (rowid, name, folder, body, app, title, tags)
            VALUES (1, 'old.png', 'shots', 'electricity invoice', 'arena', '', '');
        INSERT INTO search_words (rowid, name, folder, body, app, title, tags)
            VALUES (1, 'old.png', 'shots', 'electricity invoice', 'arena', '', '');
        PRAGMA user_version = 6;";

    #[test]
    fn a_version_6_index_is_migrated_in_place_and_keeps_its_rows() {
        let dir = TempDir::new("lakta-engine-v6");
        let db = dir.join("lakta.db");
        Connection::open(&db)
            .unwrap()
            .execute_batch(SCHEMA_V6)
            .unwrap();

        let engine = Engine::open(&db, FakeOcr::new(&["en-US"]), fixed_clock()).unwrap();

        let hits = engine.search("electricity").unwrap();
        assert_eq!(paths(&hits), vec![r"C:\Shots\old.png"]);
        assert_eq!(hits[0].app.as_deref(), Some("Arena"));
        // Sessions work on the migrated index.
        engine.window_changed(game_win(BASE, "arena.exe", 42, true));
        assert_eq!(engine.open_session_pids().unwrap(), vec![42]);
        drop(engine);
        let engine = Engine::open(&db, FakeOcr::new(&["en-US"]), fixed_clock()).unwrap();
        assert_eq!(engine.open_session_pids().unwrap(), vec![42]);
    }

    // ---- tags ----

    const SHOT_A: &str = r"C:\Shots\a.png";
    const SHOT_B: &str = r"C:\Shots\b.png";
    const SHOT_C: &str = r"C:\Shots\c.png";

    /// A file-backed index (a tagger needs its own connection) with the
    /// screenshots indexed, `(path, text, app_exe)`.
    fn tagged_index(dir: &TempDir, shots: &[(&str, &str, &str)]) -> (Engine<FakeOcr>, Tagger) {
        let db = dir.join("lakta.db");
        let mut ocr = FakeOcr::new(&["en-US"]);
        for (path, text, _) in shots {
            ocr = ocr.reads(path, "en-US", 0, text);
        }
        let engine = Engine::open(&db, ocr, fixed_clock()).unwrap();
        for (path, _, exe) in shots {
            engine.index_file(Path::new(path), NOW).unwrap();
            engine
                .db
                .execute(
                    "UPDATE screenshot SET app_exe = ?2 WHERE path = ?1",
                    params![path, exe],
                )
                .unwrap();
        }
        let tagger = Tagger::open(&db).unwrap();
        (engine, tagger)
    }

    fn id_of(engine: &Engine<FakeOcr>, path: &str) -> i64 {
        engine
            .search("")
            .unwrap()
            .iter()
            .find(|hit| hit.path == Path::new(path))
            .unwrap()
            .id
    }

    #[test]
    fn a_tag_makes_a_screenshot_findable_and_ranks_above_ocr_text() {
        let dir = TempDir::new("lakta-tags-rank");
        let (engine, tagger) = tagged_index(
            &dir,
            &[
                (SHOT_A, "the ace of spades ace ace", ""),
                (SHOT_B, "nothing relevant", ""),
            ],
        );
        let b = id_of(&engine, SHOT_B);
        assert_eq!(paths(&engine.search("ace").unwrap()), vec![SHOT_A]);

        let changed = tagger.add(&[b], "Ace").unwrap();

        assert_eq!(changed, vec![(b, vec!["Ace".to_owned()])]);
        let hits = engine.search("ace").unwrap();
        assert_eq!(paths(&hits), vec![SHOT_B, SHOT_A]);
        assert_eq!(hits[0].tags, vec!["Ace"]);
        assert!(hits[1].tags.is_empty());
    }

    #[test]
    fn a_two_letter_tag_is_found_too() {
        let dir = TempDir::new("lakta-tags-short");
        let (engine, tagger) = tagged_index(&dir, &[(SHOT_A, "nothing", "")]);
        let a = id_of(&engine, SHOT_A);

        tagger.add(&[a], "GG").unwrap();

        assert_eq!(paths(&engine.search("gg").unwrap()), vec![SHOT_A]);
    }

    #[test]
    fn a_removed_tag_no_longer_matches() {
        let dir = TempDir::new("lakta-tags-remove");
        let (engine, tagger) = tagged_index(&dir, &[(SHOT_A, "nothing", "")]);
        let a = id_of(&engine, SHOT_A);
        tagger.add(&[a], "Ace").unwrap();
        tagger.add(&[a], "Win").unwrap();

        let changed = tagger.remove(&[a], "ACE").unwrap();

        assert_eq!(changed, vec![(a, vec!["Win".to_owned()])]);
        assert!(engine.search("ace").unwrap().is_empty());
        assert_eq!(paths(&engine.search("win").unwrap()), vec![SHOT_A]);
        // Removing it again changes nothing.
        assert!(tagger.remove(&[a], "ace").unwrap().is_empty());
    }

    #[test]
    fn spellings_of_a_tag_are_one_tag_and_the_first_is_kept() {
        let dir = TempDir::new("lakta-tags-normalize");
        let (engine, tagger) = tagged_index(
            &dir,
            &[
                (SHOT_A, "one", ""),
                (SHOT_B, "two", ""),
                (SHOT_C, "three", ""),
            ],
        );
        let (a, b, c) = (
            id_of(&engine, SHOT_A),
            id_of(&engine, SHOT_B),
            id_of(&engine, SHOT_C),
        );

        tagger.add(&[a], "Ace").unwrap();
        let again = tagger.add(&[b], " ACE ").unwrap();
        tagger.add(&[c], "ace").unwrap();

        // Shown as first typed, whoever typed it later.
        assert_eq!(again, vec![(b, vec!["Ace".to_owned()])]);
        assert_eq!(engine.search("ace").unwrap().len(), 3);
        assert!(
            engine
                .search("ace")
                .unwrap()
                .iter()
                .all(|h| h.tags == ["Ace"])
        );
        // Adding it where it already is changes nothing.
        assert!(tagger.add(&[a], "ace").unwrap().is_empty());
    }

    #[test]
    fn a_tag_is_trimmed_and_between_1_and_40_characters() {
        let dir = TempDir::new("lakta-tags-bad");
        let (engine, tagger) = tagged_index(&dir, &[(SHOT_A, "one", "")]);
        let a = id_of(&engine, SHOT_A);

        assert!(matches!(tagger.add(&[a], "   "), Err(EngineError::BadTag)));
        assert!(matches!(tagger.add(&[a], ""), Err(EngineError::BadTag)));
        assert!(matches!(
            tagger.add(&[a], &"x".repeat(41)),
            Err(EngineError::BadTag)
        ));
        assert!(tagger.add(&[a], &"x".repeat(40)).is_ok());
        let spaced = tagger.add(&[a], "  red   car ").unwrap();
        assert_eq!(spaced[0].1, vec!["x".repeat(40), "red car".to_owned()]);
    }

    #[test]
    fn suggestions_follow_the_app_then_fall_back_to_all_tags() {
        let dir = TempDir::new("lakta-tags-suggest");
        let (engine, tagger) = tagged_index(
            &dir,
            &[
                (SHOT_A, "a", "game.exe"),
                (SHOT_B, "b", "game.exe"),
                (SHOT_C, "c", "mail.exe"),
                (r"C:\Shots\d.png", "d", ""),
            ],
        );
        let (a, b, c) = (
            id_of(&engine, SHOT_A),
            id_of(&engine, SHOT_B),
            id_of(&engine, SHOT_C),
        );
        let d = id_of(&engine, r"C:\Shots\d.png");
        tagger.add(&[a, b], "Win").unwrap();
        tagger.add(&[a], "Ace").unwrap();
        tagger.add(&[c], "Bill").unwrap();
        tagger.add(&[c], "Win").unwrap();

        // Most used with the app first.
        assert_eq!(tagger.suggestions(a).unwrap(), vec!["Win", "Ace"]);
        assert_eq!(tagger.suggestions(c).unwrap(), vec!["Bill", "Win"]);
        // No app: the most used overall (Win has 3 screenshots).
        assert_eq!(tagger.suggestions(d).unwrap()[0], "Win");
        assert_eq!(tagger.suggestions(d).unwrap().len(), 3);

        // An app with no tags of its own gets the overall ones.
        engine
            .db
            .execute(
                "UPDATE screenshot SET app_exe = 'new.exe' WHERE id = ?1",
                [d],
            )
            .unwrap();
        assert_eq!(tagger.suggestions(d).unwrap()[0], "Win");
    }

    #[test]
    fn at_most_eight_suggestions() {
        let dir = TempDir::new("lakta-tags-eight");
        let (engine, tagger) = tagged_index(&dir, &[(SHOT_A, "a", "")]);
        let a = id_of(&engine, SHOT_A);
        for n in 0..12 {
            tagger.add(&[a], &format!("tag{n}")).unwrap();
        }

        assert_eq!(tagger.suggestions(a).unwrap().len(), 8);
    }

    #[test]
    fn reindexing_a_changed_file_keeps_its_tags_searchable() {
        let dir = TempDir::new("lakta-tags-reindex");
        let (engine, tagger) = tagged_index(&dir, &[(SHOT_A, "first words", "")]);
        let a = id_of(&engine, SHOT_A);
        tagger.add(&[a], "Keeper").unwrap();

        engine.index_file(Path::new(SHOT_A), NOW + 5).unwrap();

        let hits = engine.search("keeper").unwrap();
        assert_eq!(paths(&hits), vec![SHOT_A]);
        assert_eq!(hits[0].tags, vec!["Keeper"]);
    }

    #[test]
    fn deleting_a_screenshot_removes_its_links_and_unused_tags() {
        let dir = TempDir::new("lakta-tags-delete");
        let db = dir.join("lakta.db");
        let live = Live::at(
            &db,
            FakeOcr::new(&["en-US"])
                .reads(BILL, "en-US", 0, "one")
                .reads(RENAMED, "en-US", 0, "two"),
        );
        for path in [BILL, RENAMED] {
            live.disk.put(path, 4000, T0);
            live.engine.file_changed(Path::new(path)).unwrap();
        }
        live.run_for(5000);
        let engine = &live.engine;
        let (a, b) = (id_of(engine, BILL), id_of(engine, RENAMED));
        let tagger = Tagger::open(&db).unwrap();
        tagger.add(&[a], "Only").unwrap();
        tagger.add(&[a, b], "Both").unwrap();

        live.disk.delete(BILL);
        live.engine.file_removed(Path::new(BILL)).unwrap();
        live.run_for(10_000);

        let count = |sql: &str| -> i64 { engine.db.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(count("SELECT COUNT(*) FROM screenshot_tag"), 1);
        assert_eq!(count("SELECT COUNT(*) FROM tag"), 1);
        assert_eq!(tagger.suggestions(b).unwrap(), vec!["Both"]);
    }

    #[test]
    fn a_move_keeps_its_tags() {
        let dir = TempDir::new("lakta-tags-move");
        let db = dir.join("lakta.db");
        let live = Live::at(
            &db,
            FakeOcr::new(&["en-US"])
                .reads(BILL, "en-US", 0, "electricity invoice")
                .reads(RENAMED, "en-US", 0, "WRONG fresh read"),
        );
        live.disk.put(BILL, 4000, T0);
        live.engine.file_changed(Path::new(BILL)).unwrap();
        live.run_for(5000);
        let id = id_of(&live.engine, BILL);
        Tagger::open(&db).unwrap().add(&[id], "Keeper").unwrap();

        live.disk.rename(BILL, RENAMED);
        live.engine.file_removed(Path::new(BILL)).unwrap();
        live.engine.file_changed(Path::new(RENAMED)).unwrap();
        assert_eq!(only(live.run_for(10_000)), vec![moved(BILL, RENAMED)]);

        let hits = live.engine.search("keeper").unwrap();
        assert_eq!(paths(&hits), vec![RENAMED]);
        assert_eq!(hits[0].id, id);
        assert_eq!(hits[0].tags, vec!["Keeper"]);
    }

    /// Version 7: game sessions, before tags.
    const SCHEMA_V7: &str = "
        CREATE TABLE screenshot (
            id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE COLLATE NOCASE,
            text TEXT NOT NULL, words TEXT NOT NULL, width INTEGER NOT NULL,
            height INTEGER NOT NULL, captured_at INTEGER NOT NULL,
            size INTEGER NOT NULL DEFAULT 0, modified INTEGER NOT NULL DEFAULT 0,
            status TEXT NOT NULL DEFAULT 'indexed'
                CHECK (status IN ('pending', 'indexed', 'failed', 'skipped_cloud')),
            content_hash TEXT, app TEXT, app_exe TEXT, title TEXT, game_session_id INTEGER);
        CREATE TABLE game_session (
            id INTEGER PRIMARY KEY, exe TEXT NOT NULL COLLATE NOCASE, app TEXT NOT NULL,
            pid INTEGER NOT NULL, started_at INTEGER NOT NULL, ended_at INTEGER,
            reviewed INTEGER NOT NULL DEFAULT 0);
        CREATE VIRTUAL TABLE search_index
            USING fts5(name, folder, body, app, title, tags, tokenize = 'trigram');
        CREATE VIRTUAL TABLE search_words
            USING fts5(name, folder, body, app, title, tags, tokenize = 'unicode61');
        INSERT INTO screenshot (id, path, text, words, width, height, captured_at)
            VALUES (1, 'C:\\Shots\\old.png', 'electricity invoice', '[]', 10, 10, 1000);
        INSERT INTO search_index (rowid, name, folder, body, app, title, tags)
            VALUES (1, 'old.png', 'shots', 'electricity invoice', '', '', '');
        INSERT INTO search_words (rowid, name, folder, body, app, title, tags)
            VALUES (1, 'old.png', 'shots', 'electricity invoice', '', '', '');
        PRAGMA user_version = 7;";

    #[test]
    fn a_version_7_index_is_migrated_in_place_and_can_be_tagged() {
        let dir = TempDir::new("lakta-engine-v7");
        let db = dir.join("lakta.db");
        Connection::open(&db)
            .unwrap()
            .execute_batch(SCHEMA_V7)
            .unwrap();

        let engine = Engine::open(&db, FakeOcr::new(&["en-US"]), fixed_clock()).unwrap();

        let hits = engine.search("electricity").unwrap();
        assert_eq!(paths(&hits), vec![r"C:\Shots\old.png"]);
        let tagger = Tagger::open(&db).unwrap();
        tagger.add(&[hits[0].id], "Bills").unwrap();
        assert_eq!(engine.search("bills").unwrap().len(), 1);
    }

    // ---- the review after a game ----

    /// Puts the screenshots into a new session of `exe`, with the given
    /// capture times (the game's own pid is irrelevant here).
    fn session_of(engine: &Engine<FakeOcr>, exe: &str, app: &str, shots: &[(&str, i64)]) -> i64 {
        engine
            .db
            .execute(
                "INSERT INTO game_session (exe, app, pid, started_at, ended_at)
                 VALUES (?1, ?2, 1, 100, 900)",
                params![exe, app],
            )
            .unwrap();
        let session = engine.db.last_insert_rowid();
        for (path, captured_at) in shots {
            engine
                .db
                .execute(
                    "UPDATE screenshot SET game_session_id = ?2, captured_at = ?3 WHERE path = ?1",
                    params![path, session, captured_at],
                )
                .unwrap();
        }
        session
    }

    #[test]
    fn the_review_has_the_session_and_its_screenshots_oldest_first_with_tags() {
        let dir = TempDir::new("lakta-review-order");
        let (engine, tagger) = tagged_index(
            &dir,
            &[
                (SHOT_A, "late", "arena.exe"),
                (SHOT_B, "early", "arena.exe"),
                (SHOT_C, "elsewhere", "arena.exe"),
            ],
        );
        let session = session_of(
            &engine,
            "arena.exe",
            "Arena",
            &[(SHOT_A, 500), (SHOT_B, 300)],
        );
        let (a, b) = (id_of(&engine, SHOT_A), id_of(&engine, SHOT_B));
        tagger.add(&[a], "Ace").unwrap();

        let review = tagger.review_session(Some(session)).unwrap().unwrap();

        assert_eq!(review.session.id, session);
        assert_eq!(review.session.app, "Arena");
        assert_eq!(review.session.exe, "arena.exe");
        assert_eq!(
            (review.session.started_at, review.session.ended_at),
            (100, Some(900))
        );
        let shown: Vec<(i64, Vec<String>)> = review
            .shots
            .iter()
            .map(|hit| (hit.id, hit.tags.clone()))
            .collect();
        assert_eq!(shown, vec![(b, vec![]), (a, vec!["Ace".to_owned()])]);
        assert_eq!(review.shots[0].path, PathBuf::from(SHOT_B));
        assert_eq!(review.shots[0].captured_at, 300);
    }

    #[test]
    fn the_review_leaves_out_failed_screenshots_and_keeps_pending_ones() {
        let dir = TempDir::new("lakta-review-status");
        let (engine, tagger) = tagged_index(
            &dir,
            &[
                (SHOT_A, "one", "arena.exe"),
                (SHOT_B, "two", "arena.exe"),
                (SHOT_C, "three", "arena.exe"),
            ],
        );
        let session = session_of(
            &engine,
            "arena.exe",
            "Arena",
            &[(SHOT_A, 1), (SHOT_B, 2), (SHOT_C, 3)],
        );
        for (path, status) in [(SHOT_B, "pending"), (SHOT_C, "failed")] {
            engine
                .db
                .execute(
                    "UPDATE screenshot SET status = ?2 WHERE path = ?1",
                    params![path, status],
                )
                .unwrap();
        }

        let review = tagger.review_session(Some(session)).unwrap().unwrap();

        let shown: Vec<&Path> = review.shots.iter().map(|hit| hit.path.as_path()).collect();
        assert_eq!(shown, vec![Path::new(SHOT_A), Path::new(SHOT_B)]);
    }

    #[test]
    fn no_id_means_the_latest_session_that_has_screenshots() {
        let dir = TempDir::new("lakta-review-latest");
        let (engine, tagger) = tagged_index(
            &dir,
            &[(SHOT_A, "one", "arena.exe"), (SHOT_B, "two", "chess.exe")],
        );
        let older = session_of(&engine, "arena.exe", "Arena", &[(SHOT_A, 1)]);
        let newer = session_of(&engine, "chess.exe", "Chess", &[(SHOT_B, 2)]);
        let empty = session_of(&engine, "golf.exe", "Golf", &[]);
        engine
            .db
            .execute(
                "UPDATE game_session SET started_at = 500 WHERE id = ?1",
                [newer],
            )
            .unwrap();
        engine
            .db
            .execute(
                "UPDATE game_session SET started_at = 800 WHERE id = ?1",
                [empty],
            )
            .unwrap();

        let review = tagger.review_session(None).unwrap().unwrap();
        assert_eq!(review.session.id, newer);

        engine
            .db
            .execute(
                "UPDATE screenshot SET game_session_id = NULL WHERE path = ?1",
                [SHOT_B],
            )
            .unwrap();
        let review = tagger.review_session(None).unwrap().unwrap();
        assert_eq!(review.session.id, older);
    }

    #[test]
    fn there_is_no_review_without_a_session_with_screenshots_or_for_an_unknown_id() {
        let dir = TempDir::new("lakta-review-none");
        let (engine, tagger) = tagged_index(&dir, &[(SHOT_A, "one", "arena.exe")]);
        assert_eq!(tagger.review_session(None).unwrap(), None);
        session_of(&engine, "arena.exe", "Arena", &[]);
        assert_eq!(tagger.review_session(None).unwrap(), None);

        assert_eq!(tagger.review_session(Some(999)).unwrap(), None);
    }

    #[test]
    fn the_review_suggests_the_tags_used_with_that_game_or_else_the_most_used() {
        let dir = TempDir::new("lakta-review-suggest");
        let (engine, tagger) = tagged_index(
            &dir,
            &[
                (SHOT_A, "one", "arena.exe"),
                (SHOT_B, "two", "arena.exe"),
                (SHOT_C, "three", "chess.exe"),
            ],
        );
        let (a, b, c) = (
            id_of(&engine, SHOT_A),
            id_of(&engine, SHOT_B),
            id_of(&engine, SHOT_C),
        );
        tagger.add(&[a, b], "Ace").unwrap();
        tagger.add(&[a], "Clutch").unwrap();
        tagger.add(&[c], "Mate").unwrap();
        tagger.add(&[c], "Ace").unwrap();
        let arena = session_of(&engine, "arena.exe", "Arena", &[(SHOT_A, 1)]);
        let golf = session_of(&engine, "golf.exe", "Golf", &[(SHOT_B, 2)]);

        let known = tagger.review_session(Some(arena)).unwrap().unwrap();
        assert_eq!(known.suggestions, vec!["Ace", "Clutch"]);

        // Nobody has tagged anything of golf.exe: the tags used most overall.
        let unknown = tagger.review_session(Some(golf)).unwrap().unwrap();
        assert_eq!(unknown.suggestions, vec!["Ace", "Clutch", "Mate"]);
    }

    #[test]
    fn a_reviewed_session_is_marked_and_still_opens_by_id() {
        let dir = TempDir::new("lakta-review-mark");
        let (engine, tagger) = tagged_index(&dir, &[(SHOT_A, "one", "arena.exe")]);
        let session = session_of(&engine, "arena.exe", "Arena", &[(SHOT_A, 1)]);
        let reviewed = || -> i64 {
            engine
                .db
                .query_row(
                    "SELECT reviewed FROM game_session WHERE id = ?1",
                    [session],
                    |r| r.get(0),
                )
                .unwrap()
        };
        assert_eq!(reviewed(), 0);

        tagger.mark_reviewed(session).unwrap();

        assert_eq!(reviewed(), 1);
        assert!(tagger.review_session(Some(session)).unwrap().is_some());
        // An unknown id is not an error.
        tagger.mark_reviewed(999).unwrap();
    }

    #[test]
    fn a_newer_index_is_refused_and_left_intact() {
        let dir = TempDir::new("lakta-tags-newer");
        let (engine, tagger) = tagged_index(&dir, &[(SHOT_A, "words", "")]);
        let a = id_of(&engine, SHOT_A);
        tagger.add(&[a], "Keeper").unwrap();
        drop((engine, tagger));
        let db = dir.join("lakta.db");
        Connection::open(&db)
            .unwrap()
            .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();

        let opened = Engine::open(&db, FakeOcr::new(&["en-US"]), fixed_clock());
        assert!(matches!(opened, Err(EngineError::NewerVersion(_))));
        assert!(matches!(
            Searcher::open(&db, fixed_clock()),
            Err(EngineError::NewerVersion(_))
        ));
        assert!(matches!(
            Tagger::open(&db),
            Err(EngineError::NewerVersion(_))
        ));

        // Nothing was dropped: back at the current version, the tag is there.
        let conn = Connection::open(&db).unwrap();
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)
            .unwrap();
        drop(conn);
        let engine = Engine::open(&db, FakeOcr::new(&["en-US"]), fixed_clock()).unwrap();
        assert_eq!(engine.search("keeper").unwrap()[0].tags, vec!["Keeper"]);
    }

    // ---- ticket 15: settings (removed from search, folders, clearing) ----

    /// Version 8: tags, before the removed-from-search list.
    fn schema_v8() -> String {
        SCHEMA_V7.replace(
            "PRAGMA user_version = 7;",
            "CREATE TABLE tag (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE,
                 display TEXT NOT NULL);
             CREATE TABLE screenshot_tag (screenshot_id INTEGER NOT NULL,
                 tag_id INTEGER NOT NULL, PRIMARY KEY (screenshot_id, tag_id));
             INSERT INTO tag (id, name, display) VALUES (1, 'keeper', 'Keeper');
             INSERT INTO screenshot_tag VALUES (1, 1);
             PRAGMA user_version = 8;",
        )
    }

    #[test]
    fn a_version_8_index_is_migrated_in_place_and_keeps_rows_and_tags() {
        let dir = TempDir::new("lakta-engine-v8");
        let db = dir.join("lakta.db");
        Connection::open(&db)
            .unwrap()
            .execute_batch(&schema_v8())
            .unwrap();

        let engine = Engine::open(&db, FakeOcr::new(&["en-US"]), fixed_clock()).unwrap();

        let hits = engine.search("electricity").unwrap();
        assert_eq!(paths(&hits), vec![r"C:\Shots\old.png"]);
        assert_eq!(hits[0].tags, vec!["Keeper"]);
        // The new list works on the migrated index.
        let removed = Tagger::open(&db)
            .unwrap()
            .remove_from_search(hits[0].id)
            .unwrap();
        assert_eq!(removed, Some(PathBuf::from(r"C:\Shots\old.png")));
        assert!(engine.search("electricity").unwrap().is_empty());
        let version: i64 = engine
            .db
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
    }

    const UMLAUT_DIR: &str = r"C:\Shots\Ünï";
    const UMLAUT_SHOT: &str = r"C:\Shots\Ünï\one.png";
    const OTHER_SHOT: &str = r"D:\Other\two.png";

    /// Indexed files on a database file, so a tagger can work beside it.
    fn live_with_files(dir: &TempDir, files: &[(&str, &str)]) -> Live {
        let mut ocr = FakeOcr::new(&["en-US"]);
        for (path, text) in files {
            ocr = ocr.reads(path, "en-US", 0, text);
        }
        let live = Live::at(&dir.join("lakta.db"), ocr);
        for (path, _) in files {
            live.disk.put(path, 4000, T0);
            live.engine.file_changed(Path::new(path)).unwrap();
        }
        live.run_for(5000);
        live
    }

    fn folders(list: &[&str]) -> Vec<PathBuf> {
        list.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn removing_from_search_forgets_the_row_its_tags_and_its_text() {
        let dir = TempDir::new("lakta-remove-one");
        let live = live_with_files(&dir, &[(SHOT_A, "alpha words"), (SHOT_B, "beta words")]);
        let (a, b) = (id_of(&live.engine, SHOT_A), id_of(&live.engine, SHOT_B));
        let tagger = Tagger::open(&dir.join("lakta.db")).unwrap();
        tagger.add(&[a, b], "Both").unwrap();
        tagger.add(&[a], "Only").unwrap();

        let removed = tagger.remove_from_search(a).unwrap();

        assert_eq!(removed, Some(PathBuf::from(SHOT_A)));
        assert_eq!(paths(&live.engine.search("words").unwrap()), vec![SHOT_B]);
        assert!(live.engine.search("only").unwrap().is_empty());
        let count =
            |sql: &str| -> i64 { live.engine.db.query_row(sql, [], |row| row.get(0)).unwrap() };
        assert_eq!(count("SELECT COUNT(*) FROM screenshot_tag"), 1);
        assert_eq!(count("SELECT COUNT(*) FROM tag"), 1);
        // An id that is gone is not an error, and not a path.
        assert_eq!(tagger.remove_from_search(a).unwrap(), None);
    }

    #[test]
    fn a_reconcile_does_not_bring_a_removed_screenshot_back() {
        let dir = TempDir::new("lakta-remove-reconcile");
        let live = live_with_files(&dir, &[(SHOT_A, "alpha words"), (SHOT_B, "beta words")]);
        let a = id_of(&live.engine, SHOT_A);
        Tagger::open(&dir.join("lakta.db"))
            .unwrap()
            .remove_from_search(a)
            .unwrap();
        let reads = live.ocr_calls();

        live.engine.reconcile(&folders(&[SHOTS])).unwrap();
        live.run_for(10_000);

        assert_eq!(paths(&live.engine.search("words").unwrap()), vec![SHOT_B]);
        assert_eq!(live.ocr_calls(), reads, "the file was read again");
    }

    #[test]
    fn events_for_a_removed_screenshot_are_ignored_whatever_the_letter_case() {
        let dir = TempDir::new("lakta-remove-events");
        let live = live_with_files(&dir, &[(SHOT_A, "alpha words")]);
        let a = id_of(&live.engine, SHOT_A);
        Tagger::open(&dir.join("lakta.db"))
            .unwrap()
            .remove_from_search(a)
            .unwrap();

        // Windows reports the same file again, once in other letter case.
        live.engine
            .file_changed(Path::new(r"C:\SHOTS\A.PNG"))
            .unwrap();
        live.engine.file_changed(Path::new(SHOT_A)).unwrap();
        live.run_for(10_000);

        assert!(live.engine.search("alpha").unwrap().is_empty());
        assert_eq!(live.engine.status().live_pending, 0);
    }

    #[test]
    fn a_screenshot_being_read_when_it_is_removed_is_not_stored() {
        let dir = TempDir::new("lakta-remove-inflight");
        let live = live_with_files(&dir, &[]);
        live.disk.put(SHOT_A, 4000, T0);
        live.engine.file_changed(Path::new(SHOT_A)).unwrap();
        // Looked at twice, then handed to a worker.
        let mut job = None;
        for _ in 0..4 {
            live.advance(300);
            job = live.engine.next_job().unwrap().job;
            if job.is_some() {
                break;
            }
        }
        let job = job.expect("a job for the screenshot");
        // Not in the index yet, so remove it by recording it directly.
        live.engine
            .db
            .execute(
                "INSERT INTO removed_path (path) VALUES (?1)",
                [SHOT_A.to_lowercase()],
            )
            .unwrap();

        let outcomes = live
            .engine
            .complete_job(job.run(&live.engine.recognizer))
            .unwrap();

        assert!(outcomes.is_empty());
        assert!(live.engine.search("").unwrap().is_empty());
    }

    #[test]
    fn a_screenshot_removed_just_before_its_text_is_stored_stays_out() {
        // The removal commits on the tagger's connection after the engine
        // last looked at the list: the write itself must see it.
        let dir = TempDir::new("lakta-remove-race");
        let live = live_with_files(&dir, &[(SHOT_A, "alpha words")]);
        let a = id_of(&live.engine, SHOT_A);
        Tagger::open(&dir.join("lakta.db"))
            .unwrap()
            .remove_from_search(a)
            .unwrap();

        // `index_file` stores without looking at the list first.
        live.engine.index_file(Path::new(SHOT_A), T0).unwrap();

        assert!(live.engine.search("alpha").unwrap().is_empty());
    }

    #[test]
    fn a_new_file_saved_under_a_removed_screenshots_name_is_read() {
        // A tool that saves every capture under the same name: taking one
        // capture out of search must not hide all the later ones.
        let dir = TempDir::new("lakta-remove-reused");
        let live = live_with_files(&dir, &[(SHOT_A, "alpha words")]);
        let a = id_of(&live.engine, SHOT_A);
        Tagger::open(&dir.join("lakta.db"))
            .unwrap()
            .remove_from_search(a)
            .unwrap();

        live.disk.put(SHOT_A, 5000, T0 + 10);
        live.engine.file_changed(Path::new(SHOT_A)).unwrap();
        live.run_for(10_000);

        assert_eq!(paths(&live.engine.search("alpha").unwrap()), vec![SHOT_A]);
    }

    #[test]
    fn a_screenshot_removed_before_sizes_were_kept_stays_out() {
        // Version 9 remembered only the path.
        let dir = TempDir::new("lakta-engine-v9");
        let db = dir.join("lakta.db");
        Connection::open(&db)
            .unwrap()
            .execute_batch(&schema_v8().replace(
                "PRAGMA user_version = 8;",
                &format!(
                    "CREATE TABLE removed_path (path TEXT PRIMARY KEY NOT NULL);
                     INSERT INTO removed_path VALUES ('{}');
                     PRAGMA user_version = 9;",
                    SHOT_A.to_lowercase()
                ),
            ))
            .unwrap();
        let live = Live::at(
            &db,
            FakeOcr::new(&["en-US"]).reads(SHOT_A, "en-US", 0, "alpha words"),
        );

        live.disk.put(SHOT_A, 5000, T0 + 10);
        live.engine.reconcile(&folders(&[SHOTS])).unwrap();
        live.run_for(10_000);

        assert!(live.engine.search("alpha").unwrap().is_empty());
        let version: i64 = live
            .engine
            .db
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, 10);
    }

    #[test]
    fn skipping_a_folder_removes_what_is_inside_it_at_any_depth() {
        let dir = TempDir::new("lakta-scope-skip");
        let live = live_with_files(
            &dir,
            &[
                (SHOT_A, "alpha words"),
                (UMLAUT_SHOT, "beta words"),
                (r"C:\Shots\Ünï\deeper\three.png", "gamma words"),
                (r"C:\Shots\Ünï2\four.png", "delta words"),
            ],
        );

        // Letter case differs from the stored paths, including non-ASCII.
        let removed = live
            .engine
            .set_scope(None, &folders(&[r"c:\shots\ÜNÏ\"]))
            .unwrap();

        assert_eq!(removed, 2);
        let mut left = paths(&live.engine.search("words").unwrap());
        left.sort();
        assert_eq!(left, vec![r"C:\Shots\a.png", r"C:\Shots\Ünï2\four.png"]);
    }

    #[test]
    fn a_skipped_folders_files_are_ignored_by_events_and_by_reconcile() {
        let dir = TempDir::new("lakta-scope-ignore");
        let live = live_with_files(&dir, &[(SHOT_A, "alpha words")]);
        live.engine
            .set_scope(None, &folders(&[UMLAUT_DIR]))
            .unwrap();
        live.disk.put(UMLAUT_SHOT, 4000, T0);

        live.engine.file_changed(Path::new(UMLAUT_SHOT)).unwrap();
        live.engine
            .reconcile(&folders(&[UMLAUT_DIR, SHOTS]))
            .unwrap();
        live.run_for(10_000);

        assert_eq!(paths(&live.engine.search("").unwrap()), vec![SHOT_A]);
        assert_eq!(live.engine.status().live_pending, 0);
    }

    #[test]
    fn reading_again_is_allowed_once_a_folder_is_no_longer_skipped() {
        let dir = TempDir::new("lakta-scope-unskip");
        let live = live_with_files(&dir, &[]);
        live.disk.put(UMLAUT_SHOT, 4000, T0);
        live.engine
            .set_scope(None, &folders(&[UMLAUT_DIR]))
            .unwrap();
        live.engine.reconcile(&folders(&[UMLAUT_DIR])).unwrap();
        live.run_for(5000);
        assert!(live.engine.search("").unwrap().is_empty());

        live.engine.set_scope(None, &[]).unwrap();
        live.engine.reconcile(&folders(&[UMLAUT_DIR])).unwrap();
        live.run_for(5000);

        assert_eq!(paths(&live.engine.search("").unwrap()), vec![UMLAUT_SHOT]);
    }

    #[test]
    fn records_outside_the_watched_folders_are_removed() {
        let dir = TempDir::new("lakta-scope-watched");
        let live = live_with_files(
            &dir,
            &[
                (SHOT_A, "alpha words"),
                (OTHER_SHOT, "beta words"),
                (r"C:\Shots2\five.png", "gamma words"),
            ],
        );

        let removed = live
            .engine
            .set_scope(Some(&folders(&[r"c:\SHOTS"])), &[])
            .unwrap();

        // `C:\Shots2` only starts with the same letters: it is not inside.
        assert_eq!(removed, 2);
        assert_eq!(paths(&live.engine.search("words").unwrap()), vec![SHOT_A]);
    }

    #[test]
    fn nothing_watched_removes_everything() {
        let dir = TempDir::new("lakta-scope-none");
        let live = live_with_files(&dir, &[(SHOT_A, "alpha words")]);

        live.engine.set_scope(Some(&[]), &[]).unwrap();

        assert!(live.engine.search("").unwrap().is_empty());
    }

    #[test]
    fn a_file_waiting_to_be_read_in_a_newly_skipped_folder_is_dropped() {
        let dir = TempDir::new("lakta-scope-queued");
        let live = live_with_files(&dir, &[]);
        live.disk.put(UMLAUT_SHOT, 4000, T0);
        live.engine.file_changed(Path::new(UMLAUT_SHOT)).unwrap();

        live.engine
            .set_scope(None, &folders(&[UMLAUT_DIR]))
            .unwrap();
        live.run_for(10_000);

        assert!(live.engine.search("").unwrap().is_empty());
        assert_eq!(live.engine.status().live_pending, 0);
    }

    #[test]
    fn clearing_the_index_forgets_text_tags_and_sessions_but_keeps_the_removed_list() {
        let dir = TempDir::new("lakta-clear");
        let live = live_with_files(&dir, &[(SHOT_A, "alpha words"), (SHOT_B, "beta words")]);
        let (a, b) = (id_of(&live.engine, SHOT_A), id_of(&live.engine, SHOT_B));
        let tagger = Tagger::open(&dir.join("lakta.db")).unwrap();
        tagger.add(&[b], "Keeper").unwrap();
        tagger.remove_from_search(a).unwrap();
        live.engine
            .db
            .execute(
                "INSERT INTO game_session (exe, app, pid, started_at) VALUES ('a.exe', 'A', 1, 1)",
                [],
            )
            .unwrap();

        live.engine.clear_index().unwrap();

        assert!(live.engine.search("").unwrap().is_empty());
        assert!(live.engine.search("keeper").unwrap().is_empty());
        let count =
            |sql: &str| -> i64 { live.engine.db.query_row(sql, [], |row| row.get(0)).unwrap() };
        for table in [
            "screenshot",
            "tag",
            "screenshot_tag",
            "game_session",
            "search_index",
            "search_words",
        ] {
            assert_eq!(
                count(&format!("SELECT COUNT(*) FROM {table}")),
                0,
                "{table}"
            );
        }
        assert_eq!(count("SELECT COUNT(*) FROM removed_path"), 1);
    }

    #[test]
    fn after_clearing_a_reconcile_reads_everything_again_except_what_was_removed() {
        let dir = TempDir::new("lakta-clear-reread");
        let live = live_with_files(&dir, &[(SHOT_A, "alpha words"), (SHOT_B, "beta words")]);
        let a = id_of(&live.engine, SHOT_A);
        Tagger::open(&dir.join("lakta.db"))
            .unwrap()
            .remove_from_search(a)
            .unwrap();

        live.engine.clear_index().unwrap();
        live.engine.reconcile(&folders(&[SHOTS])).unwrap();
        live.run_for(10_000);

        assert_eq!(paths(&live.engine.search("words").unwrap()), vec![SHOT_B]);
        // The files on disk were never touched.
        assert!(live.disk.stat(Path::new(SHOT_A)).unwrap().is_some());
    }

    /// Records a row of `status`, as if read, with an app clue.
    fn put_row(engine: &Engine<FakeOcr>, path: &str, status: &str, exe: &str, app: &str, at: i64) {
        engine
            .db
            .execute(
                "INSERT INTO screenshot (path, text, words, width, height, captured_at, status,
                                         app_exe, app)
                 VALUES (?1, '', '[]', 1, 1, ?2, ?3, NULLIF(?4, ''), NULLIF(?5, ''))",
                params![path, at, status, exe, app],
            )
            .unwrap();
    }

    #[test]
    fn the_counts_say_how_many_can_be_searched_indexed_and_pending() {
        let dir = TempDir::new("lakta-counts");
        let engine = Engine::open(&dir.join("lakta.db"), FakeOcr::new(&[]), fixed_clock()).unwrap();
        for (name, status) in [
            ("a", "indexed"),
            ("b", "indexed"),
            ("c", "pending"),
            ("d", "failed"),
            ("e", "skipped_cloud"),
        ] {
            put_row(&engine, &format!(r"C:\Shots\{name}.png"), status, "", "", 1);
        }

        let counts = Searcher::open(&dir.join("lakta.db"), fixed_clock())
            .unwrap()
            .counts()
            .unwrap();

        assert_eq!(
            (counts.searchable, counts.indexed, counts.pending),
            (3, 2, 1)
        );
    }

    #[test]
    fn the_apps_seen_are_distinct_newest_first_with_their_latest_name() {
        let dir = TempDir::new("lakta-apps");
        let engine = Engine::open(&dir.join("lakta.db"), FakeOcr::new(&[]), fixed_clock()).unwrap();
        put_row(&engine, r"C:\S\1.png", "indexed", "Arena.exe", "Arena", 100);
        put_row(
            &engine,
            r"C:\S\2.png",
            "indexed",
            "arena.EXE",
            "Arena Reloaded",
            300,
        );
        put_row(
            &engine,
            r"C:\S\3.png",
            "indexed",
            "chrome.exe",
            "Google Chrome",
            200,
        );
        put_row(&engine, r"C:\S\4.png", "indexed", "", "", 900);
        engine
            .db
            .execute(
                "INSERT INTO game_session (exe, app, pid, started_at)
                 VALUES ('Chess.exe', 'Chess Tactics', 1, 250)",
                [],
            )
            .unwrap();

        let apps = Searcher::open(&dir.join("lakta.db"), fixed_clock())
            .unwrap()
            .apps_seen(40)
            .unwrap();

        let seen: Vec<(&str, &str)> = apps
            .iter()
            .map(|seen| (seen.exe.as_str(), seen.app.as_str()))
            .collect();
        assert_eq!(
            seen,
            vec![
                ("arena.EXE", "Arena Reloaded"),
                ("Chess.exe", "Chess Tactics"),
                ("chrome.exe", "Google Chrome")
            ]
        );
    }

    #[test]
    fn the_apps_seen_leave_out_lakta_the_shell_and_overlays_and_stop_at_the_limit() {
        let dir = TempDir::new("lakta-apps-ignored");
        let engine = Engine::open(&dir.join("lakta.db"), FakeOcr::new(&[]), fixed_clock()).unwrap();
        for (i, exe) in [
            "lakta-app.exe",
            "Explorer.exe",
            "GameBar.exe",
            "SnippingTool.exe",
            "one.exe",
            "two.exe",
            "three.exe",
        ]
        .iter()
        .enumerate()
        {
            put_row(
                &engine,
                &format!(r"C:\S\{i}.png"),
                "indexed",
                exe,
                "App",
                i as i64,
            );
        }
        let searcher = Searcher::open(&dir.join("lakta.db"), fixed_clock()).unwrap();

        let all: Vec<String> = searcher
            .apps_seen(40)
            .unwrap()
            .into_iter()
            .map(|seen| seen.exe)
            .collect();
        assert_eq!(all, vec!["three.exe", "two.exe", "one.exe"]);
        assert_eq!(searcher.apps_seen(2).unwrap().len(), 2);
    }

    #[test]
    fn clearing_drops_work_that_was_waiting() {
        let dir = TempDir::new("lakta-clear-queue");
        let live = live_with_files(&dir, &[]);
        live.disk.put(SHOT_A, 4000, T0);
        live.engine.file_changed(Path::new(SHOT_A)).unwrap();

        live.engine.clear_index().unwrap();
        live.run_for(5000);

        assert!(live.engine.search("").unwrap().is_empty());
        assert_eq!(live.engine.status().live_pending, 0);
    }
}
