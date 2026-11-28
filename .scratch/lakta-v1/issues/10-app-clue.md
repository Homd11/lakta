# 10: App clue

**What to build:** A foreground-window tracker using `SetWinEventHook` that feeds window changes to the engine.

- The engine keeps the last window that isn't on the ignore list (the Snipping Tool and its overlay, Game Bar, the Windows shell, Lakta itself).
- Each new screenshot gets the app's exe name and window title from the moment the file was created.
- Titles from private-browsing windows are dropped, using a localized marker table.
- Screenshots found during reconciliation get no clue.
- The tracker never opens the game process beyond a limited query for its exe name.

**Blocked by:** 05

**Status:** ready-for-agent

- [ ] Engine tests with fake foreground events cover the following.
- [ ] A Snipping Tool overlay that appears just before the file is ignored.
- [ ] An Incognito, InPrivate or `التصفح المتخفي` title is dropped and the app name kept.
- [ ] Search finds a screenshot by its app name and by its window title.
- [ ] Screenshots found during reconciliation have no clue.
- [ ] Manual check: a Win+Shift+S snip over a browser tab is found by searching that tab's title.

## Notes from the ticket 04–05 reviews

- **Capture time:** attaching the clue at file-creation time needs a `created` time in `FileStat`. `GetFileAttributesExW` (used by `WindowsFiles::stat` since ticket 05) already returns it.
- **Live versus reconciled:** the queue already marks backlog tasks apart from live ones, so reconciled files can skip the clue.
- **Match the clue to the file's time, not "now".**
  - Keep a short rolling history of recent foreground windows, each with the time it came to the front.
  - Pick the window that was in front at the file's creation (or first-seen) timestamp, skipping the ignore list.
  - Don't use whatever window is active when the watcher's readiness delay ends: a quick Alt+Tab right after snipping would log the wrong app.
  - Test with fake foreground events and the fake clock: snip over app A, Alt+Tab to B 100 ms later, and the clue must still be A.
