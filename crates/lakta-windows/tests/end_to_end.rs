//! Real Windows OCR feeding the real engine, on generated images.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

mod common;

use std::path::Path;

use lakta_core::engine::Engine;
use lakta_windows::ocr::{self, WindowsRecognizer};
use lakta_windows::system::WindowsClock;

/// The installed OCR languages for these prefixes, or `None` to skip.
fn languages(prefixes: &[&str]) -> Option<Vec<String>> {
    let installed = ocr::installed_languages().unwrap();
    prefixes
        .iter()
        .map(|prefix| {
            installed
                .iter()
                .find(|tag| tag.to_ascii_lowercase().starts_with(prefix))
                .cloned()
        })
        .collect()
}

#[test]
fn an_arabic_screenshot_is_found_by_an_arabic_word() {
    let Some(languages) = languages(&["en", "ar"]) else {
        eprintln!("skipped: needs English and Arabic OCR");
        return;
    };
    let dir = common::temp_dir("e2e-arabic");
    let bill = dir.join("bill.bmp");
    common::write_bmp(
        &common::render_text("فاتورة الكهرباء", 900, 200, 64, true),
        &bill,
    );
    let chat = dir.join("chat.bmp");
    common::write_bmp(
        &common::render_text("See you tomorrow", 900, 200, 64, false),
        &chat,
    );

    let engine =
        Engine::open_in_memory(WindowsRecognizer::new(&languages).unwrap(), WindowsClock).unwrap();
    engine.index_file(&bill, 0).unwrap();
    engine.index_file(&chat, 0).unwrap();
    let hits = engine.search("فاتورة").unwrap();

    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, bill);
}

#[test]
fn a_mixed_line_is_stored_without_cross_language_junk() {
    let Some(languages) = languages(&["en", "ar"]) else {
        eprintln!("skipped: needs English and Arabic OCR");
        return;
    };
    // Separately, the English engine reads this as "Error 4512 öJ9j•lJ Invoice"
    // and the Arabic engine as "Error 4512 فاتورة lnvoice".
    let dir = common::temp_dir("e2e-mixed");
    let path = dir.join("mixed.bmp");
    common::write_bmp(
        &common::render_text("Invoice فاتورة 4512 Error", 1400, 200, 48, true),
        &path,
    );

    let engine =
        Engine::open_in_memory(WindowsRecognizer::new(&languages).unwrap(), WindowsClock).unwrap();
    engine.index_file(&path, 0).unwrap();
    let text = engine.text(Path::new(&path)).unwrap().unwrap();

    // "Invoic", not "Invoice": in about 1 of 8 runs, when tests start OCR
    // engines in parallel, Windows OCR drops the final "e" here. This test
    // is about the merge, not OCR quality; the junk checks below stay strict.
    for expected in ["Invoic", "فاتورة", "4512", "Error"] {
        assert!(text.contains(expected), "{expected} missing from {text:?}");
    }
    assert_eq!(
        text.matches("4512").count(),
        1,
        "duplicated number in {text:?}"
    );
    assert!(
        !text.contains("lnvoice"),
        "Arabic engine's Latin copy kept: {text:?}"
    );
    assert!(
        !text.contains("J9j"),
        "English engine's junk kept: {text:?}"
    );
}

#[test]
fn a_tall_screenshot_is_found_by_text_near_its_bottom() {
    let Some(languages) = languages(&["en"]) else {
        eprintln!("skipped: needs English OCR");
        return;
    };
    let lines = [
        common::Line {
            text: "Alpha topline invoice",
            top: 40,
            rtl: false,
        },
        common::Line {
            text: "Charlie bottom error",
            top: 3380,
            rtl: false,
        },
    ];
    let dir = common::temp_dir("e2e-tall");
    let path = dir.join("scrolling.bmp");
    common::write_bmp(&common::render_lines(&lines, 1080, 3500, 22), &path);

    let engine =
        Engine::open_in_memory(WindowsRecognizer::new(&languages).unwrap(), WindowsClock).unwrap();
    engine.index_file(&path, 0).unwrap();

    assert_eq!(engine.search("charlie").unwrap().len(), 1);
    assert_eq!(engine.search("alpha").unwrap().len(), 1);
    let text = engine.text(&path).unwrap().unwrap();
    assert_eq!(
        text.matches("Alpha").count(),
        1,
        "tile overlap duplicated text: {text:?}"
    );
}

#[test]
fn small_code_text_gains_no_tokens_from_the_arabic_engine() {
    use lakta_core::ocr_merge::{EngineOutput, merge};

    let Some(languages) = languages(&["en", "ar"]) else {
        eprintln!("skipped: needs English and Arabic OCR");
        return;
    };
    // Before the fix, the Arabic engine's reversed `}2,31` replaced the
    // English engine's `2,` and `31}` here.
    let code = [
        r#"{"userId": 4512, "status": "ok", "items": [1, 2, 3]}"#,
        r#"fn main() { println!("hello world"); }"#,
        "const total = price * 1.15; // includes VAT",
    ];
    let lines: Vec<common::Line> = code
        .iter()
        .enumerate()
        .map(|(i, text)| common::Line {
            text,
            top: 30 + i as i32 * 48,
            rtl: false,
        })
        .collect();
    let dir = common::temp_dir("e2e-code");
    let path = dir.join("code.bmp");
    common::write_bmp(&common::render_lines(&lines, 900, 260, 16), &path);

    let outputs: Vec<EngineOutput> = languages
        .iter()
        .map(|language| EngineOutput {
            language: language.clone(),
            words: ocr::Ocr::new(language)
                .unwrap()
                .recognize_file(&path)
                .unwrap()
                .words,
        })
        .collect();
    let english: Vec<String> = outputs[0].words.iter().map(|w| w.text.clone()).collect();
    let merged: Vec<String> = merge(&outputs).words().map(|w| w.text.clone()).collect();

    for token in &merged {
        let in_merged = merged.iter().filter(|t| *t == token).count();
        let in_english = english.iter().filter(|t| *t == token).count();
        assert!(
            in_merged <= in_english,
            "{token:?} came from the Arabic engine; merged {merged:?}, English {english:?}"
        );
    }
}
