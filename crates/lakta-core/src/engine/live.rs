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

use super::clue::{Clue, HISTORY_MS};
use super::{Engine, Result, TextRecognizer, name_and_folder, normalize};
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
    /// When the file was created, in Unix milliseconds (0 if unknown): the
    /// moment a screenshot was taken, for the app clue.
    pub created: i64,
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
    /// A game's process exited and its session ended. Only sessions with
    /// screenshots are reported (`Engine::processes_alive`), for the review.
    GameSessionEnded { id: i64, screenshots: usize },
    /// A screenshot appeared while a game was in front and was recorded, not
    /// yet read. `id` is its row, for the in-game hint and the quick-tag box.
    TakenInGame { id: i64 },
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
    /// The file's modified time at the last probe (0 if unknown): the
    /// backlog is handed out newest first.
    modified: i64,
    /// A removal found by `reconcile`: it waits until nothing is left to
    /// index, so a file moved while Lakta was off is still seen as moved.
    held: bool,
    /// The app in front when a new screenshot was created, worked out when
    /// it was first seen (the window history moves on) and stored with it.
    clue: Option<Clue>,
}

/// One image for a worker to read: everything it needs, nothing it doesn't.
#[derive(Debug, Clone)]
pub struct Job {
    /// The image to read.
    pub path: PathBuf,
    /// Size and modified time when the job was handed out; the result is
    /// only stored if the file still looks like this.
    pub size: u64,
    pub modified: i64,
    pub(crate) hash: Option<String>,
}

impl Job {
    /// The worker's part: reads the image with every language of `recognizer`.
    pub fn run<R: TextRecognizer>(self, recognizer: &R) -> JobResult {
        let result = super::recognize_all(recognizer, &self.path);
        JobResult { job: self, result }
    }
}

/// A finished job, to hand back to `Engine::complete_job`.
#[derive(Debug)]
pub struct JobResult {
    /// The job that was run.
    pub job: Job,
    /// What OCR found, or why it couldn't read the file.
    pub result: std::result::Result<super::Recognition, String>,
}

/// What `Engine::next_job` found: files it dealt with on the way, and
/// maybe an image that needs OCR.
#[derive(Debug, Default)]
pub struct Next {
    /// Removals, moves and skips done while looking for a job.
    pub outcomes: Vec<Outcome>,
    /// The next image for a worker, if one is ready and indexing isn't paused.
    pub job: Option<Job>,
}

/// How indexing is going, for progress lines.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Status {
    /// Startup catch-up files finished and queued in total since the
    /// backlog last started from empty.
    pub backlog_done: usize,
    pub backlog_total: usize,
    /// New files (not catch-up) waiting or being read.
    pub live_pending: usize,
    pub paused: bool,
    /// A game is in front, so reading waits until it isn't.
    pub in_game: bool,
    /// Jobs handed out and not yet completed.
    pub in_flight: usize,
}

impl Status {
    /// The progress line for a running backlog, e.g. `backlog: 1,234 / 5,857`.
    pub fn backlog_line(&self) -> String {
        format!(
            "backlog: {} / {}",
            thousands(self.backlog_done),
            thousands(self.backlog_total)
        )
    }
}

/// `1234567` as `1,234,567`.
pub fn thousands(number: usize) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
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

/// Queue keys, folder tests and the removed-from-search list all compare
/// paths in the one canonical form, `files::path_key`.
pub(super) fn key(path: &Path) -> String {
    crate::files::path_key(path)
}

/// A folder's key: the same form as a path's.
fn folder_key(path: &Path) -> String {
    key(path)
}

/// Whether the path with key `path` is `folder` itself or anywhere inside
/// it (`folder` is a folder key). `C:\Shots2` is not inside `C:\Shots`.
fn is_within(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// Which folders Lakta reads, as folder keys.
#[derive(Default)]
pub(super) struct Scope {
    /// `None`: no limit (the default folders, or `LAKTA_FOLDERS`).
    watched: Option<Vec<String>>,
    skipped: Vec<String>,
}

impl Scope {
    fn excludes(&self, path_key: &str) -> bool {
        let outside = self
            .watched
            .as_ref()
            .is_some_and(|watched| !watched.iter().any(|folder| is_within(path_key, folder)));
        outside
            || self
                .skipped
                .iter()
                .any(|folder| is_within(path_key, folder))
    }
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
            Ok(None) => self.queue_removal(path, false),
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
        // A new backlog starts its progress count from zero.
        if self.pending(true) == 0 {
            self.backlog_total.set(0);
        }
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
                    self.queue_removal(&path, true)?;
                }
            }
        }
        Ok(())
    }

    /// Pauses indexing: `next_job` hands out nothing until `resume`. Jobs
    /// already out may finish, and their results are stored.
    pub fn pause(&self) {
        self.paused.set(true);
    }

    /// Lets indexing continue after `pause`.
    pub fn resume(&self) {
        self.paused.set(false);
    }

    /// How indexing is going.
    pub fn status(&self) -> Status {
        let pending = self.pending(true);
        Status {
            backlog_done: self.backlog_total.get().saturating_sub(pending),
            backlog_total: self.backlog_total.get(),
            live_pending: self.pending(false),
            paused: self.paused.get(),
            in_game: self.in_game.get(),
            in_flight: self.in_flight.borrow().len(),
        }
    }

    /// Files waiting or being read, from the backlog or not.
    fn pending(&self, backlog: bool) -> usize {
        let (queue, in_flight) = (self.queue.borrow(), self.in_flight.borrow());
        queue
            .values()
            .chain(in_flight.values())
            .filter(|task| task.action == Action::Index && task.backlog == backlog)
            .count()
    }

    /// Does everything due that needs no OCR, and hands out the next image
    /// that does, as the `Clock` tells it.
    ///
    /// Live files come before the startup backlog, which is handed out
    /// newest first. At most one job is handed out per call, so the caller
    /// can feed in new events between files.
    pub fn next_job(&self) -> Result<Next> {
        let now = self.clock.monotonic_millis();
        let mut next = Next::default();
        for id in self.taken_in_game.take() {
            next.outcomes.push(Outcome::TakenInGame { id });
        }
        while let Some(key) = self.pick_due(now) {
            let Some(task) = self.queue.borrow_mut().remove(&key) else {
                continue;
            };
            match task.action {
                Action::Remove => {
                    // Look again: the file may have been recreated since the event.
                    let gone = matches!(self.probe.stat(&task.path), Ok(None));
                    if gone && self.remove_record(&task.path)? {
                        next.outcomes.push(Outcome::Removed(task.path));
                    }
                }
                Action::Index => {
                    next.job = self.index_step(task, now, &mut next.outcomes)?;
                    if next.job.is_some() {
                        break;
                    }
                }
            }
        }
        Ok(next)
    }

    /// Whether `task` is allowed to run once it is due.
    fn may_run(
        &self,
        key: &str,
        task: &Task,
        in_flight: &std::collections::HashMap<String, Task>,
        indexing_pending: bool,
    ) -> bool {
        match task.action {
            // A file being read has no second job until it's back.
            Action::Index => {
                !self.paused.get() && !self.in_game.get() && !in_flight.contains_key(key)
            }
            Action::Remove => !(task.held && indexing_pending),
        }
    }

    /// How long until the queue has something to do: zero if it already
    /// has, `None` if nothing is queued or everything queued is waiting on
    /// something else (paused, a file out with a worker). A caller can sleep
    /// that long instead of polling.
    pub fn next_due(&self) -> Option<std::time::Duration> {
        let now = self.clock.monotonic_millis();
        let queue = self.queue.borrow();
        let in_flight = self.in_flight.borrow();
        let indexing_pending =
            !in_flight.is_empty() || queue.values().any(|task| task.action == Action::Index);
        queue
            .iter()
            .filter(|(key, task)| self.may_run(key, task, &in_flight, indexing_pending))
            .map(|(_, task)| task.due)
            .min()
            .map(|due| std::time::Duration::from_millis((due - now).max(0) as u64))
    }

    /// The key of the task to look at next, if any is due and allowed to run.
    fn pick_due(&self, now: i64) -> Option<String> {
        let queue = self.queue.borrow();
        let in_flight = self.in_flight.borrow();
        let indexing_pending =
            !in_flight.is_empty() || queue.values().any(|task| task.action == Action::Index);
        queue
            .iter()
            .filter(|(key, task)| {
                task.due <= now && self.may_run(key, task, &in_flight, indexing_pending)
            })
            .min_by_key(|(key, task)| {
                (
                    // A removal is cheap and allowed to run now: do it first.
                    task.action != Action::Remove,
                    task.backlog,
                    // Newest first among the backlog; others by arrival.
                    if task.backlog { -task.modified } else { 0 },
                    task.due,
                    *key,
                )
            })
            .map(|(key, _)| key.clone())
    }

    /// Stores what a worker read, after checking the file is still the one
    /// it read: if it changed meanwhile, the file is queued again instead.
    pub fn complete_job(&self, finished: JobResult) -> Result<Vec<Outcome>> {
        let JobResult { job, result } = finished;
        let file_key = key(&job.path);
        let Some(mut task) = self.in_flight.borrow_mut().remove(&file_key) else {
            return Ok(Vec::new());
        };
        if self.is_excluded(&job.path, Some((job.size, job.modified)))? {
            // Skipped or removed while it was being read: nothing is stored.
            return Ok(Vec::new());
        }
        let now = self.clock.monotonic_millis();
        let stat = match self.probe.stat(&job.path) {
            Ok(Some(stat)) if stat.size == job.size && stat.modified == job.modified => stat,
            _ => {
                // Changed, gone or unreadable since: what was read may be
                // stale. Look again from scratch (unless a newer entry for
                // the file is already waiting, which covers it).
                let mut queue = self.queue.borrow_mut();
                if let Some(newer) = queue.get(&file_key) {
                    if task.backlog && newer.backlog {
                        self.backlog_total
                            .set(self.backlog_total.get().saturating_sub(1));
                    }
                } else {
                    task.seen = None;
                    task.due = now;
                    queue.insert(file_key, task);
                }
                return Ok(Vec::new());
            }
        };
        let mut outcomes = Vec::new();
        match result {
            Ok(recognition) => {
                let stored = self.store(
                    &job.path,
                    &recognition,
                    job.size,
                    job.modified,
                    job.modified.div_euclid(1000),
                    job.hash.as_deref(),
                    task.clue.as_ref(),
                )?;
                if stored {
                    outcomes.push(Outcome::Indexed(job.path));
                }
            }
            Err(message) => {
                if let Retry::Later(delay) =
                    self.fail(&mut task, &message, Some(&stat), &mut outcomes)?
                {
                    self.requeue(task, now + delay);
                }
            }
        }
        Ok(outcomes)
    }

    /// Does the due work one file at a time, reading images itself with the
    /// engine's own recognizer: the single-threaded way, for callers without
    /// a worker pool. Returns what happened, for reporting.
    pub fn process_due(&self) -> Result<Vec<Outcome>> {
        let mut next = self.next_job()?;
        if let Some(job) = next.job.take() {
            let finished = job.run(&self.recognizer);
            next.outcomes.extend(self.complete_job(finished)?);
        }
        Ok(next.outcomes)
    }

    fn queue_change(&self, path: &Path, backlog: bool) -> Result<()> {
        if !is_indexable_image(path) {
            return Ok(());
        }
        let probed = self.probe.stat(path);
        if self.is_excluded(path, seen(&probed))? {
            self.queue.borrow_mut().remove(&key(path));
            return Ok(());
        }
        let stat = match probed {
            Ok(Some(stat)) => Some(stat),
            Ok(None) => return self.queue_removal(path, backlog),
            // Can't tell (not "missing"): queued anyway, so it is retried and
            // reported; the record is never touched on this evidence.
            Err(_) => None,
        };
        if let Some(stat) = &stat {
            // The file is there, so a removal queued earlier is stale.
            self.cancel_removal(path);
            // A cloud-only file is queued too (once), so that it gets recorded
            // as skipped; it is never read.
            if self.is_up_to_date(path, stat)? {
                return Ok(());
            }
        }
        let modified = stat.map_or(0, |stat| stat.modified);
        let now = self.clock.monotonic_millis();
        let mut queue = self.queue.borrow_mut();
        match queue.get_mut(&key(path)) {
            // Already waiting: keep its history of looks and retries.
            Some(task) if task.action == Action::Index => {
                task.backlog &= backlog;
                task.modified = modified;
            }
            _ => {
                if backlog {
                    self.backlog_total.set(self.backlog_total.get() + 1);
                }
                // Only a live file that isn't in the index yet is new: files
                // found by reconcile, and ones read again, get no new clue.
                let is_new = !backlog && self.stored_status(path)?.is_none();
                let clue = if is_new {
                    self.clue_for_new_file(stat.as_ref())
                } else {
                    None
                };
                // In a game the file waits for its OCR, but it is recorded
                // now so it can be found by its app (never a cloud-only one:
                // that is recorded as skipped when its turn comes).
                if let (true, true, Some(stat)) = (is_new, self.in_game.get(), &stat) {
                    if !is_cloud_only(stat.attributes) {
                        self.store_pending(path, stat, clue.as_ref())?;
                    }
                }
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
                        modified,
                        held: false,
                        clue,
                    },
                );
            }
        }
        Ok(())
    }

    /// Queues the removal of `path`'s record, after a grace delay. `held`
    /// removals (found by `reconcile`) also wait for indexing to finish.
    fn queue_removal(&self, path: &Path, held: bool) -> Result<()> {
        if self.stored_status(path)?.is_none() {
            // Nothing indexed: just forget any file waiting to be read.
            self.queue.borrow_mut().remove(&key(path));
            return Ok(());
        }
        let mut queue = self.queue.borrow_mut();
        // A live removal already waiting isn't made to wait longer.
        if queue
            .get(&key(path))
            .is_some_and(|task| task.action == Action::Remove && !task.held)
        {
            return Ok(());
        }
        let now = self.clock.monotonic_millis();
        queue.insert(
            key(path),
            Task {
                path: path.to_owned(),
                action: Action::Remove,
                due: now + REMOVE_GRACE_MS,
                backlog: false,
                seen: None,
                started: now,
                failures: 0,
                modified: 0,
                held,
                clue: None,
            },
        );
        Ok(())
    }

    /// The app in front when a new file was created, or, when the file system
    /// can't say (or it is older than the history reaches, like a file moved
    /// in from elsewhere), when Lakta first saw it.
    fn clue_for_new_file(&self, stat: Option<&FileStat>) -> Option<Clue> {
        let now = self.clock.now_millis();
        let at = stat.map_or(0, |stat| stat.created);
        let at = if at > 0 { at } else { now };
        if at < now - HISTORY_MS {
            return None;
        }
        self.windows.borrow().clue_at(at)
    }

    /// Takes one step with a file waiting to be indexed. Returns the OCR job
    /// when the file is ready to be read (the expensive part).
    fn index_step(
        &self,
        mut task: Task,
        now: i64,
        outcomes: &mut Vec<Outcome>,
    ) -> Result<Option<Job>> {
        let probed = self.probe.stat(&task.path);
        if self.is_excluded(&task.path, seen(&probed))? {
            return Ok(None);
        }
        let stat = match probed {
            Ok(Some(stat)) => stat,
            Ok(None) => {
                // Deleted before we got to it.
                if self.remove_record(&task.path)? {
                    outcomes.push(Outcome::Removed(task.path));
                }
                return Ok(None);
            }
            // Can't tell (a sharing violation, a flaky drive): try again
            // later, and say so if it never clears. The record is left alone.
            Err(message) => {
                if let Retry::Later(delay) = self.fail(&mut task, &message, None, outcomes)? {
                    self.requeue(task, now + delay);
                }
                return Ok(None);
            }
        };
        if self.is_up_to_date(&task.path, &stat)? {
            return Ok(None);
        }
        if is_cloud_only(stat.attributes) {
            // Record it, but never open it: that would download it.
            self.mark_skipped_cloud(&task.path, &stat)?;
            outcomes.push(Outcome::SkippedCloud(task.path));
            return Ok(None);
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
                return Ok(None);
            }

            task.seen = Some(looks);
            self.requeue(task, now + STABLE_INTERVAL_MS);
            return Ok(None);
        }

        // Hashed once per file version, here and nowhere else: a file that
        // reconcile finds unchanged never gets this far.
        let hash = match self.probe.content_hash(&task.path) {
            Ok(hash) => hash,
            Err(message) => {
                if let Retry::Later(delay) =
                    self.fail(&mut task, &message, Some(&stat), outcomes)?
                {
                    self.requeue(task, now + delay);
                }
                return Ok(None);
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
            return Ok(None);
        }

        // Handed to a worker; the task waits here until the result is back.
        let job = Job {
            path: task.path.clone(),
            size: stat.size,
            modified: stat.modified,
            hash: Some(hash),
        };
        self.in_flight.borrow_mut().insert(key(&task.path), task);
        Ok(Some(job))
    }

    /// Counts a failed attempt: retry later, or give up and report it. When
    /// the file's `stat` is known the file is also marked `failed` so the
    /// next `reconcile` tries again; without it (a probe error) the record
    /// is left as it was.
    fn fail(
        &self,
        task: &mut Task,
        message: &str,
        stat: Option<&FileStat>,
        outcomes: &mut Vec<Outcome>,
    ) -> Result<Retry> {
        task.failures += 1;
        if let Some(delay) = RETRY_BACKOFF_MS.get(task.failures - 1) {
            return Ok(Retry::Later(*delay));
        }
        if let Some(stat) = stat {
            self.mark_failed(&task.path, stat)?;
        }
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
            super::tags::forget(&self.db, stale)?;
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
        let id: Option<i64> = self
            .db
            .query_row(
                &format!(
                    "INSERT INTO screenshot
                         (path, text, words, width, height, captured_at, size, modified, status,
                          content_hash)
                     SELECT ?1, '', '[]', 0, 0, ?4, ?3, ?2, 'skipped_cloud', NULL
                     WHERE {}
                 ON CONFLICT (path) DO UPDATE SET
                     text = '', words = '[]', width = 0, height = 0, captured_at = ?4,
                     size = ?3, modified = ?2, status = 'skipped_cloud', content_hash = NULL
                 RETURNING id",
                    not_removed(5, 3, 2)
                ),
                params![
                    path.to_string_lossy(),
                    stat.modified,
                    stat.size as i64,
                    stat.modified.div_euclid(1000),
                    key(path)
                ],
                |row| row.get(0),
            )
            .optional()?;
        // Taken out of search meanwhile: nothing to record.
        let Some(id) = id else {
            return Ok(());
        };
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
        let id: Option<i64> = self
            .db
            .query_row(
                &format!(
                    "INSERT INTO screenshot
                         (path, text, words, width, height, captured_at, size, modified, status)
                     SELECT ?1, '', '[]', 0, 0, ?4, ?3, ?2, 'failed'
                     WHERE {}
                 ON CONFLICT (path) DO UPDATE SET
                     text = '', words = '[]', width = 0, height = 0, captured_at = ?4,
                     size = ?3, modified = ?2, status = 'failed'
                 RETURNING id",
                    not_removed(5, 3, 2)
                ),
                params![
                    path.to_string_lossy(),
                    stat.modified,
                    stat.size as i64,
                    stat.modified.div_euclid(1000),
                    key(path)
                ],
                |row| row.get(0),
            )
            .optional()?;
        // Taken out of search meanwhile: nothing to record.
        let Some(id) = id else {
            return Ok(());
        };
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
        super::tags::forget(&self.db, id)?;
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

/// The size and modified time a probe saw, if it saw the file.
fn seen(probed: &std::result::Result<Option<FileStat>, String>) -> Option<(u64, i64)> {
    match probed {
        Ok(Some(stat)) => Some((stat.size, stat.modified)),
        _ => None,
    }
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
                self.queue_removal(&path, false)?;
            }
        }
        Ok(())
    }
}

/// Version 8 to 9, in place: screenshots the user took out of search. Paths
/// are stored in their canonical form (see `canonical`), compared as exact text.
pub(super) const MIGRATE_8_TO_9: &str = "
    CREATE TABLE removed_path (path TEXT PRIMARY KEY NOT NULL);
";

/// Version 9 to 10, in place: the size and modified time of the file that was
/// taken out of search, so a different file saved later under the same name
/// is read. Entries from version 9 have neither and keep the whole path out.
pub(super) const MIGRATE_9_TO_10: &str = "
    ALTER TABLE removed_path ADD COLUMN size INTEGER;
    ALTER TABLE removed_path ADD COLUMN modified INTEGER;
";

/// A condition that holds unless the user took this file out of search: the
/// file's canonical key, size and modified time are parameters `key`, `size`
/// and `modified`. Put in the write itself, it sees a removal committed on
/// another connection a moment earlier.
pub(super) fn not_removed(key: usize, size: usize, modified: usize) -> String {
    format!(
        "NOT EXISTS (SELECT 1 FROM removed_path WHERE path = ?{key}
           AND (size IS NULL OR ?{size} IS NULL OR (size = ?{size} AND modified = ?{modified})))"
    )
}

impl<R: TextRecognizer> Engine<R> {
    /// Limits what Lakta reads. `skipped` folders (and everything inside
    /// them) are ignored from now on. With `watched`, records outside those
    /// folders go too. Returns how many records were removed.
    pub fn set_scope(&self, watched: Option<&[PathBuf]>, skipped: &[PathBuf]) -> Result<usize> {
        let scope = Scope {
            watched: watched.map(|list| list.iter().map(|folder| folder_key(folder)).collect()),
            skipped: skipped.iter().map(|folder| folder_key(folder)).collect(),
        };
        // Work waiting for a file that is now out of bounds is dropped; a
        // job already with a worker is dropped when it comes back.
        self.queue
            .borrow_mut()
            .retain(|path_key, _| !scope.excludes(path_key));
        let mut doomed = Vec::new();
        {
            let mut statement = self.db.prepare("SELECT id, path FROM screenshot")?;
            let rows = statement.query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (id, path) = row?;
                if scope.excludes(&key(Path::new(&path))) {
                    doomed.push(id);
                }
            }
        }
        *self.scope.borrow_mut() = scope;
        if doomed.is_empty() {
            return Ok(0);
        }
        let tx = self.db.unchecked_transaction()?;
        for id in &doomed {
            self.delete_search_rows(*id)?;
            self.db
                .execute("DELETE FROM screenshot_tag WHERE screenshot_id = ?1", [id])?;
            self.db
                .execute("DELETE FROM screenshot WHERE id = ?1", [id])?;
        }
        self.db.execute(
            "DELETE FROM tag WHERE id NOT IN (SELECT tag_id FROM screenshot_tag)",
            [],
        )?;
        tx.commit()?;
        Ok(doomed.len())
    }

    /// Forgets everything read so far: records, text, tags and game
    /// sessions, and any work waiting. What the user took out of search
    /// stays out. Files are never touched; call `reconcile` afterwards to
    /// read them again.
    pub fn clear_index(&self) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        for table in [
            "search_index",
            "search_words",
            "screenshot_tag",
            "tag",
            "screenshot",
            "game_session",
        ] {
            self.db.execute(&format!("DELETE FROM {table}"), [])?;
        }
        tx.commit()?;
        self.queue.borrow_mut().clear();
        // A worker still reading one of these finds no task to complete.
        self.in_flight.borrow_mut().clear();
        self.backlog_total.set(0);
        self.taken_in_game.take();
        Ok(())
    }

    /// Whether `path` is out of bounds: outside the watched folders, inside
    /// a skipped one, or taken out of search by the user. A file of another
    /// `seen` size or time than the one removed is a new one, and in bounds;
    /// without `seen`, a removed path is out.
    fn is_excluded(&self, path: &Path, seen: Option<(u64, i64)>) -> Result<bool> {
        let path_key = key(path);
        if self.scope.borrow().excludes(&path_key) {
            return Ok(true);
        }
        let (size, modified) = seen.map_or((None, None), |(size, modified)| {
            (Some(size as i64), Some(modified))
        });
        let kept: bool = self.db.query_row(
            &format!("SELECT {}", not_removed(1, 2, 3)),
            params![path_key, size, modified],
            |row| row.get(0),
        )?;
        Ok(!kept)
    }
}
