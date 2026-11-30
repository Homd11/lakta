//! Clipboard adapter tests.
//!
//! These overwrite the real clipboard, so they are `#[ignore]`d. Run them on
//! purpose with `cargo test -p lakta-windows --test clipboard -- --ignored
//! --test-threads=1`.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

mod common;

use lakta_windows::{Error, clipboard};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW,
};
use windows::Win32::System::Ole::{CF_DIB, CF_UNICODETEXT};
use windows::core::w;

fn available(format: u32) -> bool {
    unsafe { OpenClipboard(None) }.unwrap();
    let there = unsafe { IsClipboardFormatAvailable(format) }.is_ok();
    unsafe { CloseClipboard() }.unwrap();
    there
}

#[test]
fn a_missing_file_is_reported_without_touching_the_clipboard() {
    let dir = common::temp_dir("clip-missing");

    let error = clipboard::set_image(&dir.join("gone.png")).unwrap_err();

    assert!(matches!(error, Error::Missing(_)));
}

#[test]
#[ignore = "overwrites the real clipboard"]
fn an_image_is_offered_as_a_dib_and_as_a_png() {
    let dir = common::temp_dir("clip-image");
    let path = dir.join("a.bmp");
    common::write_bmp(
        &common::render_text("Invoice 4512", 300, 120, 40, false),
        &path,
    );

    clipboard::set_image(&path).unwrap();

    assert!(available(CF_DIB.0.into()));
    let png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    assert!(available(png));
}

#[test]
#[ignore = "overwrites the real clipboard"]
fn text_is_offered_as_unicode_text() {
    clipboard::set_text("مرحبا hello").unwrap();

    assert!(available(CF_UNICODETEXT.0.into()));
    unsafe { OpenClipboard(None) }.unwrap();
    let handle = unsafe { GetClipboardData(CF_UNICODETEXT.0.into()) };
    unsafe { CloseClipboard() }.unwrap();
    assert!(handle.is_ok());
}
