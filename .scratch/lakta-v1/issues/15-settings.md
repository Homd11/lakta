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

**Status:** done (2026-12-02)

- [x] Each setting persists and takes effect without restarting, unless the setting says it needs a restart.
- [x] Excluding a folder removes its screenshots from search. (Removing a watched folder does it; see the note on subfolders.)
- [x] Turning an OCR language off stops new passes in that language.
- [x] Picking a hotkey that can't be registered shows an error, and a non-Win combination shows a warning.
- [x] "Start with Windows" adds and removes the autostart entry.
- [x] Clearing the index empties search, and the image files stay untouched.

Checked live in the real Settings window (driven over the WebView2 debugging port) on generated images in temp folders:
- **Opening:** a second launch with `--settings` opens Settings.
- **Start with Windows:** adds the HKCU Run entry with the exe's path, and removes it again.
- **Shortcut:**
  - A shortcut another program holds says so, and the old one keeps working.
  - A free one is saved and works.
  - Without Win, it warns.
- **Folders:**
  - A folder added with Windows' folder picker becomes searchable.
  - Removing a folder takes its screenshots out of search.
- **OCR languages:**
  - With Arabic off, a new screenshot's Arabic word isn't read (its English word is).
  - With Arabic back on, the next one's is.
  - Windows' Arabic OCR also reads Latin letters, so the reverse test shows nothing.
- **Games:** a game choice is saved in settings.json.
- **Remove from search:** takes the screenshot out of search, and the file stays.
- **Clear and rebuild:**
  - Removes the tags and reads everything again (a screenshot read without Arabic now matches its Arabic word).
  - Leaves the image files unchanged and keeps a removed screenshot removed.
- **Keep the search window ready:** turning it off destroys the hidden search window.
- **Interface language:** Arabic shows the restart bar. Restart Lakta starts a new instance, and Settings is then in Arabic, right to left.

**Subfolders:** Lakta reads the files right in each watched folder, not the folders inside it, which is what the defaults need (Screenshots and Captures are flat). So the "excluded folders" list is left out of v1. Its backend (`skippedFolders`, `skip_folder`) works, and could come back with recursive folders.

## Notes from the ticket 04–05 reviews

- **Path canonicalization:** queue keys lowercase paths with Unicode rules, while SQLite's `NOCASE` folds ASCII only. Give watched folders and paths one canonical form when the watched-folder table arrives here.
