# 15: Settings

**What to build:** The Settings window:

- **Folders:** watched and excluded folders.
- **OCR languages:** a toggle for each installed language, help on installing missing ones, and a clear message when none are installed.
- **Hotkey:** a picker that checks the combination can be registered, and warns when it has no Win key.
- **Toggles:** keep search window ready, the in-game hint, and start with Windows.
- **Games:** marking any app as "game" or "not a game".
- **UI language:** an override of the Windows display language.
- **Index cleanup:** removing one screenshot from the index, and clearing the whole index.

**Blocked by:** 08, 11

**Status:** ready-for-agent

- [ ] Each setting persists and takes effect without restarting, unless the setting says it needs a restart.
- [ ] Excluding a folder removes its screenshots from search.
- [ ] Turning an OCR language off stops new passes in that language.
- [ ] Picking a hotkey that can't be registered shows an error, and a non-Win combination shows a warning.
- [ ] "Start with Windows" adds and removes the autostart entry.
- [ ] Clearing the index empties search, and the image files stay untouched.

## Notes from the ticket 04–05 reviews

- **Path canonicalization:** queue keys lowercase paths with Unicode rules, while SQLite's `NOCASE` folds ASCII only. Give watched folders and paths one canonical form when the watched-folder table arrives here.
