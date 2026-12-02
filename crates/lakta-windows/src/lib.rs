//! Thin Windows adapters for Lakta.
//!
//! Each module wraps one Windows API with as little logic as possible; the
//! decisions live in `lakta-core`. Everything here is Windows-only.
#![cfg(windows)]

pub mod autostart;
pub mod clipboard;
mod com;
pub mod files;
pub mod focus;
pub mod folders;
pub mod foreground;
pub mod hint;
pub mod hotkey;
pub mod ocr;
pub mod picker;
pub mod processes;
pub mod shell;
pub mod system;
pub mod thumbnail;
pub mod watcher;
pub mod window_frame;

/// Errors from Windows adapters.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Windows API error: {0}")]
    Windows(#[from] windows::core::Error),
    #[error("the OCR language {0} is not installed on this PC")]
    OcrLanguageNotInstalled(String),
    #[error("invalid image data: {0}")]
    InvalidImage(String),
    #[error("could not watch folders: {0}")]
    Watch(String),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0} is not there any more")]
    Missing(std::path::PathBuf),
    #[error("another app is using the clipboard")]
    ClipboardBusy,
    #[error("could not watch which window is in front")]
    Foreground,
    #[error("shell error: {0}")]
    Shell(String),
}

pub type Result<T> = std::result::Result<T, Error>;
