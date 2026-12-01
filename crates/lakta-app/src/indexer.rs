//! The indexing thread: it owns the engine, the OCR workers and the folder
//! watcher, and keeps the index current while the app runs. This is the loop
//! of `lakta run`, made to survive errors and to sleep when there is nothing
//! to do.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use lakta_core::engine::{Engine, Outcome, WindowEvent};
use lakta_core::lang::default_ocr_languages;
use lakta_core::pool::{WorkerPool, default_workers, pump};
use lakta_windows::files::WindowsFiles;
use lakta_windows::foreground::{self, ForegroundTracker};
use lakta_windows::ocr::{self, WindowsRecognizer};
use lakta_windows::processes;
use lakta_windows::system::WindowsClock;
use lakta_windows::watcher::{FileEvent, FolderChange, Poll, Waker, WatchedFolders};

use crate::progress::{Gate, StatusDto};
use crate::review;

/// Asks from the tray and the window.
#[derive(Debug, Clone, Copy)]
pub enum Control {
    Pause,
    Resume,
}

/// How the rest of the app talks to the thread.
pub struct Handle {
    controls: Sender<Control>,
    waker: Option<Waker>,
}

impl Handle {
    /// Sends a request and wakes the thread if it sleeps.
    pub fn send(&self, control: Control) {
        let _ = self.controls.send(control);
        if let Some(waker) = &self.waker {
            waker.wake();
        }
    }
}

/// What the thread reports once it is up.
pub struct Started {
    pub handle: Handle,
    /// No OCR language is installed: nothing will be read.
    pub no_ocr: bool,
}

/// Starts the thread and waits until the database exists and the folders are
/// being watched. `publish` receives status changes (at most about twice a
/// second) from the thread.
pub fn start(
    db: PathBuf,
    folders: Vec<PathBuf>,
    game_overrides: HashMap<String, bool>,
    publish: impl Fn(StatusDto) + Send + 'static,
    review: impl Fn(i64) + Send + 'static,
    taken: impl Fn(i64) + Send + 'static,
) -> Result<Started, String> {
    let (ready_tx, ready_rx) = channel::<Result<Started, String>>();
    let (controls, control_rx) = channel();
    std::thread::Builder::new()
        .name("lakta-indexer".to_owned())
        .spawn(move || {
            thread_main(
                &db,
                &folders,
                game_overrides,
                controls,
                control_rx,
                &ready_tx,
                &publish,
                Box::new(review),
                Box::new(taken),
            );
        })
        .map_err(|error| error.to_string())?;
    ready_rx
        .recv()
        .map_err(|_| "the indexing thread stopped while starting".to_owned())?
}

#[allow(
    clippy::too_many_arguments,
    reason = "one thread entry point; a struct would only rename the arguments"
)]
fn thread_main(
    db: &Path,
    configured: &[PathBuf],
    game_overrides: HashMap<String, bool>,
    controls: Sender<Control>,
    control_rx: Receiver<Control>,
    ready: &Sender<Result<Started, String>>,
    publish: &dyn Fn(StatusDto),
    review: Box<dyn Fn(i64) + Send>,
    taken: Box<dyn Fn(i64) + Send>,
) {
    // The engine only decides and stores; OCR runs on the workers.
    let engine = match WindowsRecognizer::new(&[])
        .map_err(|error| error.to_string())
        .and_then(|recognizer| {
            Engine::open(db, recognizer, WindowsClock).map_err(|error| error.to_string())
        }) {
        Ok(engine) => {
            engine.set_game_overrides(game_overrides);
            engine.with_probe(WindowsFiles)
        }
        Err(message) => {
            let _ = ready.send(Err(format!("opening the index: {message}")));
            return;
        }
    };

    let languages = ocr::installed_languages()
        .and_then(|installed| Ok((installed, ocr::preferred_languages()?)))
        .map(|(installed, preferred)| default_ocr_languages(&installed, &preferred))
        .unwrap_or_default();
    if languages.is_empty() {
        // Searching what is already indexed still works; nothing new is read.
        let _ = ready.send(Ok(Started {
            handle: Handle {
                controls,
                waker: None,
            },
            no_ocr: true,
        }));
        publish(StatusDto::idle());
        // Park until the app exits (the sender lives in `Handle`).
        while control_rx.recv().is_ok() {}
        return;
    }

    // A folder that can't be watched is reported here, once. The periodic
    // reconcile below still picks up its files.
    let started = WatchedFolders::start(configured).or_else(|error| {
        eprintln!("Could not watch your folders ({error}); checking them every few minutes.");
        WatchedFolders::start(&[])
    });
    let mut folders = match started {
        Ok(folders) => folders,
        Err(error) => {
            let _ = ready.send(Err(format!("starting the folder watcher: {error}")));
            return;
        }
    };
    for folder in folders.missing() {
        eprintln!("Waiting for {}: it doesn't exist yet.", folder.display());
    }
    let _ = ready.send(Ok(Started {
        handle: Handle {
            controls,
            waker: folders.waker(),
        },
        no_ocr: false,
    }));

    let workers = default_workers(std::thread::available_parallelism().map_or(1, usize::from));
    let pool = match WorkerPool::start(workers, move || ocr::background_recognizer(&languages)) {
        Ok(pool) => pool,
        Err(message) => {
            eprintln!("Could not start the OCR workers: {message}");
            publish(StatusDto::idle());
            while control_rx.recv().is_ok() {}
            return;
        }
    };

    // Which window is in front, for the app clue. Without it screenshots just
    // have no clue. Never logged: titles are as personal as screenshot text.
    let (window_tx, window_rx) = channel();
    let tracker = foreground::start(move |event| {
        let _ = window_tx.send(event);
    });
    if tracker.is_err() {
        eprintln!("Could not watch the foreground window; new screenshots get no app clue.");
    }

    let mut run = Loop {
        engine,
        pool,
        configured: configured.to_vec(),
        control_rx,
        window_rx,
        _tracker: tracker.ok(),
        review,
        taken,
        error: None,
    };
    run.go(&mut folders, publish);
}

/// How often the watched folders are checked for appearing and vanishing.
const FOLDER_CHECK: Duration = Duration::from_secs(5);
/// How often every folder is reconciled as a safety net: Windows' watcher
/// can drop events silently when its buffer overflows.
const SAFETY_RECONCILE: Duration = Duration::from_secs(600);
/// How often the processes of open game sessions are checked for exiting.
const SESSION_CHECK: Duration = Duration::from_secs(5);
/// The least time between two reconciles caused by watcher errors.
const ERROR_RECONCILE: Duration = Duration::from_secs(5);
/// The most often the status is published.
const PUBLISH_EVERY: Duration = Duration::from_millis(500);
/// How long to wait for an OCR result when workers are busy.
const PUMP_WAIT: Duration = Duration::from_millis(50);

struct Loop {
    engine: Engine<WindowsRecognizer>,
    pool: WorkerPool,
    configured: Vec<PathBuf>,
    control_rx: Receiver<Control>,
    /// Foreground-window changes from the tracker.
    window_rx: Receiver<WindowEvent>,
    _tracker: Option<ForegroundTracker>,
    /// Told of each session that ended with screenshots to review.
    review: Box<dyn Fn(i64) + Send>,
    /// Told of each screenshot recorded while a game is in front.
    taken: Box<dyn Fn(i64) + Send>,
    /// Set when a database write failed; cleared by the next success.
    error: Option<String>,
}

impl Loop {
    fn go(&mut self, folders: &mut WatchedFolders, publish: &dyn Fn(StatusDto)) {
        // After the watcher starts, so a file landing in between isn't missed.
        self.reconcile(&self.configured.clone());

        let mut busy = false;
        let mut last_folder_check = Instant::now();
        let mut last_safety = Instant::now();
        let mut last_session_check = Instant::now();
        let mut publish_gate = Gate::new(PUBLISH_EVERY);
        let mut error_gate = Gate::new(ERROR_RECONCILE);
        let mut published: Option<StatusDto> = None;
        let mut watcher_lost = false;

        loop {
            let now = Instant::now();
            let mut wait = Duration::ZERO;
            if !busy {
                wait = self
                    .engine
                    .next_due()
                    .unwrap_or(FOLDER_CHECK)
                    .min(FOLDER_CHECK.saturating_sub(now - last_folder_check))
                    .min(SESSION_CHECK.saturating_sub(now - last_session_check));
                if published.as_ref() != Some(&self.dto()) {
                    wait = wait.min(publish_gate.wait(now));
                }
            }

            let mut check_now = false;
            let mut poll = folders.recv_timeout(wait);
            // Before any file event is handled: the window that was in front
            // when a screenshot appeared is already in the history.
            self.take_window_events();
            loop {
                match poll {
                    Poll::Event(FileEvent::Changed(path)) => {
                        let result = self.engine.file_changed(&path);
                        self.note(result);
                    }
                    Poll::Event(FileEvent::Removed(path)) => {
                        let result = self.engine.file_removed(&path);
                        self.note(result);
                    }
                    Poll::Event(FileEvent::Wake) => {}
                    Poll::Event(FileEvent::Error(message)) => {
                        // Events may have been missed: one reconcile for the
                        // whole burst, not one per error.
                        eprintln!("Watcher problem ({message}); re-checking your folders.");
                        check_now = true;
                    }
                    Poll::Idle => break,
                    Poll::Disconnected => {
                        if !watcher_lost {
                            watcher_lost = true;
                            eprintln!("The folder watcher stopped; checking folders periodically.");
                        }
                        std::thread::sleep(Duration::from_millis(250));
                        break;
                    }
                }
                poll = folders.recv_timeout(Duration::ZERO);
            }

            while let Ok(control) = self.control_rx.try_recv() {
                match control {
                    Control::Pause => self.engine.pause(),
                    Control::Resume => self.engine.resume(),
                }
            }

            if check_now || last_folder_check.elapsed() >= FOLDER_CHECK {
                last_folder_check = Instant::now();
                self.check_folders(folders);
                if check_now && error_gate.ready(Instant::now()) {
                    self.reconcile(folders.watched());
                }
            }
            if last_session_check.elapsed() >= SESSION_CHECK {
                last_session_check = Instant::now();
                self.check_sessions();
            }
            if last_safety.elapsed() >= SAFETY_RECONCILE {
                last_safety = Instant::now();
                self.reconcile(&self.configured.clone());
            }

            match pump(&self.engine, &self.pool, PUMP_WAIT) {
                Ok(outcomes) => {
                    busy = self.engine.status().in_flight > 0 || !outcomes.is_empty();
                    if outcomes.iter().any(wrote_to_the_index) {
                        self.error = None;
                    }
                    for outcome in &outcomes {
                        match outcome {
                            Outcome::Failed { path, message } => {
                                // The file's name only, never what is in it.
                                eprintln!("failed: {} ({message})", file_name(path));
                            }
                            Outcome::TakenInGame { id } => (self.taken)(*id),
                            _ => {}
                        }
                    }
                }
                Err(error) => {
                    eprintln!("Saving to the index failed: {error}");
                    self.error = Some("write".to_owned());
                    busy = false;
                    // A failing disk would otherwise spin this loop.
                    std::thread::sleep(Duration::from_secs(1));
                }
            }

            let dto = self.dto();
            if published.as_ref() != Some(&dto) && publish_gate.ready(Instant::now()) {
                publish(dto.clone());
                published = Some(dto);
            }
        }
    }

    /// Hands the tracker's window changes to the engine.
    fn take_window_events(&self) {
        while let Ok(event) = self.window_rx.try_recv() {
            self.engine.window_changed(event);
        }
    }

    fn dto(&self) -> StatusDto {
        StatusDto::from_engine(&self.engine.status(), self.error.as_deref())
    }

    /// Ends the sessions of games that have exited. The process list is read
    /// from a snapshot; no game process is ever opened.
    fn check_sessions(&mut self) {
        let pids = match self.engine.open_session_pids() {
            Ok(pids) if !pids.is_empty() => pids,
            Ok(_) => return,
            Err(error) => {
                eprintln!("Indexing problem: {error}");
                return;
            }
        };
        let Ok(alive) = processes::alive(&pids) else {
            // Without a process list nothing is known: no session ends.
            return;
        };
        match self.engine.processes_alive(&alive) {
            Ok(outcomes) => {
                for outcome in outcomes {
                    if let Outcome::GameSessionEnded { id, screenshots } = outcome {
                        // Counts only, never names or titles.
                        eprintln!("game session {id} ended with {screenshots} screenshots");
                        if let Some(id) = review::session_to_review(&outcome) {
                            (self.review)(id);
                        }
                    }
                }
            }
            Err(error) => eprintln!("Indexing problem: {error}"),
        }
    }

    /// Logs a failed engine call and flags it for the window.
    fn note(&mut self, result: lakta_core::engine::Result<()>) {
        if let Err(error) = result {
            eprintln!("Indexing problem: {error}");
            self.error = Some("write".to_owned());
        }
    }

    fn reconcile(&mut self, folders: &[PathBuf]) {
        let result = self.engine.reconcile(folders);
        self.note(result);
    }

    /// Notices folders that appeared, were recreated or vanished.
    fn check_folders(&mut self, folders: &mut WatchedFolders) {
        for change in folders.check() {
            match change {
                FolderChange::Appeared(folder) => {
                    eprintln!("Now watching {}", folder.display());
                    self.reconcile(&[folder]);
                }
                FolderChange::Recreated(folder) => {
                    // Replaced under the same name: the old files are gone
                    // and the new ones weren't seen, so catch up.
                    eprintln!("Watching {} again: it was recreated.", folder.display());
                    self.reconcile(&[folder]);
                }
                FolderChange::Vanished(folder) => {
                    eprintln!("Stopped watching {}: it is gone.", folder.display());
                    // Deleted (its parent is still there), as opposed to
                    // unreachable like an unplugged drive: stop showing its
                    // screenshots.
                    if folder.parent().is_some_and(Path::is_dir) {
                        let result = self.engine.forget_folder(&folder);
                        self.note(result);
                    }
                }
            }
        }
    }
}

/// Whether the outcome means the index was written to.
fn wrote_to_the_index(outcome: &Outcome) -> bool {
    matches!(
        outcome,
        Outcome::Indexed(_) | Outcome::Removed(_) | Outcome::Moved { .. }
    )
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}
