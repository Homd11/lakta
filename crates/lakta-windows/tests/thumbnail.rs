//! Thumbnail adapter tests, on generated images.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

mod common;

use std::path::Path;

use lakta_windows::thumbnail;
use windows::Graphics::Imaging::BitmapDecoder;
use windows::Storage::{FileAccessMode, StorageFile};
use windows::core::HSTRING;

/// Writes a generated BMP of text on white and returns its path's folder guard.
fn bmp_in(dir: &common::TempDir, name: &str, width: u32, height: u32) -> std::path::PathBuf {
    let image = common::render_text("Invoice 4512", width, height, 48, false);
    let path = dir.join(name);
    common::write_bmp(&image, &path);
    path
}

/// The pixel size of the image file at `path`, by decoding it.
fn decoded_size(path: &Path) -> (u32, u32) {
    let full = std::path::absolute(path).unwrap();
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(full.as_os_str()))
        .unwrap()
        .join()
        .unwrap();
    let stream = file
        .OpenAsync(FileAccessMode::Read)
        .unwrap()
        .join()
        .unwrap();
    let decoder = BitmapDecoder::CreateAsync(&stream).unwrap().join().unwrap();
    (
        decoder.PixelWidth().unwrap(),
        decoder.PixelHeight().unwrap(),
    )
}

#[test]
fn a_large_image_is_scaled_to_fit_400_keeping_its_shape() {
    let dir = common::temp_dir("thumb-large");
    let source = bmp_in(&dir, "wide.bmp", 1600, 800);
    let dest = dir.join("wide.jpg");

    thumbnail::write(&source, &dest).unwrap();

    assert_eq!(decoded_size(&dest), (400, 200));
    let bytes = std::fs::read(&dest).unwrap();
    assert_eq!(&bytes[..2], &[0xFF, 0xD8], "a JPEG file");
}

#[test]
fn a_tall_image_is_limited_by_its_height() {
    let dir = common::temp_dir("thumb-tall");
    let source = bmp_in(&dir, "tall.bmp", 600, 1200);
    let dest = dir.join("tall.jpg");

    thumbnail::write(&source, &dest).unwrap();

    assert_eq!(decoded_size(&dest), (200, 400));
}

#[test]
fn a_small_image_is_never_enlarged() {
    let dir = common::temp_dir("thumb-small");
    let source = bmp_in(&dir, "small.bmp", 300, 100);
    let dest = dir.join("small.jpg");

    thumbnail::write(&source, &dest).unwrap();

    assert_eq!(decoded_size(&dest), (300, 100));
}

#[test]
fn writing_leaves_only_the_thumbnail_behind() {
    let dir = common::temp_dir("thumb-atomic");
    let source = bmp_in(&dir, "a.bmp", 800, 400);
    let dest = dir.join("a.jpg");

    thumbnail::write(&source, &dest).unwrap();
    thumbnail::write(&source, &dest).unwrap();

    let mut names: Vec<String> = std::fs::read_dir(&*dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, vec!["a.bmp", "a.jpg"]);
}

#[test]
fn a_file_that_is_not_an_image_fails_and_writes_nothing() {
    let dir = common::temp_dir("thumb-bad");
    let source = dir.join("not-an-image.png");
    std::fs::write(&source, b"just text").unwrap();
    let dest = dir.join("out.jpg");

    assert!(thumbnail::write(&source, &dest).is_err());
    assert!(!dest.exists());
}
