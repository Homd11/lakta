//! Watches folders for new, changed and deleted files.
//!
//! A thin adapter over the OS change notifications (`ReadDirectoryChangesW`,
//! through the `notify` crate). It reports *that something happened to a
//! path*; the engine looks at the file to decide what that means.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use notify::event::{ModifyKind, RenameMode};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use lakta_core::files::path_key;

use crate::files::file_id;
use crate::{Error, Result};

/// Something that happened to a file, or to the watching itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileEvent {
    /// The file appeared or changed.
    Changed(PathBuf),
    /// The file was deleted or renamed away.
    Removed(PathBuf),
    /// The OS reported a problem, so events may have been missed. The
    /// Windows backend does not report watch errors (not even for a deleted
    /// watched folder): liveness there comes from `WatchedFolders::check`.
    /// This is for backends that do.
    Error(String),
    /// Somebody called [`Waker::wake`]: nothing happened to any file, a
    /// blocked wait just has something else to look at.
    Wake,
}

/// Ends a [`WatchedFolders::recv_timeout`] wait early, from any thread.
#[derive(Debug, Clone)]
pub struct Waker(Sender<FileEvent>);

impl Waker {
    /// Makes the waiting (or next) `recv_timeout` return `FileEvent::Wake`.
    pub fn wake(&self) {
        // The receiver is gone only while shutting down.
        let _ = self.0.send(FileEvent::Wake);
    }
}

/// What waiting for the next event produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Poll {
    /// An event.
    Event(FileEvent),
    /// Nothing happened within the timeout.
    Idle,
    /// The watcher has stopped for good; no event will ever arrive.
    Disconnected,
}

/// Watches folders (not their subfolders) and reports what happens in them.
pub struct FolderWatcher {
    // Dropping the watcher stops the OS notifications.
    watcher: Option<RecommendedWatcher>,
    events: Receiver<FileEvent>,
    // Kept so `waker` can hand out copies. A real watcher therefore never
    // reports `Disconnected` (a dead OS callback goes unnoticed); the
    // `from_events` test seam, which has no waker, still does.
    wake: Option<Sender<FileEvent>>,
}

impl FolderWatcher {
    /// Starts watching `folders`. Each must exist.
    pub fn start(folders: &[PathBuf]) -> Result<Self> {
        let (sender, events) = channel();
        let wake = sender.clone();
        let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
            for translated in translate_result(result) {
                // The receiver is gone only while shutting down.
                let _ = sender.send(translated);
            }
        })?;
        for folder in folders {
            watcher.watch(folder, RecursiveMode::NonRecursive)?;
        }
        Ok(Self {
            watcher: Some(watcher),
            events,
            wake: Some(wake),
        })
    }

    /// A watcher fed by `events` instead of the OS, so tests can simulate a
    /// dead watcher by dropping the sender.
    #[doc(hidden)]
    pub fn from_events(events: Receiver<FileEvent>) -> Self {
        Self {
            watcher: None,
            events,
            wake: None,
        }
    }

    /// Starts watching one more folder, which must exist.
    pub fn add(&mut self, folder: &Path) -> Result<()> {
        match &mut self.watcher {
            Some(watcher) => Ok(watcher.watch(folder, RecursiveMode::NonRecursive)?),
            None => Err(Error::Watch("this watcher has no OS source".to_owned())),
        }
    }

    /// Stops watching `folder`, if it was watched (it may already be gone).
    /// The OS watch is released asynchronously, so a few more events can
    /// still arrive just after this returns.
    pub fn remove(&mut self, folder: &Path) {
        if let Some(watcher) = &mut self.watcher {
            // Failing just means it wasn't watched or the OS already
            // dropped the watch.
            let _ = watcher.unwatch(folder);
        }
    }

    /// A handle that ends a wait early. `None` for a watcher without an OS
    /// source.
    pub fn waker(&self) -> Option<Waker> {
        self.wake.clone().map(Waker)
    }

    /// Waits up to `timeout` for the next event.
    pub fn recv_timeout(&self, timeout: Duration) -> Poll {
        match self.events.recv_timeout(timeout) {
            Ok(event) => Poll::Event(event),
            Err(RecvTimeoutError::Timeout) => Poll::Idle,
            Err(RecvTimeoutError::Disconnected) => Poll::Disconnected,
        }
    }
}

/// An OS result to file events: errors are passed on, not swallowed.
fn translate_result(result: notify::Result<Event>) -> Vec<FileEvent> {
    match result {
        Ok(event) => translate(event),
        Err(error) => vec![FileEvent::Error(error.to_string())],
    }
}
/// OS event to file events. Anything that isn't a removal is reported as a
/// change: the engine checks the file itself, so being generous is safe.
fn translate(event: Event) -> Vec<FileEvent> {
    match event.kind {
        EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(RenameMode::From)) => {
            event.paths.into_iter().map(FileEvent::Removed).collect()
        }
        EventKind::Modify(ModifyKind::Name(RenameMode::Both)) => {
            // Paths are [from, to].
            let mut paths = event.paths.into_iter();
            let from = paths.next().map(FileEvent::Removed);
            let to = paths.next().map(FileEvent::Changed);
            from.into_iter().chain(to).collect()
        }
        EventKind::Access(_) => Vec::new(),
        _ => event.paths.into_iter().map(FileEvent::Changed).collect(),
    }
}

impl From<notify::Error> for Error {
    fn from(error: notify::Error) -> Self {
        Self::Watch(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_os_error_becomes_an_error_event() {
        let events = translate_result(Err(notify::Error::generic("buffer overflow")));

        assert_eq!(events.len(), 1);
        assert!(matches!(&events[0], FileEvent::Error(message) if message.contains("overflow")));
    }
}

/// A folder that started or stopped existing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderChange {
    /// It exists again (or for the first time) and is now watched.
    Appeared(PathBuf),
    /// It was deleted and recreated between two checks: the OS watch was lost
    /// with the old folder, so it has been watched afresh.
    Recreated(PathBuf),
    /// It was deleted or moved away and is no longer watched.
    Vanished(PathBuf),
}

/// A watcher that stays correct as folders come and go.
///
/// Windows doesn't tell the watcher that a watched folder was deleted, moved
/// or recycled: the watch just goes quiet. So liveness comes from calling
/// `check` now and then.
pub struct WatchedFolders {
    watcher: FolderWatcher,
    watched: Vec<PathBuf>,
    missing: Vec<PathBuf>,
    /// Each watched folder's identity when its watch started. A folder
    /// deleted and recreated within one check interval is `is_dir` both
    /// times, yet Windows has silently dropped the OS watch with the old one.
    ids: HashMap<PathBuf, u128>,
}

impl WatchedFolders {
    /// Watches the folders that exist; the others are picked up by `check`.
    pub fn start(folders: &[PathBuf]) -> Result<Self> {
        let (watched, missing): (Vec<_>, Vec<_>) =
            folders.iter().cloned().partition(|folder| folder.is_dir());
        let ids = watched
            .iter()
            .filter_map(|folder| Some((folder.clone(), file_id(folder).ok()?)))
            .collect();
        Ok(Self {
            watcher: FolderWatcher::start(&watched)?,
            watched,
            missing,
            ids,
        })
    }

    /// Makes `wanted` the folders to watch: stops watching the others, starts
    /// watching new ones that exist, and remembers new ones that don't (see
    /// `check`). Returns the folders that began being watched just now, for
    /// the caller to catch up on. Folders are compared in the one canonical
    /// path form, so another letter case is the same folder.
    pub fn set_folders(&mut self, wanted: &[PathBuf]) -> Vec<PathBuf> {
        let keys: Vec<String> = wanted.iter().map(|f| path_key(f)).collect();
        let wanted_now = |folder: &PathBuf| keys.contains(&path_key(folder));
        for folder in std::mem::take(&mut self.watched) {
            if wanted_now(&folder) {
                self.watched.push(folder);
            } else {
                self.watcher.remove(&folder);
                self.ids.remove(&folder);
            }
        }
        self.missing.retain(wanted_now);
        let mut added = Vec::new();
        for folder in wanted {
            let key = path_key(folder);
            let known = self
                .watched
                .iter()
                .chain(&self.missing)
                .any(|other| path_key(other) == key);
            if known {
                continue;
            }
            if folder.is_dir() && self.watcher.add(folder).is_ok() {
                if let Ok(id) = file_id(folder) {
                    self.ids.insert(folder.clone(), id);
                }
                self.watched.push(folder.clone());
                added.push(folder.clone());
            } else {
                self.missing.push(folder.clone());
            }
        }
        added
    }

    /// The folders being watched.
    pub fn watched(&self) -> &[PathBuf] {
        &self.watched
    }

    /// The folders that don't exist yet.
    pub fn missing(&self) -> &[PathBuf] {
        &self.missing
    }

    /// A handle that ends a wait early, e.g. when a pause request arrives.
    pub fn waker(&self) -> Option<Waker> {
        self.watcher.waker()
    }

    /// Waits up to `timeout` for the next event.
    pub fn recv_timeout(&self, timeout: Duration) -> Poll {
        self.watcher.recv_timeout(timeout)
    }

    /// Looks at which folders exist now and updates the watches.
    pub fn check(&mut self) -> Vec<FolderChange> {
        let mut changes = Vec::new();
        let (alive, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut self.watched)
            .into_iter()
            .partition(|folder| folder.is_dir());
        self.watched = alive;
        for folder in gone {
            // The OS watch is dead already; drop our side of it so the same
            // path can be watched afresh when the folder comes back.
            self.watcher.remove(&folder);
            self.ids.remove(&folder);
            changes.push(FolderChange::Vanished(folder.clone()));
            self.missing.push(folder);
        }
        for folder in self.watched.clone() {
            let Ok(now) = file_id(&folder) else {
                continue;
            };
            if self.ids.get(&folder) != Some(&now) {
                self.watcher.remove(&folder);
                if self.watcher.add(&folder).is_ok() {
                    self.ids.insert(folder.clone(), now);
                    changes.push(FolderChange::Recreated(folder));
                }
            }
        }
        for folder in std::mem::take(&mut self.missing) {
            if folder.is_dir() && self.watcher.add(&folder).is_ok() {
                if let Ok(id) = file_id(&folder) {
                    self.ids.insert(folder.clone(), id);
                }
                changes.push(FolderChange::Appeared(folder.clone()));
                self.watched.push(folder);
            } else {
                self.missing.push(folder);
            }
        }
        changes
    }
}
