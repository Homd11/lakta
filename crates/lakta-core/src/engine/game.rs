//! Games: noticing that one is in front, and grouping the screenshots taken
//! in it into a session that lasts until its process exits.

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{OptionalExtension, params};

use super::clue::{Clue, WindowEvent, is_ignored, searchable_app};
use super::live::{FileStat, Outcome};
use super::{Engine, Result, TextRecognizer, name_and_folder, normalize, write_search_rows};

/// Fullscreen apps that are not games. Add a row to cover another one. Exe
/// names are compared without regard to case.
const NOT_GAMES: [&str; 21] = [
    // Browsers.
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "vivaldi.exe",
    "arc.exe",
    // Media players and viewers.
    "vlc.exe",
    "mpv.exe",
    "wmplayer.exe",
    "Microsoft.Media.Player.exe",
    "Video.UI.exe",
    "PotPlayerMini64.exe",
    "mpc-hc64.exe",
    "mpc-be64.exe",
    "Photos.exe",
    "Microsoft.Photos.exe",
    "POWERPNT.EXE",
    // Chat and calls: fullscreen means a stream or a shared screen.
    "Discord.exe",
    "Zoom.exe",
    "ms-teams.exe",
];

/// Version 6 to 7, in place: game sessions.
pub(super) const MIGRATE_6_TO_7: &str = "
    ALTER TABLE screenshot ADD COLUMN game_session_id INTEGER;
    CREATE INDEX screenshot_game_session ON screenshot (game_session_id);
    CREATE TABLE game_session (
        id         INTEGER PRIMARY KEY,
        exe        TEXT NOT NULL COLLATE NOCASE,
        app        TEXT NOT NULL,
        pid        INTEGER NOT NULL,
        -- Unix seconds; ended_at is NULL while the game's process runs.
        started_at INTEGER NOT NULL,
        ended_at   INTEGER,
        -- Whether the user has been through its screenshots (ticket 13).
        reviewed   INTEGER NOT NULL DEFAULT 0
    );
";

impl<R: TextRecognizer> Engine<R> {
    /// Per-app choices that beat detection: `true` means the app is always a
    /// game, `false` that it never is. Keys are exe names, in any case.
    pub fn set_game_overrides(&self, overrides: HashMap<String, bool>) {
        *self.game_overrides.borrow_mut() = overrides
            .into_iter()
            .map(|(exe, game)| (exe.to_lowercase(), game))
            .collect();
    }

    fn is_game(&self, event: &WindowEvent) -> bool {
        if event.exe.is_empty() {
            return false;
        }
        match self.game_overrides.borrow().get(&event.exe.to_lowercase()) {
            Some(&game) => game,
            None => {
                event.fullscreen
                    && !NOT_GAMES
                        .iter()
                        .any(|exe| exe.eq_ignore_ascii_case(&event.exe))
            }
        }
    }

    /// Follows the foreground window in and out of games. The snipping tools
    /// and the shell pop up over a game without taking the player out of it.
    pub(super) fn track_game(&self, event: &WindowEvent) {
        if is_ignored(event) {
            // The desktop and taskbar mean the player left; the rest of the
            // ignored windows (snipping tools, Game Bar, search) are overlays.
            if event.exe.eq_ignore_ascii_case("explorer.exe") {
                self.in_game.set(false);
                self.game_pid.set(None);
            }
            return;
        }
        let in_game = self.is_game(event);
        self.in_game.set(in_game);
        self.game_pid.set(in_game.then_some(event.pid));
        if in_game {
            // A failed write only costs the session: the pause still holds.
            let _ = self.ensure_session(event);
        }
    }

    /// Starts a session for the game's process unless one is already open:
    /// coming back to a game continues its session.
    fn ensure_session(&self, event: &WindowEvent) -> Result<()> {
        let open: Option<i64> = self
            .db
            .query_row(
                "SELECT id FROM game_session WHERE pid = ?1 AND ended_at IS NULL",
                [event.pid],
                |row| row.get(0),
            )
            .optional()?;
        if open.is_none() {
            self.db.execute(
                "INSERT INTO game_session (exe, app, pid, started_at) VALUES (?1, ?2, ?3, ?4)",
                params![event.exe, event.app, event.pid, event.at.div_euclid(1000)],
            )?;
        }
        Ok(())
    }

    /// The process ids of the sessions still open: what the caller checks
    /// for being alive.
    pub fn open_session_pids(&self) -> Result<Vec<u32>> {
        let mut statement = self
            .db
            .prepare("SELECT pid FROM game_session WHERE ended_at IS NULL ORDER BY id")?;
        let rows = statement.query_map([], |row| row.get::<_, u32>(0))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// The process ids to check for being alive and report to
    /// `processes_alive`: the open sessions', and the game in front's.
    pub fn watched_pids(&self) -> Result<Vec<u32>> {
        let mut pids = self.open_session_pids()?;
        // Its session may be missing (a failed write): `processes_alive`
        // must still hear about it, or it ends the pause.
        if let Some(pid) = self.game_pid.get().filter(|pid| !pids.contains(pid)) {
            pids.push(pid);
        }
        Ok(pids)
    }

    /// Which processes still run, as far as the caller can tell: every open
    /// session whose pid is not in `alive` ends now. A session with
    /// screenshots is reported, for the review that follows a game.
    pub fn processes_alive(&self, alive: &[u32]) -> Result<Vec<Outcome>> {
        // The game in front has exited: whatever came to the front next may
        // be an ignored window (Lakta's own, a snipping tool) that would
        // otherwise leave the pause on.
        if self.game_pid.get().is_some_and(|pid| !alive.contains(&pid)) {
            self.in_game.set(false);
            self.game_pid.set(None);
        }
        let mut outcomes = Vec::new();
        let now = self.clock.now();
        let open: Vec<(i64, u32)> = {
            let mut statement = self
                .db
                .prepare("SELECT id, pid FROM game_session WHERE ended_at IS NULL")?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<std::result::Result<_, _>>()?
        };
        for (id, pid) in open {
            if alive.contains(&pid) {
                continue;
            }
            self.db.execute(
                "UPDATE game_session SET ended_at = ?2 WHERE id = ?1",
                params![id, now],
            )?;
            let screenshots: i64 = self.db.query_row(
                "SELECT COUNT(*) FROM screenshot WHERE game_session_id = ?1",
                [id],
                |row| row.get(0),
            )?;
            if screenshots > 0 {
                outcomes.push(Outcome::GameSessionEnded {
                    id,
                    screenshots: screenshots as usize,
                });
            }
        }
        Ok(outcomes)
    }

    /// Links screenshot `id` to the session of `exe` that was running when
    /// it was taken, if it isn't linked yet.
    pub(super) fn link_session(&self, id: i64, exe: &str, captured_at: i64) -> Result<()> {
        self.db.execute(
            "UPDATE screenshot SET game_session_id = (
                 SELECT id FROM game_session
                 WHERE exe = ?2 AND started_at <= ?3
                   AND (ended_at IS NULL OR ?3 <= ended_at)
                 ORDER BY started_at DESC LIMIT 1)
             WHERE id = ?1 AND game_session_id IS NULL",
            params![id, exe, captured_at],
        )?;
        Ok(())
    }

    /// Records a screenshot that appeared while a game is in front, with its
    /// name, folder and app but no text: it is searchable by those now, and
    /// read after the game.
    pub(super) fn store_pending(
        &self,
        path: &Path,
        stat: &FileStat,
        clue: Option<&Clue>,
    ) -> Result<()> {
        let captured_at = stat.modified.div_euclid(1000);
        let tx = self.db.unchecked_transaction()?;
        let app = clue.map(|clue| &clue.app).filter(|app| !app.is_empty());
        let exe = clue.map(|clue| &clue.exe).filter(|exe| !exe.is_empty());
        let title = clue.and_then(|clue| clue.title.as_ref());
        let id: Option<i64> = self
            .db
            .query_row(
                "INSERT INTO screenshot
                     (path, text, words, width, height, captured_at, size, modified, status,
                      app, app_exe, title)
                 VALUES (?1, '', '[]', 0, 0, ?2, ?3, ?4, 'pending', ?5, ?6, ?7)
                 ON CONFLICT (path) DO NOTHING
                 RETURNING id",
                params![
                    path.to_string_lossy(),
                    captured_at,
                    stat.size as i64,
                    stat.modified,
                    app,
                    exe,
                    title
                ],
                |row| row.get(0),
            )
            .optional()?;
        // Already recorded (a racing event): leave that record alone.
        let Some(id) = id else {
            return Ok(());
        };
        let (name, folder) = name_and_folder(path);
        let (name, folder) = (normalize(&name), normalize(&folder));
        let searchable = app.map_or_else(String::new, |app| {
            searchable_app(app, exe.map_or("", String::as_str))
        });
        let title = title.map_or_else(String::new, |title| normalize(title));
        write_search_rows(&self.db, id, &name, &folder, "", &searchable, &title)?;
        if let Some(exe) = exe {
            self.link_session(id, exe, captured_at)?;
        }
        tx.commit()?;
        let mut taken = self.taken_in_game.take();
        taken.push(id);
        self.taken_in_game.set(taken);
        Ok(())
    }
}
