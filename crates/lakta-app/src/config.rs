//! Where Lakta keeps its data and which folders it watches.
//!
//! Two environment variables override the real locations, so the app can be
//! tried on a temporary index and generated images without touching a real
//! Screenshots folder (see CONTRIBUTING.md):
//!
//! - `LAKTA_DATA_DIR`: the folder for the index, thumbnails, settings and the
//!   WebView2 profile.
//! - `LAKTA_FOLDERS`: the folders to watch, separated by `;`.

use std::path::PathBuf;

use lakta_core::files::watch_folders;
use lakta_windows::folders;

/// The data folder: `LAKTA_DATA_DIR`, or `%LOCALAPPDATA%\Lakta`.
pub fn data_dir() -> Result<PathBuf, String> {
    match std::env::var_os("LAKTA_DATA_DIR").filter(|value| !value.is_empty()) {
        Some(dir) => Ok(PathBuf::from(dir)),
        None => folders::lakta_data_dir().map_err(|error| error.to_string()),
    }
}

/// The folders to watch: `LAKTA_FOLDERS`, or the Screenshots folder plus
/// Game Bar's captures folder when it exists.
pub fn watched_folders() -> Vec<PathBuf> {
    if let Some(list) = folders_from_env() {
        return list;
    }
    let Ok(screenshots) = folders::screenshots() else {
        return Vec::new();
    };
    let captures = folders::captures().ok();
    watch_folders(&[], &screenshots, captures.as_deref(), |path| path.is_dir())
}

/// The folders `LAKTA_FOLDERS` names, if it names any. While it is set the
/// folder settings can't be changed.
pub fn folders_from_env() -> Option<Vec<PathBuf>> {
    std::env::var("LAKTA_FOLDERS")
        .ok()
        .map(|text| parse_folder_list(&text))
        .filter(|list| !list.is_empty())
}

/// `C:\a;D:\b` as a list of folders; empty pieces are ignored.
pub fn parse_folder_list(text: &str) -> Vec<PathBuf> {
    text.split(';')
        .map(str::trim)
        .filter(|piece| !piece.is_empty())
        .map(PathBuf::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_split_on_semicolons() {
        assert_eq!(
            parse_folder_list(r"C:\one; D:\two ;;"),
            vec![PathBuf::from(r"C:\one"), PathBuf::from(r"D:\two")]
        );
    }

    #[test]
    fn nothing_but_separators_is_no_folders() {
        assert!(parse_folder_list(" ; ;").is_empty());
        assert!(parse_folder_list("").is_empty());
    }
}
