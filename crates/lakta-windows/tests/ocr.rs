//! Windows OCR adapter tests. Language-specific tests skip, with a message,
//! when that OCR language isn't installed on the PC running them.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

mod common;

use lakta_windows::Error;
use lakta_windows::ocr::{self, Ocr};

fn installed(prefix: &str) -> Option<String> {
    ocr::installed_languages()
        .unwrap()
        .into_iter()
        .find(|tag| tag.to_ascii_lowercase().starts_with(prefix))
}

#[test]
fn every_installed_language_can_create_an_engine() {
    let languages = ocr::installed_languages().unwrap();

    for tag in &languages {
        assert!(
            Ocr::new(tag).is_ok(),
            "could not create an engine for {tag}"
        );
    }
}

#[test]
fn creating_an_engine_for_a_missing_language_fails_clearly() {
    let result = Ocr::new("xx-XX");

    assert!(matches!(result, Err(Error::OcrLanguageNotInstalled(tag)) if tag == "xx-XX"));
}

#[test]
fn the_user_has_at_least_one_preferred_language() {
    assert!(!ocr::preferred_languages().unwrap().is_empty());
}

#[test]
fn reads_english_text_from_pixels() {
    let Some(english) = installed("en") else {
        eprintln!("skipped: no English OCR language installed");
        return;
    };
    let image = common::render_text("LAKTA SEARCH 2026", 900, 200, 64, false);

    let output = Ocr::new(&english)
        .unwrap()
        .recognize_bgra8(image.width, image.height, &image.pixels)
        .unwrap();

    assert!(output.text.contains("LAKTA"), "got: {:?}", output.text);
}

#[test]
fn reads_arabic_text_from_pixels() {
    let Some(arabic) = installed("ar") else {
        eprintln!("skipped: no Arabic OCR language installed");
        return;
    };
    let image = common::render_text("فاتورة الكهرباء", 900, 200, 64, true);

    let output = Ocr::new(&arabic)
        .unwrap()
        .recognize_bgra8(image.width, image.height, &image.pixels)
        .unwrap();

    assert!(output.text.contains("فاتور"), "got: {:?}", output.text);
}

#[test]
fn reads_text_from_an_image_file() {
    let Some(english) = installed("en") else {
        eprintln!("skipped: no English OCR language installed");
        return;
    };
    let dir = common::temp_dir("ocr-file");
    let path = dir.join("invoice.bmp");
    common::write_bmp(
        &common::render_text("INVOICE 4512", 900, 200, 64, false),
        &path,
    );

    let output = Ocr::new(&english).unwrap().recognize_file(&path).unwrap();

    assert!(output.text.contains("INVOICE"), "got: {:?}", output.text);
}

#[test]
fn reports_the_original_size_of_a_scaled_image() {
    let Some(english) = installed("en") else {
        eprintln!("skipped: no English OCR language installed");
        return;
    };
    let width = ocr::max_image_dimension().unwrap() + 2000;
    let dir = common::temp_dir("ocr-size");
    let path = dir.join("big.bmp");
    common::write_bmp(&common::render_text("SIZE", width, 2000, 160, false), &path);

    let output = Ocr::new(&english).unwrap().recognize_file(&path).unwrap();

    assert_eq!((output.width, output.height), (width, 2000));
}

#[test]
fn reads_text_from_an_image_larger_than_the_engine_limit() {
    let Some(english) = installed("en") else {
        eprintln!("skipped: no English OCR language installed");
        return;
    };
    // Wider than the engine accepts, so it only works if Lakta scales it down.
    // Kept at a moderate aspect ratio: Windows OCR itself gets unreliable on
    // extremely thin images (e.g. 1080x9000), with or without scaling.
    let width = ocr::max_image_dimension().unwrap() + 2000;
    let dir = common::temp_dir("ocr-large");
    let path = dir.join("ultrawide.bmp");
    common::write_bmp(
        &common::render_text("ULTRAWIDE", width, 2000, 160, false),
        &path,
    );

    let output = Ocr::new(&english).unwrap().recognize_file(&path).unwrap();

    assert!(output.text.contains("ULTRAWIDE"), "got: {:?}", output.text);
}

#[test]
fn a_missing_file_is_an_error() {
    let Some(english) = installed("en") else {
        eprintln!("skipped: no English OCR language installed");
        return;
    };

    let result = Ocr::new(&english)
        .unwrap()
        .recognize_file(std::path::Path::new("Z:\\does\\not\\exist.png"));

    assert!(result.is_err());
}
