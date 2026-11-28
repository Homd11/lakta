//! Watches folders for new, changed and deleted files.
//!
//! A thin adapter over the OS change notifications (`ReadDirectoryChangesW`,
//! through the `notify` crate). It reports *that something happened to a
//! path*; the engine looks at the file to decide what that means.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use notify::event::{ModifyKind, RenameMode};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::{Error, Result};

/// Something that happened to a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileEvent {
    /// The file appeared or changed.
    Changed(PathBuf),
    /// The file was deleted or renamed away.
    Removed(PathBuf),
}

/// Watches folders (not their subfolders) and reports what happens in them.
pub struct FolderWatcher {
    // Dropping the watcher stops the OS notifications.
    _watcher: RecommendedWatcher,
    events: Receiver<FileEvent>,
}

impl FolderWatcher {
    /// Starts watching `folders`. Each must exist.
    pub fn start(folders: &[PathBuf]) -> Result<Self> {
        let (sender, events) = channel();
        let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
            // An error here means the OS dropped a notification; the next
            // startup's reconcile catches whatever it was.
            if let Ok(event) = result {
                for translated in translate(event) {
                    // The receiver is gone only while shutting down.
                    let _ = sender.send(translated);
                }
            }
        })?;
        for folder in folders {
            watcher.watch(folder, RecursiveMode::NonRecursive)?;
        }
        Ok(Self {
            _watcher: watcher,
            events,
        })
    }

    /// Waits up to `timeout` for the next event.
    pub fn recv_timeout(&self, timeout: Duration) -> Option<FileEvent> {
        self.events.recv_timeout(timeout).ok()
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
