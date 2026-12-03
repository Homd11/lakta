//! Tags: words the user attaches to screenshots. They are the one thing in
//! the index that can't be rebuilt by reading the files again.

use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use super::{EngineError, Hit, Result, SCHEMA_VERSION, search};
use crate::normalize::normalize;

/// Longest tag, in characters.
const MAX_TAG_CHARS: usize = 40;
/// Most suggestions returned.
const MAX_SUGGESTIONS: i64 = 8;

/// Version 7 to 8, in place: tags.
pub(super) const MIGRATE_7_TO_8: &str = "
    CREATE TABLE tag (
        id      INTEGER PRIMARY KEY,
        -- Normalized, so Ace and ace are one tag.
        name    TEXT NOT NULL UNIQUE,
        -- The spelling typed first.
        display TEXT NOT NULL
    );
    -- Rows are listed in rowid order: the order the tags were added.
    CREATE TABLE screenshot_tag (
        screenshot_id INTEGER NOT NULL,
        tag_id        INTEGER NOT NULL,
        PRIMARY KEY (screenshot_id, tag_id)
    );
    CREATE INDEX screenshot_tag_tag ON screenshot_tag (tag_id);
";

/// A tag's display spelling and its normalized name.
fn clean(tag: &str) -> Result<(String, String)> {
    let display = tag.split_whitespace().collect::<Vec<_>>().join(" ");
    let length = display.chars().count();
    let name = normalize(&display);
    if length == 0 || length > MAX_TAG_CHARS || name.trim().is_empty() {
        return Err(EngineError::BadTag);
    }
    Ok((display, name))
}

/// The display names of `id`'s tags, in the order they were added.
pub(super) fn display_names(db: &Connection, id: i64) -> Result<Vec<String>> {
    let mut statement = db.prepare_cached(
        "SELECT t.display FROM screenshot_tag st JOIN tag t ON t.id = st.tag_id
         WHERE st.screenshot_id = ?1 ORDER BY st.rowid",
    )?;
    let rows = statement.query_map([id], |row| row.get(0))?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

/// The normalized tag names of `id`, as stored in the search tables.
pub(super) fn searchable(db: &Connection, id: i64) -> Result<String> {
    let mut statement = db.prepare_cached(
        "SELECT t.name FROM screenshot_tag st JOIN tag t ON t.id = st.tag_id
         WHERE st.screenshot_id = ?1 ORDER BY st.rowid",
    )?;
    let names: Vec<String> = statement
        .query_map([id], |row| row.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    Ok(names.join(" "))
}

/// Drops `id`'s tag links, and tags that no screenshot has left.
pub(super) fn forget(db: &Connection, id: i64) -> Result<()> {
    db.execute("DELETE FROM screenshot_tag WHERE screenshot_id = ?1", [id])?;
    db.execute(
        "DELETE FROM tag WHERE id NOT IN (SELECT tag_id FROM screenshot_tag)",
        [],
    )?;
    Ok(())
}

/// Brings the tags column of both search tables in line with the links.
fn rewrite_search_rows(db: &Connection, id: i64) -> Result<()> {
    let tags = searchable(db, id)?;
    for table in ["search_index", "search_words"] {
        db.execute(
            &format!("UPDATE {table} SET tags = ?2 WHERE rowid = ?1"),
            params![id, tags],
        )?;
    }
    Ok(())
}

/// A game session, as the review shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameSession {
    pub id: i64,
    /// The game's friendly name.
    pub app: String,
    pub exe: String,
    /// Unix seconds; `ended_at` is `None` while the game still runs.
    pub started_at: i64,
    pub ended_at: Option<i64>,
}

/// What the tag review window shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Review {
    pub session: GameSession,
    /// The session's screenshots, oldest first.
    pub shots: Vec<Hit>,
    /// Tags to offer: at most 8.
    pub suggestions: Vec<String>,
}

/// Adds and removes tags. The window edits tags while the indexer owns the
/// engine, so this has a read-write connection of its own; SQLite's WAL lets
/// the two take turns writing.
pub struct Tagger {
    db: Connection,
}

impl Tagger {
    /// Opens the existing index at `path`. It must be at this build's schema
    /// (the engine migrates it), and is never created or changed here.
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        db.busy_timeout(search::BUSY_TIMEOUT)?;
        search::check_not_newer(&db)?;
        let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version != SCHEMA_VERSION {
            return Err(EngineError::NotReady);
        }
        Ok(Self { db })
    }

    /// Tags each of `ids` with `tag`. Returns the screenshots that gained it,
    /// with all their tags (display spellings, in the order added).
    pub fn add(&self, ids: &[i64], tag: &str) -> Result<Vec<(i64, Vec<String>)>> {
        let (display, name) = clean(tag)?;
        let tx = self.db.unchecked_transaction()?;
        self.db.execute(
            "INSERT OR IGNORE INTO tag (name, display) VALUES (?1, ?2)",
            params![name, display],
        )?;
        let tag_id: i64 =
            self.db
                .query_row("SELECT id FROM tag WHERE name = ?1", [&name], |row| {
                    row.get(0)
                })?;
        let mut changed = Vec::new();
        for &id in ids {
            let exists = self
                .db
                .query_row("SELECT 1 FROM screenshot WHERE id = ?1", [id], |_| Ok(()))
                .optional()?;
            if exists.is_none() {
                continue;
            }
            let added = self.db.execute(
                "INSERT OR IGNORE INTO screenshot_tag (screenshot_id, tag_id) VALUES (?1, ?2)",
                params![id, tag_id],
            )?;
            if added > 0 {
                changed.push(id);
            }
        }
        // A tag nobody got (every id unknown) must not linger.
        self.db.execute(
            "DELETE FROM tag WHERE id = ?1 AND id NOT IN (SELECT tag_id FROM screenshot_tag)",
            [tag_id],
        )?;
        self.finish(tx, changed)
    }

    /// Takes `tag` off each of `ids`. Returns the screenshots that lost it,
    /// with their remaining tags.
    pub fn remove(&self, ids: &[i64], tag: &str) -> Result<Vec<(i64, Vec<String>)>> {
        let (_, name) = clean(tag)?;
        let tx = self.db.unchecked_transaction()?;
        let mut changed = Vec::new();
        for &id in ids {
            let removed = self.db.execute(
                "DELETE FROM screenshot_tag WHERE screenshot_id = ?1
                 AND tag_id = (SELECT id FROM tag WHERE name = ?2)",
                params![id, name],
            )?;
            if removed > 0 {
                changed.push(id);
            }
        }
        self.db.execute(
            "DELETE FROM tag WHERE id NOT IN (SELECT tag_id FROM screenshot_tag)",
            [],
        )?;
        self.finish(tx, changed)
    }

    /// Rewrites the search rows of the changed screenshots and reports them.
    fn finish(
        &self,
        tx: rusqlite::Transaction<'_>,
        changed: Vec<i64>,
    ) -> Result<Vec<(i64, Vec<String>)>> {
        let mut report = Vec::new();
        for id in changed {
            rewrite_search_rows(&self.db, id)?;
            report.push((id, display_names(&self.db, id)?));
        }
        tx.commit()?;
        Ok(report)
    }

    /// The tags used most with the app of screenshot `id`, most used first,
    /// at most 8. Without an app, or when its screenshots have no tags, the
    /// most used tags overall.
    pub fn suggestions(&self, id: i64) -> Result<Vec<String>> {
        let exe: Option<String> = self
            .db
            .query_row(
                "SELECT app_exe FROM screenshot WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        if let Some(exe) = exe {
            let for_app = self.top_tags(Some(&exe))?;
            if !for_app.is_empty() {
                return Ok(for_app);
            }
        }
        self.top_tags(None)
    }

    /// Screenshot `id` as a hit, with its tags, for the quick-tag box. Works
    /// for one still waiting for its text; `None` for an unknown or failed one.
    pub fn shot(&self, id: i64) -> Result<Option<Hit>> {
        let row = self
            .db
            .query_row(
                "SELECT path, width, height, captured_at, app, title FROM screenshot
                 WHERE id = ?1 AND status IN ('indexed', 'pending')",
                [id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, u32>(1)?,
                        row.get::<_, u32>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, Option<String>>(5)?,
                    ))
                },
            )
            .optional()?;
        let Some((path, width, height, captured_at, app, title)) = row else {
            return Ok(None);
        };
        Ok(Some(Hit {
            id,
            path: path.into(),
            width,
            height,
            marks: None,
            snippet: None,
            highlights: Vec::new(),
            captured_at,
            app,
            title,
            title_highlights: Vec::new(),
            tags: display_names(&self.db, id)?,
        }))
    }

    /// The game session `id`, or with `None` the latest one that has a
    /// screenshot, with its screenshots (oldest first, with their tags) and
    /// the tags to suggest. `None` when there is no such session. Screenshots
    /// that failed to read are left out: there is nothing to show of them.
    pub fn review_session(&self, id: Option<i64>) -> Result<Option<Review>> {
        const COLUMNS: &str =
            "SELECT g.id, g.app, g.exe, g.started_at, g.ended_at FROM game_session g";
        let map = |row: &rusqlite::Row<'_>| {
            Ok(GameSession {
                id: row.get(0)?,
                app: row.get(1)?,
                exe: row.get(2)?,
                started_at: row.get(3)?,
                ended_at: row.get(4)?,
            })
        };
        let session = match id {
            Some(id) => self
                .db
                .query_row(&format!("{COLUMNS} WHERE g.id = ?1"), [id], map)
                .optional()?,
            None => self
                .db
                .query_row(
                    &format!(
                        "{COLUMNS} WHERE EXISTS (SELECT 1 FROM screenshot s
                             WHERE s.game_session_id = g.id
                               AND s.status IN ('indexed', 'pending'))
                         ORDER BY g.started_at DESC, g.id DESC LIMIT 1"
                    ),
                    [],
                    map,
                )
                .optional()?,
        };
        let Some(session) = session else {
            return Ok(None);
        };
        let mut statement = self.db.prepare(
            "SELECT id, path, width, height, captured_at, app, title FROM screenshot
             WHERE game_session_id = ?1 AND status IN ('indexed', 'pending')
             ORDER BY captured_at, id",
        )?;
        let rows = statement.query_map([session.id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, u32>(2)?,
                row.get::<_, u32>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
            ))
        })?;
        let mut shots = Vec::new();
        for row in rows {
            let (id, path, width, height, captured_at, app, title) = row?;
            shots.push(Hit {
                id,
                path: path.into(),
                width,
                height,
                marks: None,
                snippet: None,
                highlights: Vec::new(),
                captured_at,
                app,
                title,
                title_highlights: Vec::new(),
                tags: display_names(&self.db, id)?,
            });
        }
        let mut suggestions = self.top_tags(Some(&session.exe))?;
        if suggestions.is_empty() {
            suggestions = self.top_tags(None)?;
        }
        Ok(Some(Review {
            session,
            shots,
            suggestions,
        }))
    }

    /// Records that the user has been through session `id`. An unknown id
    /// changes nothing.
    pub fn mark_reviewed(&self, id: i64) -> Result<()> {
        self.db
            .execute("UPDATE game_session SET reviewed = 1 WHERE id = ?1", [id])?;
        Ok(())
    }

    fn top_tags(&self, exe: Option<&str>) -> Result<Vec<String>> {
        let mut statement = self.db.prepare(
            "SELECT t.display FROM tag t
             JOIN screenshot_tag st ON st.tag_id = t.id
             JOIN screenshot s ON s.id = st.screenshot_id
             WHERE ?1 IS NULL OR s.app_exe = ?1 COLLATE NOCASE
             GROUP BY t.id ORDER BY COUNT(*) DESC, t.name LIMIT ?2",
        )?;
        let rows = statement.query_map(params![exe, MAX_SUGGESTIONS], |row| row.get(0))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
}

impl Tagger {
    /// Takes screenshot `id` out of search for good: its record, text and
    /// tags go, and its path is remembered so it isn't read again. The file
    /// is untouched. Returns the path, or `None` if `id` isn't there.
    pub fn remove_from_search(&self, id: i64) -> Result<Option<std::path::PathBuf>> {
        let path: Option<String> = self
            .db
            .query_row("SELECT path FROM screenshot WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .optional()?;
        let Some(path) = path else {
            return Ok(None);
        };
        let tx = self.db.unchecked_transaction()?;
        // With the file's size and time: a different file saved later under
        // the same name is a new screenshot, and is read.
        self.db.execute(
            "INSERT INTO removed_path (path, size, modified)
             SELECT ?1, size, modified FROM screenshot WHERE id = ?2
             ON CONFLICT (path) DO UPDATE SET
                 size = excluded.size, modified = excluded.modified",
            params![super::live::key(Path::new(&path)), id],
        )?;
        for table in ["search_index", "search_words"] {
            self.db
                .execute(&format!("DELETE FROM {table} WHERE rowid = ?1"), [id])?;
        }
        forget(&self.db, id)?;
        self.db
            .execute("DELETE FROM screenshot WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(Some(path.into()))
    }
}
