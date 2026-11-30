# 08: Tray app and search window

**What to build:** The Tauri v2 app:

- A tray icon with a menu: Search, Pause indexing, Settings (placeholder for now) and Quit.
- The engine running inside the app, watching and indexing.
- The global hotkey `Win+Shift+F`. If it can't be registered, the user gets a notice and a way to pick another.
- A search window created on first use and then only hidden, following the "Keep search window ready" setting.
- Results update as the user types, in a thumbnail grid. Thumbnails are generated at index time.
- The most recent screenshots when the box is empty.
- `dir="auto"` on all text, so Arabic shows right to left.
- UI text from translation files in English and Arabic, following the Windows display language.
- A strict Content Security Policy that blocks all remote loads.
- Indexing progress in the window header.
- A first-run notice on Windows 10 explaining the snip gap.

**Blocked by:** 03, 05

**Status:** done (2026-11-30)

- [x] `Win+Shift+F` opens a focused search box in under 100 ms (after the first open). Measured live from another focused app: 23 ms (first open 382 ms, when the window is created).
- [x] Typing shows matching thumbnails right away. Arabic snippets show correctly, joined and right to left. Search takes about 1–28 ms on a 5,886-screenshot index. Arabic was checked in the rendered window; the preview shows the whole OCR text with matches marked.
- [x] The UI follows the Windows display language (English or Arabic) and has no hard-coded strings. The strings live in `ui/i18n/*.json`, shared with the tray.
- [x] If the hotkey can't be registered, a notice appears. There's no tray balloon: the window opens once at startup with the notice, and the tray menu offers other shortcuts that are free on this PC. Checked live by holding the shortcut from another process first.
- [x] The tray menu works. Checked live: Search (with its shortcut), Pause indexing, Settings (disabled until ticket 15), Quit.
- [x] The Windows 10 notice shows on first run there. Tested with `LAKTA_FAKE_WINDOWS_BUILD=19045`; dismissing it saves to `settings.json`.
- [x] No network requests at all, confirmed with the CSP and in DevTools. The CSP allows only the app itself, IPC and `lakta.localhost`. A remote `fetch` and an https `<img>` were blocked live, and the milestone review found no remote loads.

## Notes from the ticket 04–05 reviews (prerequisites)

- **Thread safety:** `Engine` is `!Send`, because its boxed `Clock` and `FileProbe` lack `Send` bounds and it uses `RefCell`. Add `+ Send` (the test fakes move from `Rc` to `Arc`) so the engine can live in Tauri state behind a `Mutex`.
- **Keep OCR off the search thread** (see ticket 07), so typing stays under the 100 ms target while indexing runs.
- **Make word-start matching fast (from ticket 06b).** Ticket 06b filters trigram candidates in Rust to enforce word-start matching for Latin terms. On the author's real index (about 3,000 screenshots), `play` went from 73 ms to 234 ms, which already misses the 100 ms target.
  - **Fix:** query the `search_words` FTS5 table (unicode61 tokens) with a prefix query (`"play"*`) for Latin terms. That's word-start matching, served from the index.
  - **Keep** trigram matching for Arabic and digit terms.
  - **Verify** on a copy of a real index.
- **Scheduling:**
  - Use a monotonic clock for the queue's due times; a wall-clock step backwards currently stalls retries.
  - Add an engine `next_due()` so the idle loop can block instead of waking 10 times a second.
- **Resilience:**
  - Log and continue on DB errors, instead of stopping the way `lakta run` does.
  - Show translated, short error messages.
  - Coalesce the reconciles triggered by watcher error events.
  - Give a one-time tray notice for a folder that can't be watched, instead of a line every 5 s.
- **Watch overflow:** Windows' watcher (via `notify`) never reports errors or buffer overflows. Add a periodic safety reconcile, or an own `ReadDirectoryChangesW` adapter, so a dropped burst of events is caught.
