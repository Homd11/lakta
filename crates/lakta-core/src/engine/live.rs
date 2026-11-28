//! Live indexing: reacting to files that appear, change or disappear, and
//! catching up on what happened while Lakta was off.
//!
//! The engine never touches the file system itself. It asks a `FileProbe`,
//! and it never sleeps: work that has to wait (a file still being written)
//! is queued with a due time, and `process_due` does whatever the `Clock` says
//! is due.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, params};

use super::{Engine, EngineError, Result, TextRecognizer, name_and_folder, normalize};
use crate::files::{is_cloud_only, is_indexable_image};

/// How long to wait between two looks at a new file. A screenshot is a
/// few hundred KB and lands in well under this, so one wait is normally all
/// it costs; it keeps a new file well inside the 3-second target (this wait,
/// the OCR itself, and the caller's polling tick).
const STABLE_INTERVAL_MS: i64 = 250;

/// How long a file may keep changing before Lakta gives up on it. A file that
/// is still being written is looked at every `STABLE_INTERVAL_MS` (so it's
/// read right after the writer stops, without using up retries); this only
/// bounds files that never settle, such as a log renamed to `.png`.
const MAX_CHANGING_MS: i64 = 60_000;

/// How long to wait after a failed read (a file Windows can't decode yet),
/// indexed by how many reads have failed so far minus one. Doubling covers
/// a slow disk without hammering it.
/// One failure past the last step and the file is marked `failed` (six
/// attempts, roughly 8 seconds); the next startup tries it again.
const RETRY_BACKOFF_MS: [i64; 5] = [250, 500, 1000, 2000, 4000];

/// How long a removal waits before it runs. A rename shows up as "old name
/// gone" first and "new name appeared" second; the new name then needs its
/// readiness look (`STABLE_INTERVAL_MS`) and a hash before the old record can
/// follow it. Removing the record sooner would throw its OCR text away. This
/// is several times that, to cover a polling tick and a slow disk.
const REMOVE_GRACE_MS: i64 = 3_000;

/// What the file system says about one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStat {
    /// Size in bytes.
    pub size: u64,
    /// Last-modified time, in Unix milliseconds (so a same-size rewrite
    /// within one second still looks different).
    pub modified: i64,
    /// Windows attribute bits (`FILE_ATTRIBUTE_*`).
    pub attributes: u32,
}

/// The file-system port. Implementations must never open or read a file:
/// reading a cloud-only file would download it.
pub trait FileProbe {
    /// The file's size, times and attributes. `Ok(None)` means it doesn't exist;
    /// any other failure is an `Err`, which is *not* evidence of deletion.
    fn stat(&self, path: &Path) -> std::result::Result<Option<FileStat>, String>;
    /// The files directly inside `folder` (not its subfolders), or why the
    /// folder couldn't be listed.
    fn list(&self, folder: &Path) -> std::result::Result<Vec<PathBuf>, String>;
    /// A hash of the file's bytes, equal for equal contents. The only probe
    /// method that reads a file, so it is only called for local files that
    /// are about to be indexed or matched, never for cloud-only ones.
    fn content_hash(&self, path: &Path) -> std::result::Result<String, String>;
}

/// What `process_due` did to a file, so callers can report it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The file was read and is now searchable.
    Indexed(PathBuf),
    /// The file is gone and its record was removed.
    Removed(PathBuf),
    /// The file was renamed or moved. Its record (text and all) followed it,
    /// with no new OCR.
    Moved { from: PathBuf, to: PathBuf },
    /// The file is cloud-only: recorded but never read, until it is local.
    SkippedCloud(PathBuf),
    /// The file couldn't be read after every retry; the next `reconcile`
    /// tries again.
    Failed { path: PathBuf, message: String },
}

/// Pending work, keyed by lower-cased path (Windows paths ignore case).
pub(super) type Queue = BTreeMap<String, Task>;

pub(super) struct Task {
    path: PathBuf,
    action: Action,
    /// When it's due, in Unix milliseconds.
    due: i64,
    /// Startup catch-up work waits behind live events.
    backlog: bool,
    /// Size and modified time at the last look; the file is ready when two
    /// looks agree.
    seen: Option<(u64, i64)>,
    /// When it was first queued, in Unix milliseconds.
    started: i64,
    failures: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Index,
    Remove,
}

/// The probe of an engine nobody gave one: no files anywhere.
pub(super) struct NoFiles;

impl FileProbe for NoFiles {
    fn stat(&self, _path: &Path) -> std::result::Result<Option<FileStat>, String> {
        Ok(None)
    }

    fn list(&self, _folder: &Path) -> std::result::Result<Vec<PathBuf>, String> {
        Err("no file system attached".to_owned())
    }

    fn content_hash(&self, _path: &Path) -> std::result::Result<String, String> {
        Err("no file system attached".to_owned())
    }
}

fn key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// A folder path compared the way Windows does: no case, no trailing slash.
fn folder_key(path: &Path) -> String {
    key(path).trim_end_matches(['\\', '/']).to_owned()
}

impl<R: TextRecognizer> Engine<R> {
    /// A file appeared or changed (or the OS said something happened to it).
    ///
    /// Cheap: it only queues the file. Nothing is read until `process_due`.
    /// A file whose size and modified time match what was indexed is
    /// ignored, which is what makes attribute-only events (OneDrive pinning
    /// and syncing) free.
    pub fn file_changed(&self, path: &Path) -> Result<()> {
        self.queue_change(path, false)
    }

    /// A file was deleted or renamed away.
    ///
    /// If it turns out to still exist, this is treated as a change instead.
    pub fn file_removed(&self, path: &Path) -> Result<()> {
        if !is_indexable_image(path) {
            return Ok(());
        }
        match self.probe.stat(path) {
            Ok(Some(_)) => self.queue_change(path, false),
            Ok(None) => self.queue_removal(path),
            Err(_) => Ok(()),
        }
    }

    /// Startup catch-up for `folders` (each watched non-recursively).
    ///
    /// Queues files that are new, changed since they were indexed, or
    /// failed last time, and removal of stored files that no longer exist.
    /// A folder that can't be listed (an unplugged drive) is left alone
    /// rather than treated as empty. This work waits behind live events.
    pub fn reconcile(&self, folders: &[PathBuf]) -> Result<()> {
        for folder in folders {
            let Ok(files) = self.probe.list(folder) else {
                continue;
            };
            for path in files {
                self.queue_change(&path, true)?;
            }
            let wanted = folder_key(folder);
            for path in self.stored_paths()? {
                let inside = path
                    .parent()
                    .is_some_and(|parent| folder_key(parent) == wanted);
                if inside && matches!(self.probe.stat(&path), Ok(None)) {
                    self.queue_removal(&path)?;
                }
            }
        }
        Ok(())
    }

    /// Does the work whose time has come, as the `Clock` tells it.
    ///
    /// Live files come before the startup backlog, and at most one file is
    /// read per call, so the caller can feed in new events between files.
    /// Returns what happened, for reporting.
    pub fn process_due(&self) -> Result<Vec<Outcome>> {
        let now = self.clock.now_millis();
        // Removals sort last, and below also wait until no file is waiting to
        // be indexed: a file renamed while Lakta was off is only recognised
        // once its new name has been looked at, and that must come first.
        let mut due: Vec<(bool, bool, i64, String)> = self
            .queue
            .borrow()
            .iter()
            .filter(|(_, task)| task.due <= now)
            .map(|(key, task)| {
                (
                    task.action == Action::Remove,
                    task.backlog,
                    task.due,
                    key.clone(),
                )
            })
            .collect();
        due.sort();

        let mut outcomes = Vec::new();
        for (_, _, _, key) in due {
            let indexing_pending = self
                .queue
                .borrow()
                .values()
                .any(|task| task.action == Action::Index);
            let Some(task) = self.queue.borrow_mut().remove(&key) else {
                continue;
            };
            if task.action == Action::Remove && indexing_pending {
                self.queue.borrow_mut().insert(key, task);
                continue;
            }
            let read_a_file = match task.action {
                Action::Remove => {
                    // Look again: the file may have been recreated since the event.
                    let gone = matches!(self.probe.stat(&task.path), Ok(None));
                    if gone && self.remove_record(&task.path)? {
                        outcomes.push(Outcome::Removed(task.path));
                    }
                    false
                }
                Action::Index => self.index_step(task, now, &mut outcomes)?,
            };
            if read_a_file {
                break;
            }
        }
        Ok(outcomes)
    }

    fn queue_change(&self, path: &Path, backlog: bool) -> Result<()> {
        if !is_indexable_image(path) {
            return Ok(());
        }
        let stat = match self.probe.stat(path) {
            Ok(Some(stat)) => stat,
            Ok(None) => return self.queue_removal(path),
            // Can't tell (not "missing"): don't touch the record.
            Err(_) => return Ok(()),
        };
        // The file is there, so a removal queued earlier is stale.
        self.cancel_removal(path);
        // A cloud-only file is queued too (once), so that it gets recorded as
        // skipped; it is never read.
        if self.is_up_to_date(path, &stat)? {
            return Ok(());
        }
        let now = self.clock.now_millis();
        let mut queue = self.queue.borrow_mut();
        match queue.get_mut(&key(path)) {
            // Already waiting: keep its history of looks and retries.
            Some(task) if task.action == Action::Index => task.backlog &= backlog,
            _ => {
                queue.insert(
                    key(path),
                    Task {
                        path: path.to_owned(),
                        action: Action::Index,
                        due: now,
                        backlog,
                        seen: None,
                        started: now,
                        failures: 0,
                    },
                );
            }
        }
        Ok(())
    }

    fn queue_removal(&self, path: &Path) -> Result<()> {
        if self.stored_status(path)?.is_none() {
            // Nothing indexed: just forget any file waiting to be read.
            self.queue.borrow_mut().remove(&key(path));
            return Ok(());
        }
        let task = Task {
            path: path.to_owned(),
            action: Action::Remove,
            due: self.clock.now_millis() + REMOVE_GRACE_MS,
            backlog: false,
            seen: None,
            started: self.clock.now_millis(),
            failures: 0,
        };
        self.queue.borrow_mut().insert(key(path), task);
        Ok(())
    }

    /// Takes one step with a file waiting to be indexed. Returns whether it
    /// read the file (the expensive part).
    fn index_step(&self, mut task: Task, now: i64, outcomes: &mut Vec<Outcome>) -> Result<bool> {
        let stat = match self.probe.stat(&task.path) {
            Ok(Some(stat)) => stat,
            Ok(None) => {
                // Deleted before we got to it.
                if self.remove_record(&task.path)? {
                    outcomes.push(Outcome::Removed(task.path));
                }
                return Ok(false);
            }
            // Can't tell: leave the file alone; the next reconcile looks again.
            Err(_) => return Ok(false),
        };
        if self.is_up_to_date(&task.path, &stat)? {
            return Ok(false);
        }
        if is_cloud_only(stat.attributes) {
            // Record it, but never open it: that would download it.
            self.mark_skipped_cloud(&task.path, &stat)?;
            outcomes.push(Outcome::SkippedCloud(task.path));
            return Ok(false);
        }

        let looks = (stat.size, stat.modified);
        if task.seen != Some(looks) {
            // First look, or the file changed since the last one: it may
            // still be being written, so look again later.
            if task.seen.is_none() {
                // The clock for "keeps changing" starts at the first look, not
                // when the file was queued behind a long backlog.
                task.started = now;
            } else if now - task.started >= MAX_CHANGING_MS {
                self.mark_failed(&task.path, &stat)?;
                outcomes.push(Outcome::Failed {
                    path: task.path,
                    message: "the file kept changing".to_owned(),
                });
                return Ok(false);
            }

            task.seen = Some(looks);
            self.requeue(task, now + STABLE_INTERVAL_MS);
            return Ok(false);
        }

        // Hashed once per file version, here and nowhere else: a file that
        // reconcile finds unchanged never gets this far.
        let hash = match self.probe.content_hash(&task.path) {
            Ok(hash) => hash,
            Err(message) => {
                if let Retry::Later(delay) = self.fail(&mut task, &message, &stat, outcomes)? {
                    self.requeue(task, now + delay);
                }
                return Ok(false);
            }
        };
        if let Some((id, from)) = self.find_moved_from(&hash, &task.path)? {
            self.move_record(id, &task.path, &stat)?;
            // The old name's removal is moot now.
            self.queue.borrow_mut().remove(&key(&from));
            outcomes.push(Outcome::Moved {
                from,
                to: task.path,
            });
            return Ok(false);
        }

        match self.read_and_store(
            &task.path,
            stat.size,
            stat.modified,
            stat.modified.div_euclid(1000),
            Some(&hash),
        ) {
            Ok(()) => outcomes.push(Outcome::Indexed(task.path)),
            Err(EngineError::Recognize { message, .. }) => {
                if let Retry::Later(delay) = self.fail(&mut task, &message, &stat, outcomes)? {
                    self.requeue(task, now + delay);
                }
            }
            Err(other) => return Err(other),
        }
        Ok(true)
    }

    /// Counts a failed attempt: retry later, or give up and mark the file
    /// `failed` so the next `reconcile` tries again.
    fn fail(
        &self,
        task: &mut Task,
        message: &str,
        stat: &FileStat,
        outcomes: &mut Vec<Outcome>,
    ) -> Result<Retry> {
        task.failures += 1;
        if let Some(delay) = RETRY_BACKOFF_MS.get(task.failures - 1) {
            return Ok(Retry::Later(*delay));
        }
        self.mark_failed(&task.path, stat)?;
        outcomes.push(Outcome::Failed {
            path: task.path.clone(),
            message: message.to_owned(),
        });
        Ok(Retry::GaveUp)
    }

    fn requeue(&self, mut task: Task, due: i64) {
        task.due = due;
        self.queue.borrow_mut().insert(key(&task.path), task);
    }

    /// Whether the stored record already describes the file as it is now.
    fn is_up_to_date(&self, path: &Path, stat: &FileStat) -> Result<bool> {
        let cloud_only = is_cloud_only(stat.attributes);
        let stored: Option<(i64, i64, String)> = self
            .db
            .query_row(
                "SELECT size, modified, status FROM screenshot WHERE path = ?1",
                [path.to_string_lossy()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        // A skipped cloud-only file is only up to date while it stays
        // cloud-only: once it's local, it has to be read.
        Ok(stored.is_some_and(|(size, modified, status)| {
            let status_ok = status == "indexed" || (status == "skipped_cloud" && cloud_only);
            status_ok && size == stat.size as i64 && modified == stat.modified
        }))
    }

    /// A record with these bytes whose file no longer exists: the old home
    /// of a file that was renamed or moved to `new_path`.
    fn find_moved_from(&self, hash: &str, new_path: &Path) -> Result<Option<(i64, PathBuf)>> {
        let mut statement = self.db.prepare(
            "SELECT id, path FROM screenshot
             WHERE content_hash = ?1 AND status = 'indexed' AND path != ?2",
        )?;
        let rows = statement.query_map(params![hash, new_path.to_string_lossy()], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (id, path) = row?;
            let path = PathBuf::from(path);
            if matches!(self.probe.stat(&path), Ok(None)) {
                return Ok(Some((id, path)));
            }
        }
        Ok(None)
    }

    /// Re-points record `id` at `new_path`, keeping its text, words, capture
    /// time and anything else on it; only the name and folder searched change.
    fn move_record(&self, id: i64, new_path: &Path, stat: &FileStat) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        // Whatever record the new path had (a failed or cloud-only one) is
        // replaced by the one that moved in.
        let stale: Option<i64> = self
            .db
            .query_row(
                "SELECT id FROM screenshot WHERE path = ?1 AND id != ?2",
                params![new_path.to_string_lossy(), id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(stale) = stale {
            self.delete_search_rows(stale)?;
            self.db
                .execute("DELETE FROM screenshot WHERE id = ?1", [stale])?;
        }
        self.db.execute(
            "UPDATE screenshot SET path = ?1, size = ?2, modified = ?3 WHERE id = ?4",
            params![
                new_path.to_string_lossy(),
                stat.size as i64,
                stat.modified,
                id
            ],
        )?;
        let (name, folder) = name_and_folder(new_path);
        let (name, folder) = (normalize(&name), normalize(&folder));
        for table in ["search_index", "search_words"] {
            self.db.execute(
                &format!("UPDATE {table} SET name = ?2, folder = ?3 WHERE rowid = ?1"),
                params![id, name, folder],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Records a cloud-only file: known, but with nothing searchable and no
    /// bytes read. Becoming local later makes it not up to date, and the
    /// read then upgrades this same record.
    fn mark_skipped_cloud(&self, path: &Path, stat: &FileStat) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        let id: i64 = self.db.query_row(
            "INSERT INTO screenshot
                     (path, text, words, width, height, captured_at, size, modified, status,
                      content_hash)
                 VALUES (?1, '', '[]', 0, 0, ?4, ?3, ?2, 'skipped_cloud', NULL)
             ON CONFLICT (path) DO UPDATE SET
                 text = '', words = '[]', width = 0, height = 0, captured_at = ?4,
                 size = ?3, modified = ?2, status = 'skipped_cloud', content_hash = NULL
             RETURNING id",
            params![
                path.to_string_lossy(),
                stat.modified,
                stat.size as i64,
                stat.modified.div_euclid(1000)
            ],
            |row| row.get(0),
        )?;
        self.delete_search_rows(id)?;
        tx.commit()?;
        Ok(())
    }

    fn stored_status(&self, path: &Path) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row(
                "SELECT status FROM screenshot WHERE path = ?1",
                [path.to_string_lossy()],
                |row| row.get(0),
            )
            .optional()?)
    }

    fn stored_paths(&self) -> Result<Vec<PathBuf>> {
        let mut statement = self.db.prepare("SELECT path FROM screenshot")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        let mut paths = Vec::new();
        for row in rows {
            paths.push(PathBuf::from(row?));
        }
        Ok(paths)
    }

    /// Keeps a record of a file that couldn't be read, with nothing
    /// searchable, so the next `reconcile` knows to try it again.
    fn mark_failed(&self, path: &Path, stat: &FileStat) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        let id: i64 = self.db.query_row(
            "INSERT INTO screenshot
                     (path, text, words, width, height, captured_at, size, modified, status)
                 VALUES (?1, '', '[]', 0, 0, ?4, ?3, ?2, 'failed')
             ON CONFLICT (path) DO UPDATE SET
                 text = '', words = '[]', width = 0, height = 0, captured_at = ?4,
                 size = ?3, modified = ?2, status = 'failed'
             RETURNING id",
            params![
                path.to_string_lossy(),
                stat.modified,
                stat.size as i64,
                stat.modified.div_euclid(1000)
            ],
            |row| row.get(0),
        )?;
        self.delete_search_rows(id)?;
        tx.commit()?;
        Ok(())
    }

    /// Deletes the record of `path`; false if there was none.
    fn remove_record(&self, path: &Path) -> Result<bool> {
        let id: Option<i64> = self
            .db
            .query_row(
                "SELECT id FROM screenshot WHERE path = ?1",
                [path.to_string_lossy()],
                |row| row.get(0),
            )
            .optional()?;
        let Some(id) = id else {
            return Ok(false);
        };
        let tx = self.db.unchecked_transaction()?;
        self.delete_search_rows(id)?;
        self.db
            .execute("DELETE FROM screenshot WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(true)
    }
}

enum Retry {
    Later(i64),
    GaveUp,
}

impl<R: TextRecognizer> Engine<R> {
    /// Forgets a queued removal of `path` (it came back), keeping any
    /// queued read.
    fn cancel_removal(&self, path: &Path) {
        let mut queue = self.queue.borrow_mut();
        if queue
            .get(&key(path))
            .is_some_and(|task| task.action == Action::Remove)
        {
            queue.remove(&key(path));
        }
    }
}

impl<R: TextRecognizer> Engine<R> {
    /// A watched folder was deleted: queues removal of every record stored
    /// directly inside it. Each file is looked at again before its record
    /// goes, so files that still exist (an unplugged drive) are kept.
    pub fn forget_folder(&self, folder: &Path) -> Result<()> {
        let wanted = folder_key(folder);
        for path in self.stored_paths()? {
            if path
                .parent()
                .is_some_and(|parent| folder_key(parent) == wanted)
            {
                self.queue_removal(&path)?;
            }
        }
        Ok(())
    }
}
