//! `lakta`: the command-line tool.
//!
//! - `lakta doctor` prints everything needed to debug Lakta on a PC.
//! - `lakta bench` measures Windows OCR on a sample of screenshots and prints
//!   aggregate numbers only (never recognized text, unless `--show-text`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use lakta_core::bench::{ImageResult, Shape, classify_shape, per_language};
use lakta_core::files::{count_folder, is_cloud_only, is_indexable_image};
use lakta_core::lang::default_ocr_languages;
use lakta_core::sample::sample;
use lakta_core::winver::{snipping_tool_saves_files, windows_product_name};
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
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Doctor => doctor(),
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
    text: Option<String>,
}

fn bench(options: BenchOptions) -> Result<()> {
    let folder = match options.folder {
        Some(folder) => folder,
        None => folders::screenshots().context("finding your Screenshots folder")?,
    };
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

    for &workers in &options.worker_counts {
        let workers = workers.max(1);
        let started = Instant::now();
        let passes = run_passes(&picked, &languages, workers, options.show_text)?;
        throughput.push((workers, started.elapsed()));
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
        for pass in &first_run {
            if let Some(text) = &pass.text {
                let name = picked[pass.image]
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                println!("--- {name} [{}]", pass.result.language);
                println!("{text}");
            }
        }
    }
    Ok(())
}

/// Runs every language over every image with `workers` threads.
fn run_passes(
    images: &Arc<Vec<PathBuf>>,
    languages: &Arc<Vec<String>>,
    workers: usize,
    keep_text: bool,
) -> Result<Vec<Pass>> {
    let next = Arc::new(AtomicUsize::new(0));
    let passes = Arc::new(Mutex::new(Vec::new()));

    let handles: Vec<_> = (0..workers)
        .map(|_| {
            let (images, languages) = (Arc::clone(images), Arc::clone(languages));
            let (next, passes) = (Arc::clone(&next), Arc::clone(&passes));
            std::thread::spawn(move || -> Result<()> {
                let engines = languages
                    .iter()
                    .map(|tag| ocr::Ocr::new(tag).map(|engine| (tag.clone(), engine)))
                    .collect::<std::result::Result<Vec<_>, _>>()?;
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
                                text: keep_text.then_some(output.text),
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
            })
        })
        .collect();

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
