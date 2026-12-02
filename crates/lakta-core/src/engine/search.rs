//! Searching the index, on any connection: the engine's own, or a read-only
//! one (`Searcher`) so typing never waits behind indexing.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params_from_iter};

use super::{
    Boundary, Clock, Hit, MAX_RESULTS, Result, is_word_start_term, line_highlights, matching_line,
    occurrences, rank, text_highlights,
};
use crate::normalize::normalize;
use crate::ocr_merge::Word;
use crate::query::{Query, parse};

/// How long a connection waits for the other one's write lock.
pub(super) const BUSY_TIMEOUT: Duration = Duration::from_secs(2);

/// How many hits of a search come with their word marks already; the rest
/// are fetched with `Searcher::marks` when they scroll into view.
const INLINE_MARKS: usize = 40;

/// Fails if the index was made by a newer Lakta, whose tables this build
/// can't know how to read or keep intact.
pub(super) fn check_not_newer(db: &Connection) -> Result<()> {
    let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version > super::SCHEMA_VERSION {
        return Err(super::EngineError::NewerVersion(version));
    }
    Ok(())
}

/// A screenshot's whole OCR text and where a query matches in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkedText {
    pub text: String,
    /// Character ranges (start inclusive, end exclusive) in `text`.
    pub highlights: Vec<(usize, usize)>,
}

/// An indexed screenshot's file and size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screenshot {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    /// The file's modified time when it was read, in Unix milliseconds.
    pub modified: i64,
}

/// Searches the index on its own read-only connection.
pub struct Searcher {
    db: Connection,
    clock: Box<dyn Clock + Send>,
}

impl Searcher {
    /// Opens the existing index at `path` read-only. Fails, creating nothing,
    /// when there is no index yet.
    pub fn open(path: &Path, clock: impl Clock + Send + 'static) -> Result<Self> {
        let db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        db.busy_timeout(BUSY_TIMEOUT)?;
        check_not_newer(&db)?;
        Ok(Self {
            db,
            clock: Box::new(clock),
        })
    }

    /// Screenshots matching what the user typed, best first (at most 200).
    /// Matches and ranks exactly like `Engine::search`.
    pub fn search(&self, text: &str) -> Result<Vec<Hit>> {
        search(&self.db, &*self.clock, text, MAX_RESULTS)
    }

    /// The newest indexed screenshots, at most `limit`, with empty marks.
    pub fn recent(&self, limit: usize) -> Result<Vec<Hit>> {
        search(&self.db, &*self.clock, "", limit as i64)
    }

    /// Where the words matching `text` sit in each of the screenshots `ids`,
    /// as `[x, y, w, h]` fractions of the image. Ids that are not indexed are
    /// left out.
    pub fn marks(&self, text: &str, ids: &[i64]) -> Result<Vec<(i64, Vec<[f32; 4]>)>> {
        marks(&self.db, &*self.clock, text, ids)
    }

    /// An indexed screenshot's whole OCR text, with every match of `query`
    /// as character ranges, for the preview. `None` when it isn't indexed.
    pub fn text(&self, id: i64, query: &str) -> Result<Option<MarkedText>> {
        let text: Option<String> = self
            .db
            .query_row(
                "SELECT text FROM screenshot WHERE id = ?1 AND status = 'indexed'",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        let query = parse(query, self.clock.now(), |t| self.clock.utc_offset_at(t));
        Ok(text.map(|text| MarkedText {
            highlights: text_highlights(&text, &query),
            text,
        }))
    }

    /// The file behind an indexed screenshot, or `None`: the app serves only
    /// files that are in the index.
    pub fn screenshot(&self, id: i64) -> Result<Option<Screenshot>> {
        Ok(self
            .db
            .query_row(
                "SELECT path, width, height, modified FROM screenshot
                 WHERE id = ?1 AND status IN ('indexed', 'pending')",
                [id],
                |row| {
                    Ok(Screenshot {
                        path: PathBuf::from(row.get::<_, String>(0)?),
                        width: row.get(1)?,
                        height: row.get(2)?,
                        modified: row.get(3)?,
                    })
                },
            )
            .optional()?)
    }
}

/// Every term must match: Latin terms of 3+ characters at the start of a
/// word, other long terms (Arabic, digits) anywhere, short ones as whole
/// words. Date words filter by when the screenshot was taken. An empty query
/// lists recent screenshots.
pub(super) fn search(
    db: &Connection,
    clock: &dyn Clock,
    text: &str,
    limit: i64,
) -> Result<Vec<Hit>> {
    let query = parse(text, clock.now(), |t| clock.utc_offset_at(t));
    let (latin, other): (Vec<String>, Vec<String>) = query
        .long_terms
        .iter()
        .cloned()
        .partition(|term| is_word_start_term(term));
    // The whole-word index answers Latin prefixes and short terms; the
    // trigram index answers everything else.
    let words_expression = words_expression(&latin, &query.short_terms);

    let mut values: Vec<Value> = Vec::new();
    let mut sql = String::from(
        "SELECT s.id, s.path, s.text, s.captured_at, s.width, s.height, s.app, s.title ",
    );
    let order;
    if !other.is_empty() {
        sql.push_str(
            "FROM search_index JOIN screenshot s ON s.id = search_index.rowid
             WHERE search_index MATCH ? AND s.status IN ('indexed', 'pending')",
        );
        values.push(super::fts_expression(&other).into());
        order = rank("search_index");
        if let Some(expression) = &words_expression {
            sql.push_str(
                " AND s.id IN (SELECT rowid FROM search_words WHERE search_words MATCH ?)",
            );
            values.push(expression.clone().into());
        }
    } else if let Some(expression) = &words_expression {
        sql.push_str(
            "FROM search_words JOIN screenshot s ON s.id = search_words.rowid
             WHERE search_words MATCH ? AND s.status IN ('indexed', 'pending')",
        );
        values.push(expression.clone().into());
        order = rank("search_words");
    } else {
        // Files that failed to read have a record but nothing to show; ones
        // still waiting for their text (taken in a game) are shown.
        sql.push_str("FROM screenshot s WHERE s.status IN ('indexed', 'pending')");
        order = String::new();
    }
    if let Some(range) = query.range {
        sql.push_str(" AND s.captured_at >= ? AND s.captured_at < ?");
        values.push(range.start.into());
        values.push(range.end.into());
    }
    if order.is_empty() {
        sql.push_str(" ORDER BY s.captured_at DESC");
    } else {
        sql.push_str(&format!(" ORDER BY {order}, s.captured_at DESC"));
    }
    sql.push_str(" LIMIT ?");
    values.push(limit.into());

    let mut statement = db.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(values), |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, i64>(3)?,
            row.get::<_, u32>(4)?,
            row.get::<_, u32>(5)?,
            row.get::<_, Option<String>>(6)?,
            row.get::<_, Option<String>>(7)?,
        ))
    })?;

    let mut hits = Vec::new();
    for row in rows {
        let (id, path, text, captured_at, width, height, app, title) = row?;
        let title_highlights = title
            .as_deref()
            .map_or_else(Vec::new, |title| line_highlights(title, &query));
        let (snippet, highlights) = match matching_line(&text, &query) {
            Some((line, highlights)) => (Some(line), highlights),
            None => (None, Vec::new()),
        };
        hits.push(Hit {
            id,
            path: PathBuf::from(path),
            width,
            height,
            marks: None,
            snippet,
            highlights,
            captured_at,
            app,
            title,
            title_highlights,
            tags: super::tags::display_names(db, id)?,
        });
    }

    // Marks for the first hits now; the rest on request. Without terms there
    // is nothing to mark.
    let inline = if query.long_terms.is_empty() && query.short_terms.is_empty() {
        hits.len()
    } else {
        INLINE_MARKS.min(hits.len())
    };
    for hit in &mut hits[..inline] {
        hit.marks = Some(marks_of_screenshot(db, &query, hit.id)?);
    }
    Ok(hits)
}

/// The FTS5 expression for the whole-word index: Latin terms as prefixes
/// (the start of a word), short terms exactly.
fn words_expression(prefixes: &[String], whole: &[String]) -> Option<String> {
    let quote = |term: &String| format!("\"{}\"", term.replace('"', "\"\""));
    let parts: Vec<String> = prefixes
        .iter()
        .map(|term| format!("{}*", quote(term)))
        .chain(whole.iter().map(quote))
        .collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

pub(super) fn marks(
    db: &Connection,
    clock: &dyn Clock,
    text: &str,
    ids: &[i64],
) -> Result<Vec<(i64, Vec<[f32; 4]>)>> {
    let query = parse(text, clock.now(), |t| clock.utc_offset_at(t));
    let mut found = Vec::new();
    for &id in ids {
        let exists = db
            .query_row(
                "SELECT 1 FROM screenshot WHERE id = ?1 AND status = 'indexed'",
                [id],
                |_| Ok(()),
            )
            .optional()?;
        if exists.is_some() {
            found.push((id, marks_of_screenshot(db, &query, id)?));
        }
    }
    Ok(found)
}

/// The boxes of the words of screenshot `id` that match `query`.
fn marks_of_screenshot(db: &Connection, query: &Query, id: i64) -> Result<Vec<[f32; 4]>> {
    if query.long_terms.is_empty() && query.short_terms.is_empty() {
        return Ok(Vec::new());
    }
    // The indexer may remove the row between the search and this lookup (a
    // screenshot deleted while the user types): no marks, not a failed search.
    let row: Option<(String, f32, f32)> = db
        .query_row(
            "SELECT words, width, height FROM screenshot WHERE id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((words, width, height)) = row else {
        return Ok(Vec::new());
    };
    if width <= 0.0 || height <= 0.0 {
        return Ok(Vec::new());
    }
    let words: Vec<Word> = serde_json::from_str(&words)?;
    let fraction = |value: f32, whole: f32| (value / whole).clamp(0.0, 1.0);
    Ok(words
        .iter()
        .filter(|word| word_matches(&word.text, query))
        .map(|word| {
            let rect = word.rect;
            [
                fraction(rect.x, width),
                fraction(rect.y, height),
                fraction(rect.width, width),
                fraction(rect.height, height),
            ]
        })
        .collect())
}

/// Whether one OCR word matches any term, by the same rules as a line. The
/// word may carry punctuation (`invoice:`), so terms match inside it.
fn word_matches(word: &str, query: &Query) -> bool {
    let chars: Vec<char> = normalize(word).chars().collect();
    query.long_terms.iter().any(|term| {
        let boundary = if is_word_start_term(term) {
            Boundary::WordStart
        } else {
            Boundary::Anywhere
        };
        !occurrences(&chars, term, boundary).is_empty()
    }) || query
        .short_terms
        .iter()
        .any(|term| !occurrences(&chars, term, Boundary::WholeWord).is_empty())
}

/// How many screenshots the index holds, by state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexCounts {
    /// Rows a search can find: indexed plus pending.
    pub searchable: usize,
    pub indexed: usize,
    /// Recorded while a game was in front; their text comes later.
    pub pending: usize,
}

/// An app seen in game sessions or in screenshots' app clue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenApp {
    pub exe: String,
    /// Its latest friendly name.
    pub app: String,
}

impl Searcher {
    /// How many screenshots there are, by state.
    pub fn counts(&self) -> Result<IndexCounts> {
        let count = |status: &str| -> Result<usize> {
            Ok(self.db.query_row(
                "SELECT COUNT(*) FROM screenshot WHERE status = ?1",
                [status],
                |row| row.get::<_, i64>(0),
            )? as usize)
        };
        let (indexed, pending) = (count("indexed")?, count("pending")?);
        Ok(IndexCounts {
            searchable: indexed + pending,
            indexed,
            pending,
        })
    }

    /// The apps seen in game sessions or in screenshots' app clue, most
    /// recently seen first, at most `limit`. One entry per exe (letter case
    /// ignored), with its latest friendly name. Lakta, the shell and the
    /// screenshot tools are left out.
    pub fn apps_seen(&self, limit: usize) -> Result<Vec<SeenApp>> {
        let mut rows: Vec<(i64, SeenApp)> = Vec::new();
        for sql in [
            "SELECT app_exe, app, MAX(captured_at) FROM screenshot
             WHERE app_exe IS NOT NULL AND app_exe != '' AND app IS NOT NULL
             GROUP BY lower(app_exe)",
            "SELECT exe, app, MAX(started_at) FROM game_session WHERE exe != ''
             GROUP BY lower(exe)",
        ] {
            let mut statement = self.db.prepare(sql)?;
            let found = statement.query_map([], |row| {
                Ok((
                    row.get::<_, i64>(2)?,
                    SeenApp {
                        exe: row.get(0)?,
                        app: row.get(1)?,
                    },
                ))
            })?;
            for row in found {
                rows.push(row?);
            }
        }
        // Newest first, so the first of each exe is the one to keep.
        rows.sort_by_key(|row| std::cmp::Reverse(row.0));
        let mut seen: Vec<SeenApp> = Vec::new();
        for (_, app) in rows {
            let known = seen
                .iter()
                .any(|other| other.exe.to_lowercase() == app.exe.to_lowercase());
            if !known && !super::clue::is_ignored_exe(&app.exe) {
                seen.push(app);
            }
        }
        seen.truncate(limit);
        Ok(seen)
    }
}
