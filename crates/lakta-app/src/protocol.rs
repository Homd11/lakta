//! The `lakta` protocol: `http://lakta.localhost/thumb/<id>` and
//! `/image/<id>`, which serve pictures of indexed screenshots to the window.
//!
//! Work happens on a small pool of threads, never on the main thread, so a
//! page of thumbnails being made doesn't freeze the window.

use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};

use lakta_core::files::is_cloud_only;
use lakta_windows::{files, thumbnail};
use tauri::http::{Response, StatusCode, header};
use tauri::{AppHandle, Manager};

use crate::route::{self, Route};
use crate::state::{AppState, lock};

/// How many pictures are prepared at once.
const THREADS: usize = 3;

type Job = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Queue {
    jobs: Mutex<Vec<Job>>,
    ready: Condvar,
}

/// A few threads taking jobs newest first. Typing fast asks for many
/// thumbnails that scroll away again; the ones just asked for are the ones
/// on screen, so they must not wait behind the rest.
pub struct Pool {
    queue: Arc<Queue>,
}

impl Pool {
    pub fn new() -> Self {
        Self::with_threads(THREADS)
    }

    fn with_threads(threads: usize) -> Self {
        let queue = Arc::new(Queue::default());
        for number in 0..threads {
            let queue = Arc::clone(&queue);
            let _ = std::thread::Builder::new()
                .name(format!("lakta-pictures-{number}"))
                .spawn(move || {
                    loop {
                        let job = {
                            let Ok(mut jobs) = queue.jobs.lock() else {
                                return;
                            };
                            loop {
                                if let Some(job) = jobs.pop() {
                                    break job;
                                }
                                jobs = match queue.ready.wait(jobs) {
                                    Ok(jobs) => jobs,
                                    Err(_) => return,
                                };
                            }
                        };
                        job();
                    }
                });
        }
        Self { queue }
    }

    pub fn run(&self, job: impl FnOnce() + Send + 'static) {
        if let Ok(mut jobs) = self.queue.jobs.lock() {
            jobs.push(Box::new(job));
            self.queue.ready.notify_one();
        }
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
            let thumb = state
                .thumbs_dir()
                .join(route::thumbnail_name(id, shot.modified));
            if !thumb.exists() && make_thumbnail(&shot.path, &thumb).is_err() {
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

/// Deletes thumbnails that no indexed screenshot uses any more: the file is
/// gone, changed, or its id now belongs to another file. Runs once at
/// startup; between runs a leftover only costs a few kilobytes, and its name
/// keeps it from ever being shown for another screenshot.
pub fn prune_orphans(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(state.thumbs_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let in_use = match route::thumbnail_owner(name) {
            Some((id, modified)) => lock(&state.picture_searcher)
                .screenshot(id)
                .is_ok_and(|shot| shot.is_some_and(|shot| shot.modified == modified)),
            // Thumbnails from before ids and versions were in the name.
            None => false,
        };
        if !in_use && name.ends_with(".jpg") {
            let _ = std::fs::remove_file(entry.path());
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

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_newest_request_is_served_first() {
        let pool = Pool::with_threads(1);
        // Keep the only thread busy while three requests queue up.
        let (release, wait) = channel::<()>();
        pool.run(move || {
            let _ = wait.recv();
        });
        let (done, order) = channel::<u32>();
        for request in 1..=3 {
            let done = done.clone();
            pool.run(move || {
                let _ = done.send(request);
            });
        }
        release.send(()).unwrap();

        let served: Vec<u32> = (0..3)
            .map(|_| order.recv_timeout(Duration::from_secs(5)).unwrap())
            .collect();
        assert_eq!(served, [3, 2, 1]);
    }
}
