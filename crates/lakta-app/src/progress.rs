//! What the indexing thread tells the window and the tray.

use std::time::{Duration, Instant};

use lakta_core::engine::Status;
use serde::Serialize;

/// The `status()` shape of `ui/api.js`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatusDto {
    /// `idle`, `reading`, `paused` (by the user) or `game` (paused while a
    /// game is in front).
    pub state: &'static str,
    pub done: usize,
    pub total: usize,
    /// A short sign that saving to the index fails, until the next success.
    pub error: Option<String>,
}

impl StatusDto {
    /// Indexing at rest, before the thread has said anything.
    pub fn idle() -> Self {
        Self {
            state: "idle",
            done: 0,
            total: 0,
            error: None,
        }
    }

    /// Maps the engine's counters. New files count as work to do next to the
    /// startup backlog, so the header never says "idle" while one is read.
    pub fn from_engine(status: &Status, error: Option<&str>) -> Self {
        let total = status.backlog_total + status.live_pending;
        let done = status.backlog_done;
        let working = done < total || status.in_flight > 0;
        let state = if status.paused {
            "paused"
        } else if status.in_game {
            "game"
        } else if working {
            "reading"
        } else {
            "idle"
        };
        Self {
            state,
            done,
            total,
            error: error.map(str::to_owned),
        }
    }
}

/// Lets something happen at most once per `interval`.
#[derive(Debug)]
pub struct Gate {
    interval: Duration,
    last: Option<Instant>,
}

impl Gate {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            last: None,
        }
    }

    /// Whether it is time. When it is, the gate starts counting afresh.
    pub fn ready(&mut self, now: Instant) -> bool {
        let due = self
            .last
            .is_none_or(|last| now.saturating_duration_since(last) >= self.interval);
        if due {
            self.last = Some(now);
        }
        due
    }

    /// How long until `ready` would say yes (zero if it would now).
    pub fn wait(&self, now: Instant) -> Duration {
        self.last.map_or(Duration::ZERO, |last| {
            self.interval
                .saturating_sub(now.saturating_duration_since(last))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(done: usize, total: usize, live: usize, in_flight: usize, paused: bool) -> Status {
        Status {
            backlog_done: done,
            backlog_total: total,
            live_pending: live,
            paused,
            in_game: false,
            in_flight,
        }
    }

    #[test]
    fn a_game_in_front_shows_as_game_but_the_users_pause_still_wins() {
        let playing = Status {
            in_game: true,
            ..status(412, 5885, 0, 0, false)
        };
        assert_eq!(StatusDto::from_engine(&playing, None).state, "game");

        let both = Status {
            paused: true,
            ..playing
        };
        assert_eq!(StatusDto::from_engine(&both, None).state, "paused");
    }

    #[test]
    fn nothing_to_do_is_idle() {
        let dto = StatusDto::from_engine(&status(0, 0, 0, 0, false), None);

        assert_eq!(dto, StatusDto::idle());
    }

    #[test]
    fn a_finished_backlog_is_idle_but_keeps_its_count() {
        let dto = StatusDto::from_engine(&status(50, 50, 0, 0, false), None);

        assert_eq!((dto.state, dto.done, dto.total), ("idle", 50, 50));
    }

    #[test]
    fn a_running_backlog_is_reading_with_its_progress() {
        let dto = StatusDto::from_engine(&status(412, 5885, 0, 4, false), None);

        assert_eq!((dto.state, dto.done, dto.total), ("reading", 412, 5885));
    }

    #[test]
    fn a_new_file_counts_as_work_after_the_backlog() {
        let dto = StatusDto::from_engine(&status(50, 50, 1, 1, false), None);

        assert_eq!((dto.state, dto.done, dto.total), ("reading", 50, 51));
    }

    #[test]
    fn pausing_wins_over_reading() {
        let dto = StatusDto::from_engine(&status(412, 5885, 0, 1, true), None);

        assert_eq!((dto.state, dto.done, dto.total), ("paused", 412, 5885));
    }

    #[test]
    fn the_error_is_passed_on() {
        let dto = StatusDto::from_engine(&status(0, 0, 0, 0, false), Some("disk full"));

        assert_eq!(dto.error.as_deref(), Some("disk full"));
    }

    #[test]
    fn the_status_serializes_as_the_window_expects() {
        let json = serde_json::to_string(&StatusDto::idle()).unwrap_or_default();

        assert_eq!(json, r#"{"state":"idle","done":0,"total":0,"error":null}"#);
    }

    #[test]
    fn a_gate_lets_one_through_per_interval() {
        let start = Instant::now();
        let mut gate = Gate::new(Duration::from_millis(500));

        assert!(gate.ready(start));
        assert!(!gate.ready(start + Duration::from_millis(100)));
        assert!(!gate.ready(start + Duration::from_millis(499)));
        assert!(gate.ready(start + Duration::from_millis(500)));
        assert!(!gate.ready(start + Duration::from_millis(600)));
    }

    #[test]
    fn a_gate_says_how_long_until_it_opens() {
        let start = Instant::now();
        let mut gate = Gate::new(Duration::from_millis(500));

        assert_eq!(gate.wait(start), Duration::ZERO);
        gate.ready(start);
        assert_eq!(
            gate.wait(start + Duration::from_millis(200)),
            Duration::from_millis(300)
        );
        assert_eq!(gate.wait(start + Duration::from_secs(9)), Duration::ZERO);
    }
}
