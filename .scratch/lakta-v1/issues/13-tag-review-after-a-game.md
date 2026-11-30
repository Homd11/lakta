# 13: Tag review after a game

**What to build:** When a game session ends with at least one screenshot, a tag-review window opens showing that session's screenshots:

- multi-select, suggested tags, adding a new tag, and Skip / Save buttons
- the tray item "Tag recent game screenshots" reopens the latest session
- sessions are marked as reviewed

**Blocked by:** 11, 12

**Status:** done (2026-12-01)

- [x] The review opens on session end and not on alt-tab. A session with no screenshots shows nothing.
- [x] Selecting several screenshots and clicking a suggested tag tags all of them.
- [x] Skip closes the window without changes, and the tray item reopens it (the tray item wasn't clicked live).
- [x] Manual check: playing a game, taking 2 screenshots and quitting shows the review.

Checked live with stand-in games (borderless fullscreen windows from other processes) on generated images:
- While a game is in front, the review waits, even when another game's session has ended behind it. Once no game is in front, it opens in front.
- Tagging by keyboard (Tab, type, Enter, Ctrl+Enter) tagged exactly that session's three screenshots and marked the session reviewed.
- A second session ending while the review is open moves the window to it. Esc skips it, marks it reviewed and adds no tags.

Found and fixed on the way:
- Windows' "busy" notification state holds while any fullscreen window is open, so it made every window look like a game. It's no longer used.
- Fullscreen Discord, Zoom and Teams aren't games.
- "In game" now ends when the game's process exits, even if Lakta's own window comes to the front next.
- A new window from a background app opens behind the one in front, so the review calls set_focus after it's created.
