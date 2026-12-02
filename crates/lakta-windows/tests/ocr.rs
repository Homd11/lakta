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
fn reports_the_original_size_of_a_tiled_image() {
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
    // Wider than the engine accepts, so it only works if Lakta tiles it. The
    // right-aligned line sits only in the second tile, the left one only in
    // the first. Normal-sized text: Windows OCR is erratic on a single huge
    // word in a mostly empty canvas, which isn't what screenshots look like.
    let width = ocr::max_image_dimension().unwrap() + 2000;
    let lines = [
        common::Line {
            text: "Alpha topline invoice",
            top: 40,
            rtl: false,
        },
        common::Line {
            text: "Charlie bottom error",
            top: 1800,
            rtl: true,
        },
    ];
    let dir = common::temp_dir("ocr-large");
    let path = dir.join("ultrawide.bmp");
    common::write_bmp(&common::render_lines(&lines, width, 2000, 24), &path);

    let output = Ocr::new(&english).unwrap().recognize_file(&path).unwrap();

    for word in ["Alpha", "Charlie"] {
        assert!(
            output.text.contains(word),
            "{word} missing from {:?}",
            output.text
        );
    }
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

#[test]
fn reads_every_line_of_a_tall_screenshot() {
    let Some(english) = installed("en") else {
        eprintln!("skipped: no English OCR language installed");
        return;
    };
    // Without tiling, Windows OCR found only 1 of these 3 lines.
    let lines = [
        common::Line {
            text: "Alpha topline invoice",
            top: 40,
            rtl: false,
        },
        common::Line {
            text: "Bravo middle receipt",
            top: 1750,
            rtl: false,
        },
        common::Line {
            text: "Charlie bottom error",
            top: 3380,
            rtl: false,
        },
    ];
    let dir = common::temp_dir("ocr-tall");
    let path = dir.join("tall.bmp");
    common::write_bmp(&common::render_lines(&lines, 1080, 3500, 22), &path);

    let output = Ocr::new(&english).unwrap().recognize_file(&path).unwrap();

    for word in ["Alpha", "Bravo", "Charlie"] {
        assert!(
            output.text.contains(word),
            "{word} missing from {:?}",
            output.text
        );
    }
}

#[test]
fn word_boxes_are_in_original_image_coordinates() {
    let Some(english) = installed("en") else {
        eprintln!("skipped: no English OCR language installed");
        return;
    };
    let lines = [common::Line {
        text: "Charlie bottom error",
        top: 3380,
        rtl: false,
    }];
    let dir = common::temp_dir("ocr-boxes");
    let path = dir.join("tall-boxes.bmp");
    common::write_bmp(&common::render_lines(&lines, 1080, 3500, 32), &path);

    let output = Ocr::new(&english).unwrap().recognize_file(&path).unwrap();
    let charlie = output
        .words
        .iter()
        .find(|word| word.text == "Charlie")
        .expect("Charlie recognized");

    assert!(
        (3370.0..3440.0).contains(&charlie.rect.y),
        "box at y = {}",
        charlie.rect.y
    );
}

#[test]
fn the_windows_recognizer_serves_each_enabled_language() {
    use lakta_core::engine::TextRecognizer;

    let Some(english) = installed("en") else {
        eprintln!("skipped: no English OCR language installed");
        return;
    };
    let dir = common::temp_dir("ocr-recognizer");
    let path = dir.join("hello.bmp");
    common::write_bmp(
        &common::render_text("HELLO LAKTA", 900, 200, 64, false),
        &path,
    );
    let recognizer = ocr::WindowsRecognizer::new(std::slice::from_ref(&english)).unwrap();

    let recognized = recognizer.recognize(&path, &english).unwrap();

    assert_eq!(recognizer.languages(), &[english]);
    assert!(recognized.words.iter().any(|word| word.text == "LAKTA"));
}

#[test]
fn accepts_paths_with_forward_slashes() {
    let Some(english) = installed("en") else {
        eprintln!("skipped: no English OCR language installed");
        return;
    };
    let dir = common::temp_dir("ocr-slashes");
    let path = dir.join("slashes.bmp");
    common::write_bmp(
        &common::render_text("FORWARD SLASH", 900, 200, 64, false),
        &path,
    );
    let slashed = std::path::PathBuf::from(path.to_string_lossy().replace('\\', "/"));

    let output = Ocr::new(&english)
        .unwrap()
        .recognize_file(&slashed)
        .unwrap();

    assert!(output.text.contains("SLASH"), "got: {:?}", output.text);
}

#[test]
fn accepts_relative_paths() {
    let Some(english) = installed("en") else {
        eprintln!("skipped: no English OCR language installed");
        return;
    };
    // Cargo runs integration tests from the crate folder.
    let dir = std::path::Path::new("target-test-relative");
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let relative = dir.join("relative.bmp");
    common::write_bmp(
        &common::render_text("RELATIVE PATH", 900, 200, 64, false),
        &relative,
    );

    let output = Ocr::new(&english).unwrap().recognize_file(&relative);
    let _ = std::fs::remove_dir_all(dir);

    assert!(output.unwrap().text.contains("RELATIVE"));
}

#[test]
fn every_installed_language_has_a_display_name_that_is_not_its_tag() {
    for tag in ocr::installed_languages().unwrap() {
        let name = ocr::language_name(&tag).unwrap();

        assert!(!name.is_empty(), "no name for {tag}");
        assert_ne!(name, tag);
    }
}
