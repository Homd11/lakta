//! `lakta`: the command-line tool.
//!
//! - `lakta doctor` prints everything needed to debug Lakta on a PC.
//! - `lakta bench` measures Windows OCR on a sample of screenshots and prints
//!   aggregate numbers only (never recognized text, unless `--show-text`).
//! - `lakta index` and `lakta search` index a folder and search it.
//! - `lakta run` watches folders and indexes new screenshots as they appear.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use lakta_core::bench::{ImageResult, Shape, classify_shape, count_different, per_language};
use lakta_core::engine::Clock;
use lakta_core::engine::{Engine, Outcome, thousands};
use lakta_core::files::{count_folder, is_cloud_only, is_indexable_image, watch_folders};
use lakta_core::lang::default_ocr_languages;
use lakta_core::ocr_merge::{EngineOutput, Word, merge};
use lakta_core::pool::{WorkerPool, default_workers, pump};
use lakta_core::query::civil_from_days;
use lakta_core::sample::sample;
use lakta_core::winver::{snipping_tool_saves_files, windows_product_name};
use lakta_windows::files::WindowsFiles;
use lakta_windows::ocr::WindowsRecognizer;
use lakta_windows::system::WindowsClock;
use lakta_windows::watcher::{FileEvent, FolderChange, Poll, WatchedFolders};
use lakta_windows::{files, folders, hotkey, ocr, system};

#[derive(Parser)]
#[command(
    name = "lakta",
    version,
    about = "Find screenshots by the text inside them"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print what Lakta sees on this PC, for bug reports.
    Doctor,
    /// Measure Windows OCR speed on a sample of screenshots (numbers only).
    Bench {
        /// Folder to sample from. Defaults to your Screenshots folder.
        folder: Option<PathBuf>,
        /// How many images to sample.
        #[arg(long, default_value_t = 50)]
        sample: usize,
        /// Worker counts to compare, comma-separated.
        #[arg(long, value_delimiter = ',', default_value = "1,2,4")]
        workers: Vec<usize>,
        /// Seed for picking the sample; the same seed picks the same images.
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// OCR languages to use. Defaults to the ones Lakta would enable.
        #[arg(long, value_delimiter = ',')]
        languages: Vec<String>,
        /// Also print recognized text. Contains your screenshots' content:
        /// for checking accuracy locally, never for posting.
        #[arg(long)]
        show_text: bool,
    },
    /// Index the screenshots in a folder (one pass, newest first).
    Index {
        /// Folder to index. Defaults to your Screenshots folder.
        folder: Option<PathBuf>,
        /// Index at most this many images (newest first).
        #[arg(long)]
        limit: Option<usize>,
        /// Database file. Defaults to Lakta's data folder.
        #[arg(long)]
        db: Option<PathBuf>,
    },
    /// Watch your screenshot folders and index new screenshots as they
    /// appear, until you press Ctrl+C.
    Run {
        /// Folder to watch (repeatable). Defaults to your Screenshots folder
        /// and Game Bar's captures folder.
        #[arg(long = "folder")]
        folders: Vec<PathBuf>,
        /// Database file. Defaults to Lakta's data folder.
        #[arg(long)]
        db: Option<PathBuf>,
        /// OCR worker threads. Defaults to half your CPU cores, at most 4.
        #[arg(long)]
        workers: Option<usize>,
    },
    /// Search indexed screenshots.
    Search {
        /// Words to look for; every word must match.
        #[arg(required = true)]
        query: Vec<String>,
        /// Database file. Defaults to Lakta's data folder.
        #[arg(long)]
        db: Option<PathBuf>,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Doctor => doctor(),
        Command::Index { folder, limit, db } => index(folder, limit, db),
        Command::Run {
            folders,
            db,
            workers,
        } => run(folders, db, workers),
        Command::Search { query, db } => search(&query.join(" "), db),
        Command::Bench {
            folder,
            sample,
            workers,
            seed,
            languages,
            show_text,
        } => bench(BenchOptions {
            folder,
            sample_size: sample,
            worker_counts: workers,
            seed,
            languages,
            show_text,
        }),
    }
}

fn doctor() -> Result<()> {
    println!("Lakta doctor (v{})", env!("CARGO_PKG_VERSION"));

    match system::windows_build() {
        Ok(build) => {
            let version = system::windows_display_version().unwrap_or_default();
            println!(
                "  Windows:              {} {version} (build {build})",
                windows_product_name(build)
            );
            let snips = if snipping_tool_saves_files(build) {
                "yes"
            } else {
                "no: Windows 10 only copies Win+Shift+S snips to the clipboard"
            };
            println!("  Snips saved as files: {snips}");
        }
        Err(error) => println!("  Windows:              unknown ({error})"),
    }

    let installed = ocr::installed_languages().unwrap_or_default();
    let preferred = ocr::preferred_languages().unwrap_or_default();
    println!("  OCR languages:        {}", list_or_none(&installed));
    println!("  Your languages:       {}", list_or_none(&preferred));
    println!(
        "  Enabled by default:   {}",
        list_or_none(&default_ocr_languages(&installed, &preferred))
    );
    if installed.is_empty() {
        println!(
            "                        No OCR language installed: add one in Windows Settings > Time & language > Language"
        );
    }

    match folders::screenshots() {
        Ok(path) => {
            println!("  Screenshots folder:   {}", path.display());
            match folder_entries(&path) {
                Ok(entries) => {
                    let counts =
                        count_folder(entries.iter().map(|(path, attrs)| (path.as_path(), *attrs)));
                    println!(
                        "                        {} local images, {} cloud-only (skipped), {} other files",
                        counts.local_images, counts.cloud_only_images, counts.other_files
                    );
                }
                Err(_) => println!("                        (doesn't exist yet)"),
            }
        }
        Err(error) => println!("  Screenshots folder:   unknown ({error})"),
    }

    let hotkey_state = if hotkey::is_available(hotkey::DEFAULT) {
        "available"
    } else {
        "TAKEN by another app; you'll need to pick another"
    };
    let hotkey_name = format!("Hotkey {}:", hotkey::DEFAULT.label());
    println!("  {hotkey_name:<22}{hotkey_state}");

    match folders::lakta_data_dir() {
        Ok(path) => {
            let state = if path.is_dir() {
                ""
            } else {
                " (not created yet)"
            };
            println!("  Lakta data folder:    {}{state}", path.display());
        }
        Err(error) => println!("  Lakta data folder:    unknown ({error})"),
    }

    println!();
    println!("Paths above include your Windows user name; remove it before posting publicly.");
    Ok(())
}

struct BenchOptions {
    folder: Option<PathBuf>,
    sample_size: usize,
    worker_counts: Vec<usize>,
    seed: u64,
    languages: Vec<String>,
    show_text: bool,
}

/// One OCR pass, with what the benchmark needs beyond the aggregate result.
struct Pass {
    image: usize,
    result: ImageResult,
    size: Option<(u32, u32)>,
    /// Raw text and words: printed for `--show-text`, and merged to compare runs.
    text: Option<(String, Vec<Word>)>,
}

fn bench(options: BenchOptions) -> Result<()> {
    let folder = chosen_folder(options.folder)?;
    let entries =
        folder_entries(&folder).with_context(|| format!("reading {}", folder.display()))?;
    let local_images: Vec<PathBuf> = entries
        .into_iter()
        .filter(|(path, attrs)| is_indexable_image(path) && !is_cloud_only(*attrs))
        .map(|(path, _)| path)
        .collect();
    if local_images.is_empty() {
        bail!("no local images in {}", folder.display());
    }

    let languages = if options.languages.is_empty() {
        let installed = ocr::installed_languages()?;
        default_ocr_languages(&installed, &ocr::preferred_languages()?)
    } else {
        options.languages
    };
    if languages.is_empty() {
        bail!("no OCR language installed on this PC");
    }

    let picked = sample(&local_images, options.sample_size, options.seed);
    println!(
        "Sample: {} of {} local images (seed {})",
        picked.len(),
        local_images.len(),
        options.seed
    );
    println!("Languages: {}", languages.join(", "));
    println!();

    let picked = Arc::new(picked);
    let languages = Arc::new(languages);
    let mut throughput: Vec<(usize, Duration)> = Vec::new();
    let mut first_run: Option<Vec<Pass>> = None;
    // The merged text of every image in each run, to compare worker counts.
    let mut merged_runs: Vec<(usize, Vec<Option<String>>)> = Vec::new();

    for &workers in &options.worker_counts {
        let workers = workers.max(1);
        let started = Instant::now();
        let passes = run_passes(&picked, &languages, workers)?;
        throughput.push((workers, started.elapsed()));
        merged_runs.push((workers, merged_texts(&passes, picked.len(), &languages)));
        if first_run.is_none() {
            first_run = Some(passes);
        }
    }

    let Some(first_run) = first_run else {
        bail!("no worker counts given");
    };
    let first_workers = throughput.first().map_or(1, |(workers, _)| *workers);

    println!("Per language ({first_workers} worker(s)):");
    let results: Vec<ImageResult> = first_run.iter().map(|pass| pass.result.clone()).collect();
    for report in per_language(&results) {
        let timing = report.timings.map_or_else(
            || "no successful passes".to_owned(),
            |t| {
                format!(
                    "mean {:>4} ms  median {:>4} ms  p95 {:>4} ms",
                    t.mean.as_millis(),
                    t.median.as_millis(),
                    t.p95.as_millis()
                )
            },
        );
        println!(
            "  {:<6} {timing}  text found {}/{}  failed {}",
            report.language, report.with_text, report.total, report.failed
        );
    }

    println!();
    println!("Throughput (all languages per image):");
    for (workers, elapsed) in &throughput {
        let per_second = picked.len() as f64 / elapsed.as_secs_f64();
        println!("  {workers} worker(s): {per_second:>5.1} images/s");
    }

    // Windows OCR once dropped a letter when many engines started at the
    // same moment, so check that parallel runs read what a single worker
    // reads. Counts only; never the text.
    if let Some((base_workers, base)) = merged_runs.first() {
        println!();
        println!(
            "Parallel quality check (images whose merged text differs from {base_workers} worker(s)):"
        );
        for (workers, texts) in merged_runs.iter().skip(1) {
            println!(
                "  {workers} worker(s): {} of {} images differ",
                count_different(base, texts),
                picked.len()
            );
        }
    }

    let max = ocr::max_image_dimension()?;
    let mut shapes = [0usize; 3];
    let mut seen = vec![false; picked.len()];
    for pass in &first_run {
        if let (Some((width, height)), false) = (pass.size, seen[pass.image]) {
            seen[pass.image] = true;
            let slot = match classify_shape(width, height, max) {
                Shape::Normal => 0,
                Shape::Long => 1,
                Shape::OverMax => 2,
            };
            shapes[slot] += 1;
        }
    }
    println!();
    println!(
        "Image shapes: {} normal, {} long (4:1 or thinner), {} over {max} px",
        shapes[0], shapes[1], shapes[2]
    );

    if let Some((workers, elapsed)) = throughput
        .iter()
        .min_by(|a, b| a.1.as_secs_f64().total_cmp(&b.1.as_secs_f64()))
    {
        let per_image = elapsed.as_secs_f64() / picked.len() as f64;
        let minutes = per_image * local_images.len() as f64 / 60.0;
        println!(
            "Estimated time to index all {} local images with {workers} worker(s): {minutes:.0} min",
            local_images.len()
        );
    }

    if options.show_text {
        println!();
        println!("Recognized text (local inspection only; don't post this):");
        for (image, path) in picked.iter().enumerate() {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut outputs = Vec::new();
            for language in languages.iter() {
                let Some((text, words)) = first_run
                    .iter()
                    .find(|pass| pass.image == image && &pass.result.language == language)
                    .and_then(|pass| pass.text.clone())
                else {
                    continue;
                };
                println!("--- {name} [{language}, raw]");
                println!("{text}");
                outputs.push(EngineOutput {
                    language: language.clone(),
                    words,
                });
            }
            println!("--- {name} [merged: what Lakta indexes and copies]");
            println!("{}", merge(&outputs).text());
        }
    }
    Ok(())
}

/// The database to use: `--db`, or `lakta.db` in Lakta's data folder.
fn database_path(db: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(db) = db {
        return Ok(db);
    }
    let dir = folders::lakta_data_dir()?;
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    Ok(dir.join("lakta.db"))
}

fn index(folder: Option<PathBuf>, limit: Option<usize>, db: Option<PathBuf>) -> Result<()> {
    let folder = chosen_folder(folder)?;
    let mut images: Vec<(PathBuf, std::time::SystemTime)> = folder_entries(&folder)
        .with_context(|| format!("reading {}", folder.display()))?
        .into_iter()
        .filter(|(path, attrs)| is_indexable_image(path) && !is_cloud_only(*attrs))
        .map(|(path, _)| {
            let modified = std::fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            (path, modified)
        })
        .collect();
    images.sort_by_key(|(_, modified)| std::cmp::Reverse(*modified));
    images.truncate(limit.unwrap_or(usize::MAX));

    let languages =
        default_ocr_languages(&ocr::installed_languages()?, &ocr::preferred_languages()?);
    if languages.is_empty() {
        bail!("no OCR language installed on this PC");
    }
    let db = database_path(db)?;
    let engine = Engine::open(&db, WindowsRecognizer::new(&languages)?, WindowsClock)
        .with_context(|| format!("opening {}", db.display()))?
        .with_probe(WindowsFiles);

    println!(
        "Indexing {} images from {} ({}) into {}",
        images.len(),
        folder.display(),
        languages.join(", "),
        db.display()
    );
    let started = Instant::now();
    let mut failed = 0usize;
    for (done, (path, modified)) in images.iter().enumerate() {
        let captured_at = modified
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() as i64);
        if let Err(error) = engine.index_file(path, captured_at) {
            failed += 1;
            eprintln!("  skipped: {error}");
        }
        if (done + 1) % 50 == 0 {
            println!("  {}/{} …", done + 1, images.len());
        }
    }
    println!(
        "Done: {} indexed, {failed} failed, in {:.0} s",
        images.len() - failed,
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

/// How long `run` waits for file events before checking what's due.
const RUN_TICK: Duration = Duration::from_millis(100);

/// How often `run` checks that watched folders still exist, and watches new
/// ones. It is a cheap directory check, so a few seconds is plenty.
const FOLDER_CHECK: Duration = Duration::from_secs(5);

/// Watches folders and keeps the index current until Ctrl+C.
fn run(folders: Vec<PathBuf>, db: Option<PathBuf>, workers: Option<usize>) -> Result<()> {
    let explicit = folders
        .iter()
        .map(|folder| std::path::absolute(folder).with_context(|| folder.display().to_string()))
        .collect::<Result<Vec<_>>>()?;
    let screenshots = folders::screenshots().context("finding your Screenshots folder")?;
    let captures = folders::captures().ok();
    let folders = watch_folders(&explicit, &screenshots, captures.as_deref(), |path| {
        path.is_dir()
    });

    let languages =
        default_ocr_languages(&ocr::installed_languages()?, &ocr::preferred_languages()?);
    if languages.is_empty() {
        bail!("no OCR language installed on this PC");
    }
    let db = database_path(db)?;
    // The engine only decides and stores; the OCR runs on the workers.
    let engine = Engine::open(&db, WindowsRecognizer::new(&[])?, WindowsClock)
        .with_context(|| format!("opening {}", db.display()))?
        .with_probe(WindowsFiles);
    let workers = workers.unwrap_or_else(|| {
        default_workers(std::thread::available_parallelism().map_or(1, usize::from))
    });
    let worker_languages = languages.clone();
    let pool = WorkerPool::start(workers, move || {
        ocr::background_recognizer(&worker_languages)
    })
    .map_err(|message| anyhow::anyhow!("starting the OCR workers: {message}"))?;

    // Folders that don't exist yet (a new PC's Screenshots folder appears
    // with the first snip) are watched once they show up. Windows doesn't
    // tell the watcher when a watched folder is deleted or recycled, so the
    // same periodic check (`check`) also notices that and re-watches the
    // folder when it comes back.
    let mut folders = WatchedFolders::start(&folders)?;
    for folder in folders.missing() {
        eprintln!("Waiting for {}: it doesn't exist yet.", folder.display());
    }
    // Catch up on whatever happened while Lakta wasn't running. After the
    // watcher starts, so a file that lands in between isn't missed.
    let all: Vec<PathBuf> = folders
        .watched()
        .iter()
        .chain(folders.missing())
        .cloned()
        .collect();
    engine.reconcile(&all)?;
    for folder in folders.watched() {
        println!("Watching {} ({})", folder.display(), languages.join(", "));
    }
    println!("{} OCR worker(s). Press Ctrl+C to stop.", pool.workers());

    let mut busy = false;
    let mut last_folder_check = Instant::now();
    let mut backlog_started: Option<Instant> = None;
    let mut last_progress = Instant::now();
    loop {
        // After reading a file, check for events without waiting: the
        // startup backlog shouldn't make new screenshots wait.
        let mut poll = folders.recv_timeout(if busy { Duration::ZERO } else { RUN_TICK });
        let mut check_now = false;
        loop {
            match poll {
                Poll::Event(FileEvent::Changed(path)) => engine.file_changed(&path)?,
                Poll::Event(FileEvent::Removed(path)) => engine.file_removed(&path)?,
                Poll::Event(FileEvent::Wake) => {}
                Poll::Event(FileEvent::Error(message)) => {
                    // The Windows backend doesn't report errors today, but
                    // another one may: events may have been missed, so look
                    // at the folders now and catch up.
                    eprintln!("Watcher problem ({message}); re-checking your folders.");
                    check_now = true;
                }
                Poll::Idle => break,
                Poll::Disconnected => bail!(
                    "the folder watcher stopped unexpectedly, so new screenshots \
                     would no longer be noticed. Restart `lakta run`."
                ),
            }
            poll = folders.recv_timeout(Duration::ZERO);
        }

        if check_now || last_folder_check.elapsed() >= FOLDER_CHECK {
            last_folder_check = Instant::now();
            for change in folders.check() {
                match change {
                    FolderChange::Appeared(folder) => {
                        println!("Now watching {}", folder.display());
                        engine.reconcile(&[folder])?;
                    }
                    FolderChange::Recreated(folder) => {
                        // Replaced under the same name: the old files are
                        // gone and the new ones weren't seen, so catch up.
                        println!("Watching {} again: it was recreated.", folder.display());
                        engine.reconcile(&[folder])?;
                    }
                    FolderChange::Vanished(folder) => {
                        eprintln!("Stopped watching {}: it is gone.", folder.display());
                        // Deleted (its parent is still there), as opposed to
                        // unreachable like an unplugged drive: stop showing
                        // its screenshots. Files that still exist are kept.
                        if folder.parent().is_some_and(Path::is_dir) {
                            engine.forget_folder(&folder)?;
                        }
                    }
                }
            }
            if check_now {
                engine.reconcile(folders.watched())?;
            }
        }

        let outcomes = pump(&engine, &pool, PUMP_WAIT)?;
        let status = engine.status();
        busy = status.in_flight > 0 || !outcomes.is_empty();
        for outcome in &outcomes {
            report(outcome);
        }

        if status.backlog_done < status.backlog_total {
            if backlog_started.is_none() {
                backlog_started = Some(Instant::now());
                last_progress = Instant::now();
            }
            if last_progress.elapsed() >= PROGRESS_EVERY {
                last_progress = Instant::now();
                println!("{}", status.backlog_line());
            }
        } else if let Some(started) = backlog_started.take() {
            println!(
                "backlog done: {} files in {}",
                thousands(status.backlog_total),
                elapsed_text(started.elapsed())
            );
        }
    }
}

/// How long `run` waits for an OCR result when workers are busy.
const PUMP_WAIT: Duration = Duration::from_millis(50);

/// How often `run` prints backlog progress.
const PROGRESS_EVERY: Duration = Duration::from_secs(10);

/// A duration as `1 h 02 min`, `3 min 07 s` or `42 s`.
fn elapsed_text(elapsed: Duration) -> String {
    let secs = elapsed.as_secs();
    match (secs / 3600, secs / 60 % 60, secs % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, s) => format!("{m} min {s:02} s"),
        (h, m, _) => format!("{h} h {m:02} min"),
    }
}

/// One line per file, naming the file only: never what's in it.
fn report(outcome: &Outcome) {
    let name = |path: &Path| {
        path.file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
    };
    match outcome {
        Outcome::Indexed(path) => println!("indexed: {}", name(path)),
        Outcome::Removed(path) => println!("removed: {}", name(path)),
        Outcome::Moved { from, to } => println!("moved: {} -> {}", name(from), name(to)),
        Outcome::SkippedCloud(path) => println!("skipped (cloud-only): {}", name(path)),
        Outcome::Failed { path, message } => {
            println!("failed:  {} ({message})", name(path));
        }
        // The CLI has no foreground tracker, so no sessions ever start.
        Outcome::GameSessionEnded { id, screenshots } => {
            println!("game session {id} ended: {screenshots} screenshots");
        }
        Outcome::TakenInGame { id } => println!("taken in game: #{id}"),
    }
}

fn search(query: &str, db: Option<PathBuf>) -> Result<()> {
    let db = database_path(db)?;
    if !db.exists() {
        bail!("no index at {} yet; run `lakta index` first", db.display());
    }
    // Searching never runs OCR, so no languages are needed.
    let engine = Engine::open(&db, WindowsRecognizer::new(&[])?, WindowsClock)?;
    let hits = engine.search(query)?;
    if hits.is_empty() {
        println!("No matches for {query:?}.");
    }
    for hit in &hits {
        println!(
            "{}  {}",
            local_time(hit.captured_at, WindowsClock.utc_offset_at(hit.captured_at)),
            hit.path.display()
        );
        if let Some(snippet) = &hit.snippet {
            println!("    {snippet}");
        }
    }
    Ok(())
}

/// The merged text of each image in one run, or `None` if a language failed
/// on it.
fn merged_texts(passes: &[Pass], images: usize, languages: &[String]) -> Vec<Option<String>> {
    (0..images)
        .map(|image| {
            let mut outputs = Vec::new();
            for language in languages {
                let pass = passes
                    .iter()
                    .find(|pass| pass.image == image && &pass.result.language == language)?;
                let (_, words) = pass.text.clone()?;
                outputs.push(EngineOutput {
                    language: language.clone(),
                    words,
                });
            }
            Some(merge(&outputs).text())
        })
        .collect()
}

/// Runs every language over every image with `workers` threads.
fn run_passes(
    images: &Arc<Vec<PathBuf>>,
    languages: &Arc<Vec<String>>,
    workers: usize,
) -> Result<Vec<Pass>> {
    let next = Arc::new(AtomicUsize::new(0));
    let passes = Arc::new(Mutex::new(Vec::new()));

    // Workers start one at a time, as in `lakta run`: each has its engines
    // before the next begins.
    let mut handles = Vec::new();
    for _ in 0..workers {
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
        {
            let (images, languages) = (Arc::clone(images), Arc::clone(languages));
            let (next, passes) = (Arc::clone(&next), Arc::clone(&passes));
            handles.push(std::thread::spawn(move || -> Result<()> {
                let engines = languages
                    .iter()
                    .map(|tag| ocr::Ocr::new(tag).map(|engine| (tag.clone(), engine)))
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                let _ = ready_tx.send(());
                loop {
                    let image = next.fetch_add(1, Ordering::Relaxed);
                    let Some(path) = images.get(image) else {
                        return Ok(());
                    };
                    for (language, engine) in &engines {
                        let started = Instant::now();
                        let outcome = engine.recognize_file(path);
                        let duration = started.elapsed();
                        let pass = match outcome {
                            Ok(output) => Pass {
                                image,
                                result: ImageResult {
                                    language: language.clone(),
                                    duration,
                                    text_chars: output.text.chars().count(),
                                    failed: false,
                                },
                                size: Some((output.width, output.height)),
                                text: Some((output.text, output.words)),
                            },
                            Err(_) => Pass {
                                image,
                                result: ImageResult {
                                    language: language.clone(),
                                    duration,
                                    text_chars: 0,
                                    failed: true,
                                },
                                size: None,
                                text: None,
                            },
                        };
                        passes
                            .lock()
                            .map_err(|_| anyhow::anyhow!("a worker panicked"))?
                            .push(pass);
                    }
                }
            }));
        }
        // Returns at once if the worker failed to start (its sender is gone).
        let _ = ready_rx.recv();
    }

    for handle in handles {
        handle
            .join()
            .map_err(|_| anyhow::anyhow!("a worker panicked"))??;
    }
    let passes = Arc::try_unwrap(passes)
        .map_err(|_| anyhow::anyhow!("workers still running"))?
        .into_inner()
        .map_err(|_| anyhow::anyhow!("a worker panicked"))?;
    Ok(passes)
}

/// The folder a command works on: the one given, or the Screenshots folder.
/// Made absolute, so each file has one spelling in the index.
fn chosen_folder(folder: Option<PathBuf>) -> Result<PathBuf> {
    let (folder, given) = match folder {
        Some(folder) => (folder, true),
        None => (
            folders::screenshots().context("finding your Screenshots folder")?,
            false,
        ),
    };
    let folder = std::path::absolute(&folder)?;
    if !folder.is_dir() {
        if given {
            bail!(
                "the folder {} doesn't exist.\n\
                 Create it and copy a few screenshots into it, or leave the folder out \
                 to use your Screenshots folder.",
                folder.display()
            );
        }
        bail!(
            "your Screenshots folder ({}) doesn't exist yet. Take a screenshot with \
             Win+Shift+S first, or pass a folder.",
            folder.display()
        );
    }
    Ok(folder)
}

/// Files directly inside `folder` with their attributes, read without
/// opening (and so without downloading) any of them.
fn folder_entries(folder: &Path) -> Result<Vec<(PathBuf, u32)>> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_file() {
            let attributes = files::attributes(&path).unwrap_or(0);
            entries.push((path, attributes));
        }
    }
    Ok(entries)
}

fn list_or_none(items: &[String]) -> String {
    if items.is_empty() {
        "none".to_owned()
    } else {
        items.join(", ")
    }
}

/// `YYYY-MM-DD HH:MM` in local time, for Unix seconds.
fn local_time(unix_seconds: i64, utc_offset: i32) -> String {
    let local = unix_seconds + i64::from(utc_offset);
    let (year, month, day) = civil_from_days(local.div_euclid(86_400));
    let minutes = local.rem_euclid(86_400) / 60;
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        minutes / 60,
        minutes % 60
    )
}
