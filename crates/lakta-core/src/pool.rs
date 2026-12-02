//! A pool of OCR workers: the engine hands out jobs, workers read the
//! images on their own threads, and results come back to the engine's thread
//! to be stored. Only jobs and results cross threads; the engine does not.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::engine::{Engine, EngineError, Job, JobResult, Outcome, TextRecognizer};

/// How many OCR workers to run on a PC with `logical_cores` cores: half the
/// cores, at least 1 and at most 4. From the ticket 01 benchmark: that is
/// about 7 minutes for 5,857 screenshots, and leaves most of the CPU free.
pub fn default_workers(logical_cores: usize) -> usize {
    (logical_cores / 2).clamp(1, 4)
}

/// Worker threads reading images for the engine.
pub struct WorkerPool {
    jobs: Option<Sender<Job>>,
    results: Receiver<JobResult>,
    handles: Vec<JoinHandle<()>>,
    workers: usize,
}

impl WorkerPool {
    /// Starts `workers` threads (at least one). Each calls `make_recognizer`
    /// once, on its own thread, and reuses what it returns for every image:
    /// one OCR engine per language per worker, never one per image.
    ///
    /// The workers are started one at a time, each ready before the next
    /// begins: Windows OCR occasionally misreads when many engines start at
    /// the same moment. Fails with the first worker's error.
    pub fn start<R, F>(workers: usize, make_recognizer: F) -> Result<Self, String>
    where
        R: TextRecognizer,
        F: Fn() -> Result<R, String> + Send + Sync + 'static,
    {
        let workers = workers.max(1);
        let (job_tx, job_rx) = mpsc::channel::<Job>();
        let (result_tx, results) = mpsc::channel::<JobResult>();
        let job_rx = Arc::new(Mutex::new(job_rx));
        let make = Arc::new(make_recognizer);

        // Dropping `pool` on an error closes the job channel, so the workers
        // already started stop and are joined.
        let mut pool = Self {
            jobs: Some(job_tx),
            results,
            handles: Vec::new(),
            workers,
        };
        for _ in 0..workers {
            let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
            let (job_rx, result_tx, make) =
                (Arc::clone(&job_rx), result_tx.clone(), Arc::clone(&make));
            pool.handles.push(std::thread::spawn(move || {
                let recognizer = match make() {
                    Ok(recognizer) => {
                        let _ = ready_tx.send(Ok(()));
                        recognizer
                    }
                    Err(message) => {
                        let _ = ready_tx.send(Err(message));
                        return;
                    }
                };
                loop {
                    // The lock is held only while waiting for a job, not while
                    // reading the image.
                    let next = match job_rx.lock() {
                        Ok(receiver) => receiver.recv(),
                        Err(_) => return,
                    };
                    let Ok(job) = next else { return };
                    if result_tx.send(job.run(&recognizer)).is_err() {
                        return;
                    }
                }
            }));
            match ready_rx.recv() {
                Ok(Ok(())) => {}
                Ok(Err(message)) => return Err(message),
                Err(_) => return Err("an OCR worker stopped while starting".to_owned()),
            }
        }
        Ok(pool)
    }

    /// How many workers are running.
    pub fn workers(&self) -> usize {
        self.workers
    }

    /// Hands a job to the first free worker.
    pub fn submit(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            // Only fails if every worker has died; `recv_timeout` then
            // reports it, and the job is never answered.
            let _ = jobs.send(job);
        }
    }

    /// A finished job, if one is back within `wait`.
    pub fn recv_timeout(&self, wait: Duration) -> Option<JobResult> {
        self.results.recv_timeout(wait).ok()
    }
}

/// One turn of the engine thread's loop: stores the results that are back,
/// then keeps every worker busy with the engine's next jobs (at most one per
/// worker in flight, so a new screenshot never waits behind queued backlog).
/// Waits up to `wait` for a result when nothing else is ready. Returns what
/// happened, for reporting.
pub fn pump<R: TextRecognizer>(
    engine: &Engine<R>,
    pool: &WorkerPool,
    wait: Duration,
) -> Result<Vec<Outcome>, EngineError> {
    let mut outcomes = Vec::new();
    let mut wait = if engine.status().in_flight > 0 {
        wait
    } else {
        Duration::ZERO
    };
    while let Some(finished) = pool.recv_timeout(wait) {
        outcomes.extend(engine.complete_job(finished)?);
        wait = Duration::ZERO;
    }
    while engine.status().in_flight < pool.workers() {
        let next = engine.next_job()?;
        outcomes.extend(next.outcomes);
        let Some(job) = next.job else { break };
        pool.submit(job);
    }
    Ok(outcomes)
}

/// Waits until every job the engine handed to `pool` is back and stored,
/// handing out no new ones. Call it before dropping a pool for good (to swap
/// in one with other languages): its jobs would otherwise be lost, and the
/// engine would wait for them forever. Gives up when no result comes within
/// `patience`, which only happens if the workers died.
pub fn drain<R: TextRecognizer>(
    engine: &Engine<R>,
    pool: &WorkerPool,
    patience: Duration,
) -> Result<Vec<Outcome>, EngineError> {
    let mut outcomes = Vec::new();
    while engine.status().in_flight > 0 {
        let Some(finished) = pool.recv_timeout(patience) else {
            break;
        };
        outcomes.extend(engine.complete_job(finished)?);
    }
    Ok(outcomes)
}

impl Drop for WorkerPool {
    fn drop(&mut self) {
        // Closing the job channel ends each worker's loop after its current image.
        self.jobs = None;
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;
    use crate::engine::{Job, Recognized, TextRecognizer};

    struct CountingOcr {
        languages: Vec<String>,
    }

    impl TextRecognizer for CountingOcr {
        fn languages(&self) -> &[String] {
            &self.languages
        }

        fn recognize(
            &self,
            _path: &std::path::Path,
            _language: &str,
        ) -> Result<Recognized, String> {
            Ok(Recognized {
                width: 10,
                height: 10,
                words: Vec::new(),
            })
        }
    }

    fn job(name: &str) -> Job {
        Job {
            path: PathBuf::from(name),
            size: 1,
            modified: 1,
            hash: None,
        }
    }

    #[test]
    fn the_default_worker_count_is_half_the_cores_between_one_and_four() {
        let counts: Vec<usize> = [0, 1, 2, 3, 4, 8, 12, 64]
            .into_iter()
            .map(default_workers)
            .collect();
        assert_eq!(counts, [1, 1, 1, 1, 2, 4, 4, 4]);
    }

    #[test]
    fn each_worker_builds_its_recognizer_once_and_reuses_it() {
        let built = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&built);
        let pool = WorkerPool::start(3, move || {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(CountingOcr {
                languages: vec!["en-US".to_owned(), "ar-SA".to_owned()],
            })
        })
        .unwrap();
        // The pool is only handed back once every worker is ready.
        assert_eq!(built.load(Ordering::SeqCst), 3);

        for i in 0..12 {
            pool.submit(job(&format!("img{i}.png")));
        }
        let mut done = 0;
        while done < 12 {
            let finished = pool.recv_timeout(Duration::from_secs(10)).unwrap();
            assert!(finished.result.is_ok());
            done += 1;
        }

        assert_eq!(built.load(Ordering::SeqCst), 3, "not rebuilt per image");
        assert_eq!(pool.workers(), 3);
    }

    /// A slow reader, so jobs are still out when the test drains.
    struct SlowOcr(Vec<String>);

    impl TextRecognizer for SlowOcr {
        fn languages(&self) -> &[String] {
            &self.0
        }

        fn recognize(
            &self,
            _path: &std::path::Path,
            _language: &str,
        ) -> Result<Recognized, String> {
            std::thread::sleep(Duration::from_millis(80));
            Ok(Recognized {
                width: 10,
                height: 10,
                words: Vec::new(),
            })
        }
    }

    /// Every path is a 100-byte file that never changes.
    struct SteadyDisk;

    impl crate::engine::FileProbe for SteadyDisk {
        fn stat(&self, _path: &std::path::Path) -> Result<Option<crate::engine::FileStat>, String> {
            Ok(Some(crate::engine::FileStat {
                size: 100,
                modified: 5_000,
                created: 5_000,
                attributes: 0,
            }))
        }

        fn list(&self, _folder: &std::path::Path) -> Result<Vec<PathBuf>, String> {
            Ok(Vec::new())
        }

        fn content_hash(&self, path: &std::path::Path) -> Result<String, String> {
            Ok(path.display().to_string())
        }
    }

    /// Time that moves 300 ms each time it is asked.
    struct RacingClock(std::sync::atomic::AtomicI64);

    impl crate::engine::Clock for RacingClock {
        fn now(&self) -> i64 {
            self.now_millis() / 1000
        }

        fn utc_offset(&self) -> i32 {
            0
        }

        fn now_millis(&self) -> i64 {
            self.0.fetch_add(300, Ordering::SeqCst)
        }
    }

    #[test]
    fn draining_stores_every_job_out_with_the_workers_and_hands_out_no_more() {
        let languages = vec!["en-US".to_owned()];
        let engine = Engine::open_in_memory(
            SlowOcr(languages.clone()),
            RacingClock(std::sync::atomic::AtomicI64::new(1_000_000)),
        )
        .unwrap()
        .with_probe(SteadyDisk);
        for name in ["a", "b", "c", "d"] {
            engine
                .file_changed(&PathBuf::from(format!(r"C:\Shots\{name}.png")))
                .unwrap();
        }
        let pool = WorkerPool::start(2, move || Ok(SlowOcr(languages.clone()))).unwrap();
        let mut stored = 0;
        while engine.status().in_flight < 2 {
            stored += pump(&engine, &pool, Duration::from_millis(5))
                .unwrap()
                .len();
        }

        let outcomes = drain(&engine, &pool, Duration::from_secs(10)).unwrap();

        assert_eq!(engine.status().in_flight, 0);
        assert_eq!(stored + outcomes.len(), 2, "the two jobs that were out");
        assert!(engine.status().live_pending >= 2, "the rest still waits");
    }

    #[test]
    fn a_worker_that_cannot_start_fails_the_pool() {
        let result = WorkerPool::start(2, || -> Result<CountingOcr, String> {
            Err("no OCR language".to_owned())
        });
        assert_eq!(result.err().as_deref(), Some("no OCR language"));
    }
}
