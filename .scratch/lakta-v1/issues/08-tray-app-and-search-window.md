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

**Status:** ready-for-agent

- [ ] `Win+Shift+F` opens a focused search box in under 100 ms (after the first open).
- [ ] Typing shows matching thumbnails right away. Arabic snippets show correctly, joined and right to left.
- [ ] The UI follows the Windows display language (English or Arabic) and has no hard-coded strings.
- [ ] If the hotkey can't be registered, a tray notice appears.
- [ ] The tray menu works.
- [ ] The Windows 10 notice shows on first run there. Tested with a faked OS version if no Windows 10 machine is available.
- [ ] No network requests at all, confirmed with the CSP and in DevTools.
