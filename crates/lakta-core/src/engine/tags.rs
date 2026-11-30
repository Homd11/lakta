//! Tags: words the user attaches to screenshots. They are the one thing in
//! the index that can't be rebuilt by reading the files again.

use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use super::{EngineError, Result, SCHEMA_VERSION, search};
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
