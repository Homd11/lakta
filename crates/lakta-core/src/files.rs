//! Rules about which files Lakta reads.

use std::path::{Path, PathBuf};

/// Whether Lakta indexes this file, judged by its extension.
pub fn is_indexable_image(path: &Path) -> bool {
    const EXTENSIONS: [&str; 4] = ["png", "jpg", "jpeg", "bmp"];
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            EXTENSIONS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

/// The one form every path is compared in: Unicode lower case (SQLite's
/// `NOCASE` folds ASCII only, so it is never used to compare), one kind of
/// slash, and no trailing slash. The live queue, the folder tests, the
/// removed-from-search list and the settings all use it.
pub fn path_key(path: &Path) -> String {
    path.to_string_lossy()
        .to_lowercase()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_owned()
}

/// Whether a file's Windows attributes mean its bytes live only in the cloud.
///
/// Reading such a file would download it (OneDrive, or any other cloud-files
/// provider), so Lakta must skip it.
pub fn is_cloud_only(attributes: u32) -> bool {
    attributes & (ATTR_OFFLINE | ATTR_RECALL_ON_OPEN | ATTR_RECALL_ON_DATA_ACCESS) != 0
}

/// What a folder holds, as far as Lakta is concerned.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FolderCounts {
    /// Images Lakta can read right now.
    pub local_images: usize,
    /// Images whose bytes live only in the cloud; Lakta skips them.
    pub cloud_only_images: usize,
    /// Everything else (videos, documents, …).
    pub other_files: usize,
}

/// Counts files from `(path, attributes)` pairs.
pub fn count_folder<'a>(entries: impl IntoIterator<Item = (&'a Path, u32)>) -> FolderCounts {
    let mut counts = FolderCounts::default();
    for (path, attributes) in entries {
        if !is_indexable_image(path) {
            counts.other_files += 1;
        } else if is_cloud_only(attributes) {
            counts.cloud_only_images += 1;
        } else {
            counts.local_images += 1;
        }
    }
    counts
}

/// `FILE_ATTRIBUTE_OFFLINE`
pub const ATTR_OFFLINE: u32 = 0x0000_1000;
/// `FILE_ATTRIBUTE_RECALL_ON_OPEN`
pub const ATTR_RECALL_ON_OPEN: u32 = 0x0004_0000;
/// `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS`
pub const ATTR_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

#[cfg(test)]
mod tests {
    use super::*;

    const ATTR_ARCHIVE: u32 = 0x20;
    const ATTR_PINNED: u32 = 0x0008_0000;

    #[test]
    fn one_folder_has_one_key_whatever_its_spelling() {
        let spellings = [r"C:\Shots\Ünï", r"c:\SHOTS\ÜNÏ\", "C:/Shots/ünï/"];

        let keys: Vec<String> = spellings
            .iter()
            .map(|spelling| path_key(Path::new(spelling)))
            .collect();

        assert_eq!(keys[0], r"c:\shots\ünï");
        assert!(keys.iter().all(|key| *key == keys[0]), "{keys:?}");
    }

    #[test]
    fn accepts_common_screenshot_formats_in_any_case() {
        for name in ["a.png", "b.PNG", "c.jpg", "d.JPEG", "e.jpeg", "f.bmp"] {
            assert!(
                is_indexable_image(Path::new(name)),
                "{name} should be indexed"
            );
        }
    }

    #[test]
    fn rejects_videos_and_other_files() {
        for name in [
            "clip.mp4",
            "notes.txt",
            "photo.png.tmp",
            "noext",
            "archive.zip",
        ] {
            assert!(
                !is_indexable_image(Path::new(name)),
                "{name} should be skipped"
            );
        }
    }

    #[test]
    fn local_files_are_not_cloud_only() {
        assert!(!is_cloud_only(ATTR_ARCHIVE));
        assert!(!is_cloud_only(ATTR_ARCHIVE | ATTR_PINNED));
    }

    #[test]
    fn counts_local_images_cloud_only_images_and_other_files() {
        let entries = [
            (Path::new("a.png"), ATTR_ARCHIVE),
            (Path::new("b.jpg"), ATTR_ARCHIVE | ATTR_PINNED),
            (Path::new("c.png"), ATTR_RECALL_ON_DATA_ACCESS),
            (Path::new("clip.mp4"), ATTR_ARCHIVE),
            (Path::new("cloud.mp4"), ATTR_RECALL_ON_DATA_ACCESS),
        ];

        assert_eq!(
            count_folder(entries),
            FolderCounts {
                local_images: 2,
                cloud_only_images: 1,
                other_files: 2,
            }
        );
    }

    #[test]
    fn recall_and_offline_attributes_mean_cloud_only() {
        assert!(is_cloud_only(ATTR_ARCHIVE | ATTR_RECALL_ON_DATA_ACCESS));
        assert!(is_cloud_only(ATTR_RECALL_ON_OPEN));
        assert!(is_cloud_only(ATTR_OFFLINE));
    }
}

/// The folders to watch: only `explicit` ones if the user gave any;
/// otherwise the Screenshots folder, plus Game Bar's `Captures` folder
/// when it exists. Duplicates (ignoring case) are dropped.
pub fn watch_folders(
    explicit: &[PathBuf],
    screenshots: &Path,
    captures: Option<&Path>,
    is_dir: impl Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    let mut wanted: Vec<PathBuf> = if explicit.is_empty() {
        let mut defaults = vec![screenshots.to_owned()];
        // Only if it exists: most PCs never record a game clip.
        defaults.extend(captures.filter(|c| is_dir(c)).map(Path::to_owned));
        defaults
    } else {
        explicit.to_vec()
    };
    let mut seen = Vec::new();
    wanted.retain(|folder| {
        let key = folder.to_string_lossy().to_lowercase();
        let new = !seen.contains(&key);
        seen.push(key);
        new
    });
    wanted
}

#[cfg(test)]
mod watch_folder_tests {
    use super::*;

    fn captures() -> Option<&'static Path> {
        Some(Path::new(r"D:\Clips\Captures"))
    }

    fn exists(path: &Path) -> bool {
        path.ends_with("Captures")
    }

    #[test]
    fn by_default_watches_screenshots_and_game_bar_captures() {
        let folders = watch_folders(
            &[],
            Path::new(r"C:\Pictures\Screenshots"),
            captures(),
            exists,
        );

        assert_eq!(
            folders,
            vec![
                PathBuf::from(r"C:\Pictures\Screenshots"),
                PathBuf::from(r"D:\Clips\Captures"),
            ]
        );
    }

    #[test]
    fn game_bar_captures_are_skipped_when_the_folder_does_not_exist() {
        let folders = watch_folders(
            &[],
            Path::new(r"C:\Pictures\Screenshots"),
            captures(),
            |_| false,
        );

        assert_eq!(folders, vec![PathBuf::from(r"C:\Pictures\Screenshots")]);
    }

    #[test]
    fn without_a_captures_folder_only_screenshots_are_watched() {
        let folders = watch_folders(&[], Path::new(r"C:\Shots"), None, exists);

        assert_eq!(folders, vec![PathBuf::from(r"C:\Shots")]);
    }

    #[test]
    fn explicit_folders_replace_the_defaults() {
        let folders = watch_folders(
            &[PathBuf::from(r"D:\Mine"), PathBuf::from(r"d:\mine")],
            Path::new(r"C:\Shots"),
            captures(),
            exists,
        );

        assert_eq!(folders, vec![PathBuf::from(r"D:\Mine")]);
    }
}
