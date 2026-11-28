//! Watches folders for new, changed and deleted files.
//!
//! A thin adapter over the OS change notifications (`ReadDirectoryChangesW`,
//! through the `notify` crate). It reports *that something happened to a
//! path*; the engine looks at the file to decide what that means.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use notify::event::{ModifyKind, RenameMode};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::{Error, Result};

/// Something that happened to a file, or to the watching itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileEvent {
    /// The file appeared or changed.
    Changed(PathBuf),
    /// The file was deleted or renamed away.
    Removed(PathBuf),
    /// The OS reported a problem (for example an overflowed buffer, or a
    /// watched folder that was deleted), so events may have been missed.
    Error(String),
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
}

impl FolderWatcher {
    /// Starts watching `folders`. Each must exist.
    pub fn start(folders: &[PathBuf]) -> Result<Self> {
        // The only sender lives in the OS callback: if that dies, the channel
        // disconnects and `recv_timeout` says so.
        let (sender, events) = channel();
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
        })
    }

    /// A watcher fed by `events` instead of the OS, so tests can simulate a
    /// dead watcher by dropping the sender.
    #[doc(hidden)]
    pub fn from_events(events: Receiver<FileEvent>) -> Self {
        Self {
            watcher: None,
            events,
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
    pub fn remove(&mut self, folder: &Path) {
        if let Some(watcher) = &mut self.watcher {
            // Failing just means it wasn't watched or the OS already
            // dropped the watch.
            let _ = watcher.unwatch(folder);
        }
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
