//! The `lakta` protocol: `http://lakta.localhost/thumb/<id>` and
//! `/image/<id>`, which serve pictures of indexed screenshots to the window.
//!
//! Work happens on a small pool of threads, never on the main thread, so a
//! page of thumbnails being made doesn't freeze the window.

use std::path::Path;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

use lakta_core::files::is_cloud_only;
use lakta_windows::{files, thumbnail};
use tauri::http::{Response, StatusCode, header};
use tauri::{AppHandle, Manager};

use crate::route::{self, Route};
use crate::state::{AppState, lock};

/// How many pictures are prepared at once.
const THREADS: usize = 3;

type Job = Box<dyn FnOnce() + Send>;

/// A few threads taking jobs from one queue.
pub struct Pool {
    jobs: Sender<Job>,
}

impl Pool {
    pub fn new() -> Self {
        let (jobs, receiver) = channel::<Job>();
        let receiver = Arc::new(Mutex::new(receiver));
        for number in 0..THREADS {
            let receiver = Arc::clone(&receiver);
            let _ = std::thread::Builder::new()
                .name(format!("lakta-pictures-{number}"))
                .spawn(move || {
                    loop {
                        // The lock is held only while waiting for a job.
                        let job = match receiver.lock() {
                            Ok(receiver) => receiver.recv(),
                            Err(_) => return,
                        };
                        match job {
                            Ok(job) => job(),
                            Err(_) => return,
                        }
                    }
                });
        }
        Self { jobs }
    }

    pub fn run(&self, job: impl FnOnce() + Send + 'static) {
        let _ = self.jobs.send(Box::new(job));
    }
}

/// Answers one request. Runs on a pool thread.
pub fn serve(app: &AppHandle, path: &str) -> Response<Vec<u8>> {
    let Some(route) = route::parse(path) else {
        return plain(StatusCode::NOT_FOUND);
    };
    let Some(state) = app.try_state::<AppState>() else {
        return plain(StatusCode::SERVICE_UNAVAILABLE);
    };
    let (Route::Thumb(id) | Route::Image(id)) = route;
    // The file comes from the index, never from the URL. Only indexed rows
    // are served.
    let shot = match lock(&state.picture_searcher).screenshot(id) {
        Ok(Some(shot)) => shot,
        Ok(None) => return plain(StatusCode::NOT_FOUND),
        Err(_) => return plain(StatusCode::INTERNAL_SERVER_ERROR),
    };
    // Reading a cloud-only file would download it: that is network traffic.
    if files::attributes(&shot.path).is_ok_and(is_cloud_only) {
        return plain(StatusCode::NOT_FOUND);
    }

    match route {
        Route::Image(_) => match std::fs::read(&shot.path) {
            Ok(bytes) => picture(route::content_type(&shot.path), bytes),
            Err(_) => plain(StatusCode::NOT_FOUND),
        },
        Route::Thumb(id) => {
            let thumb = state.thumbs_dir().join(format!("{id}.jpg"));
            let made = std::fs::metadata(&thumb)
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|since| since.as_millis() as i64);
            if route::thumbnail_is_stale(made, shot.modified)
                && make_thumbnail(&shot.path, &thumb).is_err()
            {
                return plain(StatusCode::NOT_FOUND);
            }
            match std::fs::read(&thumb) {
                Ok(bytes) => picture("image/jpeg", bytes),
                Err(_) => plain(StatusCode::NOT_FOUND),
            }
        }
    }
}

fn make_thumbnail(source: &Path, thumb: &Path) -> Result<(), String> {
    if let Some(folder) = thumb.parent() {
        std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    }
    thumbnail::write(source, thumb).map_err(|error| error.to_string())
}

/// Deletes thumbnails of screenshots that are no longer in the index. Runs
/// once at startup, which is when the index changes the most (folders that
/// vanished while the app was closed); between runs an orphan only costs a
/// few kilobytes.
pub fn prune_orphans(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(state.thumbs_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let id = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(|stem| stem.parse::<i64>().ok());
        let known = id.is_some_and(|id| {
            lock(&state.picture_searcher)
                .screenshot(id)
                .is_ok_and(|shot| shot.is_some())
        });
        if !known && path.extension().is_some_and(|extension| extension == "jpg") {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn picture(content_type: &str, bytes: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        // The `?v=` in the URL changes with the file, so a cached copy is
        // never stale.
        .header(header::CACHE_CONTROL, "public, max-age=31536000, immutable")
        .body(bytes)
        .unwrap_or_else(|_| plain(StatusCode::INTERNAL_SERVER_ERROR))
}

fn plain(status: StatusCode) -> Response<Vec<u8>> {
    let mut response = Response::new(Vec::new());
    *response.status_mut() = status;
    response
}
