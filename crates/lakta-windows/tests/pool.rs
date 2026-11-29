//! Real Windows OCR on worker threads, feeding the real engine, on
//! generated images.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

mod common;

use std::time::{Duration, Instant};

use lakta_core::engine::{Engine, Outcome};
use lakta_core::pool::{WorkerPool, pump};
use lakta_windows::files::WindowsFiles;
use lakta_windows::ocr::{self, WindowsRecognizer};
use lakta_windows::system::WindowsClock;

#[test]
fn workers_with_background_recognizers_index_a_folder() {
    let Some(english) = ocr::installed_languages()
        .unwrap()
        .into_iter()
        .find(|tag| tag.to_ascii_lowercase().starts_with("en"))
    else {
        eprintln!("skipped: needs English OCR");
        return;
    };
    let dir = common::temp_dir("pool-index");
    let words = ["Invoice", "Holiday", "Budget"];
    for (i, word) in words.iter().enumerate() {
        common::write_bmp(
            &common::render_text(word, 700, 160, 64, false),
            &dir.join(format!("shot{i}.bmp")),
        );
    }
    let engine = Engine::open_in_memory(WindowsRecognizer::new(&[]).unwrap(), WindowsClock)
        .unwrap()
        .with_probe(WindowsFiles);
    engine.reconcile(&[dir.to_path_buf()]).unwrap();
    let languages = vec![english];
    let pool = WorkerPool::start(2, move || ocr::background_recognizer(&languages)).unwrap();

    let started = Instant::now();
    let mut indexed = 0;
    while indexed < words.len() {
        assert!(started.elapsed() < Duration::from_secs(60), "timed out");
        indexed += pump(&engine, &pool, Duration::from_millis(50))
            .unwrap()
            .iter()
            .filter(|outcome| matches!(outcome, Outcome::Indexed(_)))
            .count();
    }

    // "Holiday" and "Budget" are read reliably; the first word is the one
    // that once lost a letter when engines started together.
    assert_eq!(engine.search("holiday").unwrap().len(), 1);
    assert_eq!(engine.search("budget").unwrap().len(), 1);
}
