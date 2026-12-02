//! Tests for the live-indexing adapters: the real file probe, the folder
//! watcher and the Videos known folder. All use generated files in temp dirs.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use lakta_core::engine::FileProbe;
use lakta_core::files::is_cloud_only;
use lakta_windows::files::WindowsFiles;
use lakta_windows::folders;
use lakta_windows::watcher::{FileEvent, FolderChange, FolderWatcher, Poll, WatchedFolders};

#[test]
fn the_probe_reports_size_time_and_attributes_of_a_file() {
    let dir = common::temp_dir("probe-stat");
    let path = dir.join("shot.png");
    std::fs::write(&path, b"12345").unwrap();

    let stat = WindowsFiles.stat(&path).unwrap().unwrap();

    assert_eq!(stat.size, 5);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    assert!(
        (stat.modified / 1000 - now).abs() < 60,
        "modified {}",
        stat.modified
    );
    assert!(!is_cloud_only(stat.attributes));
}

#[test]
fn the_probe_says_a_missing_file_is_missing() {
    let dir = common::temp_dir("probe-missing");

    assert_eq!(WindowsFiles.stat(&dir.join("nope.png")), Ok(None));
}

#[test]
fn the_probe_lists_files_directly_inside_a_folder_only() {
    let dir = common::temp_dir("probe-list");
    std::fs::write(dir.join("a.png"), b"a").unwrap();
    std::fs::write(dir.join("b.txt"), b"b").unwrap();
    std::fs::create_dir(dir.join("sub")).unwrap();
    std::fs::write(dir.join("sub").join("c.png"), b"c").unwrap();

    let mut files = WindowsFiles.list(&dir).unwrap();
    files.sort();

    assert_eq!(files, vec![dir.join("a.png"), dir.join("b.txt")]);
}

#[test]
fn the_probe_cannot_list_a_missing_folder() {
    let dir = common::temp_dir("probe-no-folder");

    assert!(WindowsFiles.list(&dir.join("gone")).is_err());
}

#[test]
fn videos_folder_is_an_absolute_path() {
    let path = folders::videos().unwrap();

    assert!(path.is_absolute(), "got {}", path.display());
}

/// Waits up to `seconds` for an event about `path` that satisfies `wanted`.
fn wait_for(
    watcher: &FolderWatcher,
    seconds: u64,
    wanted: impl Fn(&FileEvent) -> bool,
) -> Option<FileEvent> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        if let Poll::Event(event) = watcher.recv_timeout(left.min(Duration::from_millis(100))) {
            if wanted(&event) {
                return Some(event);
            }
        }
    }
    None
}

fn is_about(event: &FileEvent, path: &Path) -> bool {
    match event {
        FileEvent::Changed(p) | FileEvent::Removed(p) => p == path,
        FileEvent::Error(_) | FileEvent::Wake => false,
    }
}

#[test]
fn the_watcher_reports_a_new_file_within_two_seconds() {
    let dir = common::temp_dir("watch-new");
    let watcher = FolderWatcher::start(&[dir.to_path_buf()]).unwrap();
    let path = dir.join("fresh.bmp");

    std::fs::write(&path, b"not really an image").unwrap();

    let event = wait_for(&watcher, 2, |event| {
        matches!(event, FileEvent::Changed(_)) && is_about(event, &path)
    });
    assert!(event.is_some(), "no event for the new file");
}

#[test]
fn the_watcher_reports_a_deleted_file() {
    let dir = common::temp_dir("watch-delete");
    let path = dir.join("old.bmp");
    std::fs::write(&path, b"x").unwrap();
    let watcher = FolderWatcher::start(&[dir.to_path_buf()]).unwrap();

    std::fs::remove_file(&path).unwrap();

    let event = wait_for(&watcher, 2, |event| {
        matches!(event, FileEvent::Removed(_)) && is_about(event, &path)
    });
    assert!(event.is_some(), "no removal event");
}

#[test]
fn the_watcher_ignores_subfolders() {
    let dir = common::temp_dir("watch-flat");
    let sub = dir.join("sub");
    std::fs::create_dir(&sub).unwrap();
    let watcher = FolderWatcher::start(&[dir.to_path_buf()]).unwrap();
    let inside: PathBuf = sub.join("deep.bmp");

    std::fs::write(&inside, b"x").unwrap();

    let event = wait_for(&watcher, 1, |event| is_about(event, &inside));
    assert!(event.is_none(), "watched a subfolder: {event:?}");
}

#[test]
fn watching_a_folder_that_does_not_exist_is_an_error() {
    let dir = common::temp_dir("watch-missing");

    assert!(FolderWatcher::start(&[dir.join("gone")]).is_err());
}

#[test]
fn the_watcher_reports_a_rename_as_gone_and_new() {
    let dir = common::temp_dir("watch-rename");
    let (from, to) = (dir.join("before.bmp"), dir.join("after.bmp"));
    std::fs::write(&from, b"x").unwrap();
    let watcher = FolderWatcher::start(&[dir.to_path_buf()]).unwrap();

    std::fs::rename(&from, &to).unwrap();

    let gone = wait_for(&watcher, 2, |event| {
        matches!(event, FileEvent::Removed(_)) && is_about(event, &from)
    });
    let new = wait_for(&watcher, 2, |event| {
        matches!(event, FileEvent::Changed(_)) && is_about(event, &to)
    });
    assert!(gone.is_some(), "no event for the old name");
    assert!(new.is_some(), "no event for the new name");
}

#[test]
fn a_watcher_whose_source_died_says_so_instead_of_idling() {
    let (sender, receiver) = std::sync::mpsc::channel();
    let watcher = FolderWatcher::from_events(receiver);
    sender
        .send(FileEvent::Changed(PathBuf::from("a.png")))
        .unwrap();

    assert_eq!(
        watcher.recv_timeout(Duration::from_millis(10)),
        Poll::Event(FileEvent::Changed(PathBuf::from("a.png")))
    );
    assert_eq!(watcher.recv_timeout(Duration::from_millis(10)), Poll::Idle);
    drop(sender);
    assert_eq!(
        watcher.recv_timeout(Duration::from_millis(10)),
        Poll::Disconnected
    );
}

#[test]
fn a_folder_added_to_a_running_watcher_delivers_events() {
    let first = common::temp_dir("watch-add-first");
    let later = common::temp_dir("watch-add-later");
    let mut watcher = FolderWatcher::start(&[first.to_path_buf()]).unwrap();
    let path = later.join("late.bmp");

    watcher.add(&later).unwrap();
    std::fs::write(&path, b"x").unwrap();

    let event = wait_for(&watcher, 2, |event| is_about(event, &path));
    assert!(event.is_some(), "no event from the added folder");
}

#[test]
fn adding_a_missing_folder_is_an_error() {
    let dir = common::temp_dir("watch-add-missing");
    let mut watcher = FolderWatcher::start(&[dir.to_path_buf()]).unwrap();

    assert!(watcher.add(&dir.join("gone")).is_err());
}

#[test]
fn a_removed_folder_stops_delivering_events() {
    let dir = common::temp_dir("watch-remove");
    let mut watcher = FolderWatcher::start(&[dir.to_path_buf()]).unwrap();
    let path = dir.join("after.bmp");

    watcher.remove(&dir);
    // Releasing the OS watch is asynchronous: let it settle before writing.
    std::thread::sleep(Duration::from_millis(300));
    std::fs::write(&path, b"x").unwrap();

    assert!(wait_for(&watcher, 1, |event| is_about(event, &path)).is_none());
}

#[test]
fn the_probe_says_a_file_in_a_missing_folder_is_missing() {
    let dir = common::temp_dir("probe-missing-folder");

    assert_eq!(WindowsFiles.stat(&dir.join("gone").join("a.png")), Ok(None));
}

#[test]
fn the_probe_handles_paths_longer_than_260_characters() {
    let dir = common::temp_dir("probe-long");
    let mut deep = dir.to_path_buf();
    while deep.as_os_str().len() < 300 {
        deep.push("a-fairly-long-folder-name-to-pad-the-path");
    }
    // std adds the `\?\` prefix itself when creating the file.
    std::fs::create_dir_all(&deep).unwrap();
    let path = deep.join("shot.png");
    std::fs::write(&path, b"12345").unwrap();
    assert!(path.as_os_str().len() > 260);

    let stat = WindowsFiles.stat(&path).unwrap();

    assert_eq!(
        stat.map(|s| s.size),
        Some(5),
        "long path must not look deleted"
    );
}

#[test]
fn the_probe_reports_the_modified_time_in_milliseconds() {
    let dir = common::temp_dir("probe-millis");
    let path = dir.join("shot.png");
    let file = std::fs::File::create(&path).unwrap();
    let wanted = std::time::UNIX_EPOCH + Duration::from_millis(1_795_870_800_250);
    file.set_modified(wanted).unwrap();
    drop(file);

    let stat = WindowsFiles.stat(&path).unwrap().unwrap();

    assert_eq!(stat.modified, 1_795_870_800_250);
}

fn wait_for_event_in(folders: &WatchedFolders, seconds: u64, path: &Path) -> bool {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < deadline {
        if let Poll::Event(event) = folders.recv_timeout(Duration::from_millis(100)) {
            if is_about(&event, path) {
                return true;
            }
        }
    }
    false
}

#[test]
fn a_missing_folder_is_picked_up_once_it_exists() {
    let root = common::temp_dir("keep-missing");
    let later = root.join("later");
    let mut folders = WatchedFolders::start(std::slice::from_ref(&later)).unwrap();
    assert_eq!(folders.missing(), std::slice::from_ref(&later));
    assert!(folders.check().is_empty(), "still missing");

    std::fs::create_dir(&later).unwrap();
    let path = later.join("a.bmp");

    assert_eq!(folders.check(), vec![FolderChange::Appeared(later.clone())]);
    std::fs::write(&path, b"x").unwrap();
    assert!(wait_for_event_in(&folders, 2, &path));
}

#[test]
fn a_watched_folder_that_is_deleted_and_recreated_is_watched_again() {
    let root = common::temp_dir("keep-recreated");
    let shots = root.join("Screenshots");
    std::fs::create_dir(&shots).unwrap();
    let mut folders = WatchedFolders::start(std::slice::from_ref(&shots)).unwrap();
    assert!(folders.check().is_empty());

    std::fs::remove_dir_all(&shots).unwrap();
    assert_eq!(folders.check(), vec![FolderChange::Vanished(shots.clone())]);
    assert_eq!(folders.missing(), std::slice::from_ref(&shots));

    // Windows recreates the folder on the next snip.
    std::fs::create_dir(&shots).unwrap();
    assert_eq!(folders.check(), vec![FolderChange::Appeared(shots.clone())]);
    let path = shots.join("snip.bmp");
    std::fs::write(&path, b"x").unwrap();
    assert!(
        wait_for_event_in(&folders, 2, &path),
        "events must flow after recreating the folder"
    );
}

#[test]
fn captures_folder_is_an_absolute_path() {
    let path = folders::captures().unwrap();

    assert!(path.is_absolute(), "got {}", path.display());
    assert!(
        path.ends_with("Captures") || path.is_dir(),
        "{}",
        path.display()
    );
}

#[test]
fn a_folder_has_a_different_id_after_it_is_deleted_and_recreated() {
    let root = common::temp_dir("file-id");
    let dir = root.join("w");
    std::fs::create_dir(&dir).unwrap();
    let first = lakta_windows::files::file_id(&dir).unwrap();
    assert_eq!(first, lakta_windows::files::file_id(&dir).unwrap());

    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::create_dir(&dir).unwrap();

    assert_ne!(first, lakta_windows::files::file_id(&dir).unwrap());
}

#[test]
fn a_folder_recreated_between_two_checks_is_watched_again() {
    let root = common::temp_dir("keep-quick");
    let shots = root.join("w");
    std::fs::create_dir(&shots).unwrap();
    let mut folders = WatchedFolders::start(std::slice::from_ref(&shots)).unwrap();
    assert!(folders.check().is_empty());

    // Deleted and back within one check interval: `is_dir` never saw it gone.
    std::fs::remove_dir_all(&shots).unwrap();
    std::thread::sleep(Duration::from_millis(1300));
    std::fs::create_dir(&shots).unwrap();

    assert_eq!(
        folders.check(),
        vec![FolderChange::Recreated(shots.clone())]
    );
    assert!(folders.check().is_empty(), "only reported once");
    let path = shots.join("snip.bmp");
    std::fs::write(&path, b"x").unwrap();
    assert!(
        wait_for_event_in(&folders, 2, &path),
        "events must flow after the folder was recreated"
    );
}

#[test]
fn a_temp_dir_is_removed_when_dropped() {
    let path = {
        let dir = common::temp_dir("guard");
        std::fs::write(dir.join("a.txt"), b"x").unwrap();
        assert!(dir.is_dir());
        dir.to_path_buf()
    };

    assert!(!path.exists(), "{} was left behind", path.display());
}

#[test]
fn the_same_bytes_hash_the_same_and_different_bytes_differ() {
    let dir = common::temp_dir("probe-hash");
    let (a, copy, other) = (dir.join("a.png"), dir.join("copy.png"), dir.join("b.png"));
    // Bigger than the streaming buffer, so a bug in chunking would show.
    let bytes: Vec<u8> = (0..300_000_u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&a, &bytes).unwrap();
    std::fs::write(&copy, &bytes).unwrap();
    let mut changed = bytes.clone();
    changed[299_999] ^= 1;
    std::fs::write(&other, &changed).unwrap();

    let hash = |path: &Path| WindowsFiles.content_hash(path).unwrap();

    assert_eq!(hash(&a), hash(&copy));
    assert_ne!(hash(&a), hash(&other));
    assert!(WindowsFiles.content_hash(&dir.join("missing.png")).is_err());
}

#[test]
fn a_waker_ends_an_idle_wait_early() {
    let dir = common::temp_dir("watch-wake");
    let watcher = WatchedFolders::start(&[dir.to_path_buf()]).unwrap();
    let waker = watcher.waker().unwrap();

    let waiting = std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let poll = watcher.recv_timeout(Duration::from_secs(30));
        (poll, started.elapsed())
    });
    std::thread::sleep(Duration::from_millis(100));
    waker.wake();

    let (poll, waited) = waiting.join().unwrap();
    assert_eq!(poll, Poll::Event(FileEvent::Wake));
    assert!(waited < Duration::from_secs(5), "waited {waited:?}");
}

#[test]
fn the_watched_folders_can_be_swapped_while_running() {
    let root = common::temp_dir("swap-folders");
    let (first, second, later) = (root.join("first"), root.join("second"), root.join("later"));
    std::fs::create_dir(&first).unwrap();
    std::fs::create_dir(&second).unwrap();
    let mut folders = WatchedFolders::start(std::slice::from_ref(&first)).unwrap();

    // The first folder spelled in another letter case is the same folder.
    let respelled = PathBuf::from(first.to_string_lossy().to_uppercase());
    let added = folders.set_folders(&[respelled, second.clone(), later.clone()]);

    assert_eq!(added, vec![second.clone()], "only a new, existing folder");
    assert_eq!(folders.watched(), [first.clone(), second.clone()]);
    assert_eq!(folders.missing(), std::slice::from_ref(&later));
    let path = second.join("a.bmp");
    std::fs::write(&path, b"x").unwrap();
    assert!(wait_for_event_in(&folders, 2, &path));

    // Folders no longer wanted stop being watched, missing ones included.
    let added = folders.set_folders(std::slice::from_ref(&second));
    assert!(added.is_empty());
    assert_eq!(folders.watched(), std::slice::from_ref(&second));
    assert!(folders.missing().is_empty());
}
