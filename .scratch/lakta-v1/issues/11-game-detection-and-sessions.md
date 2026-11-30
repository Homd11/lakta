# 11: Game detection and sessions

**What to build:** Detecting when the user is in a game, and grouping game screenshots into sessions:

- **"In game"** means the foreground app covers its whole monitor or the notification state reports exclusive D3D fullscreen (not "busy": that holds while any fullscreen window is open, even one behind, so it made every window look like a game), and it isn't a known browser, media player, or chat or call app (Discord, Zoom, Teams). The pause also ends when the game's process exits, even if the window that comes to the front is an ignored one (Lakta's own, a snipping tool). A per-app user override takes precedence.
- **While in game,** indexing pauses. New screenshots still get their record, app clue and thumbnail right away; their OCR waits until the game ends.
- **Game sessions** start when the game is first in front and end when its process exits. Screenshots taken during a session are linked to it.

**Blocked by:** 10, 07

**Status:** done (2026-11-30)

- [x] With fake foreground and clock events: no OCR calls happen while in game, and they resume afterwards.
- [x] A screenshot taken during a game is searchable by app name right away, and by its text after the game ends.
- [x] A session ends when the game process exits, and its screenshots are linked to it.
- [x] A fullscreen browser or video player doesn't count as a game, and the user override wins over the detection.

Checked live with a stand-in game (a borderless fullscreen window from another process):
- A screenshot during it was found by its app at once, and its text wasn't read until the game closed.
- The session ended with its 1 screenshot when the process exited.
- Fullscreen Edge didn't pause reading.
