# Lakta (لقطة) v1 — Spec

Working name: **Lakta** (Arabic for "a shot / snapshot"). Easy to rename later.

## Problem Statement

I take a lot of screenshots: 5,856 so far, almost all with Win+Shift+S. A few more come from Xbox Game Bar while gaming. They all land in folders named like `Screenshot 2026-11-27 150700.png`, so finding a specific one is hopeless. I remember what was *in* it ("the invoice", "error 0x80070005", "that Valorant ace"), not when I took it.

Windows Recall could do this, but it needs a Copilot+ PC and records my whole screen all the time, which I don't want. I want something small that only looks at my screenshot folders, works fully offline, reads Arabic and English, and finds a screenshot from one word.

Game screenshots are the hard case. They usually contain no useful text, so text recognition alone can't find "valorant".

## Solution

A small Windows tray app that:

- **Watches only the folders I choose.** By default that's my real Screenshots folder (wherever OneDrive moved it) and the Game Bar captures folder.
- **Reads the text in every new screenshot** with the OCR engine built into Windows, in Arabic and English, and stores it in a local search index.
- **Remembers which app and window were on screen** when each screenshot was taken, so `valorant` or the name of a YouTube channel finds it even with no text in the image.
- **Opens a search window from a global hotkey.** Results appear as I type, and keyboard shortcuts copy the image, copy its text, open it, or show it in Explorer.
- **Lets me tag game screenshots without interrupting a match.** After the game closes, it offers to tag that session's screenshots in one go. An optional, non-intrusive in-game hint lets me tag one right away if I choose to.
- **Never uses the internet,** and never downloads OneDrive files that live only in the cloud.

## Goals

1. Find any screenshot that contains readable text by typing one word I saw in it, in Arabic or English, in well under a second.
2. Find game and browser screenshots by app name or window title.
3. Stay invisible: tiny idle footprint, no lag while gaming, no focus stealing.
4. Index my existing 5,856 screenshots once in the background, then each new one within a few seconds.

## Non-goals (v1)

- AI image search ("sunset", "sniper scope"). Planned for v2, after a week of real use shows whether it's needed. The schema should leave room for it, nothing more.
- Indexing videos (Game Bar `.mp4` clips) or any non-image files.
- Watching the clipboard for snips that were never saved to disk.
- Sync between PCs, cloud backup, or sharing.
- Editing or annotating screenshots.
- Auto-update, installers or code signing beyond a working local build.

## Anti-goals (a failure even if it "works")

- It sends anything over the network, ever: telemetry, fonts, update checks.
- It downloads a OneDrive cloud-only file, using internet quota.
- It injects into, hooks into, or reads the memory of a game process (Vanguard risk).
- It steals keyboard focus while a game is in front.
- It causes noticeable stutter in games through heavy background indexing.
- It modifies, moves or deletes my image files.
- It saves window titles from private/incognito browser windows.

## Constraints

- Windows 11 x64 only. On this PC: OneDrive-redirected Pictures folder; Windows OCR languages `ar-SA` and `en-US` installed; MSVC (VS 2022), WebView2, Node and git present; Rust not yet installed.
- Rust stable. The UI is a web page in a Tauri v2 window.
- Everything stays on this PC. Data lives in `%LOCALAPPDATA%\Lakta`, never in OneDrive.
- Arabic must display correctly (letters joined, right-to-left) everywhere it appears.

## Approaches considered

**How the window is built** (the main "how" decision):

| Option | Arabic display | RAM with window open | Effort | Verdict |
|---|---|---|---|---|
| **Tauri v2** (web page UI, Rust core) | Perfect | ~60–120 MB, freed when closed | Low; thumbnail grids are easy in HTML | **Chosen** |
| Native Win32 + DirectWrite | Perfect | Lowest | Several times more UI code; thumbnail grid and tag screen are painful | Rejected for v1 |
| egui | Broken (letters not joined, wrong direction) | Low | Low | Ruled out |

**Process model:** one Tauri process that lives in the tray. The watcher, indexer and foreground tracker run on Rust threads. The search window is created on first use and then only hidden, never destroyed, so every later open is instant. That costs about 80–150 MB of WebView2 memory, which is acceptable on this 32 GB PC. Destroying and recreating it would add roughly half a second to most opens, because searches are occasional. A separate background service plus a UI process was considered and rejected: two processes to install and keep in sync, for little gain.

**Search matching:** FTS5 with the default word tokenizer misses `فاتورة` inside `الفاتورة`. A trigram tokenizer fixes that but can't match terms under 3 characters (`IP`, `AI`), and a `LIKE '%IP%'` fallback matches junk ("ship", "script"). **Chosen:** a trigram index for terms of 3+ characters, plus a whole-word index for shorter terms.

## User Stories

### Indexing

1. As a user, I want Lakta to find my real Screenshots folder even though OneDrive moved it, so that it works without setup.
2. As a user, I want to add and remove watched folders (e.g., Game Bar's captures folder), so that screenshots from other tools are included.
3. As a user, I want every new PNG/JPG/BMP screenshot indexed within a few seconds of being saved, so that I can find it right away.
4. As a user, I want my existing screenshots indexed once in the background, so that my 5,856 old screenshots are searchable.
5. As a user, I want to see indexing progress ("1,234 / 5,856"), so that I know when old screenshots are searchable.
6. As a user, I want screenshots taken while Lakta was closed to be indexed the next time it starts, so that nothing is missed.
7. As a user, I want screenshots I deleted to disappear from search, so that results never point to missing files.
8. As a user, I want a renamed or moved screenshot to keep its tags and app clue, so that organizing files doesn't lose information.
9. As a user, I want OneDrive cloud-only files skipped, and indexed later if they become local, so that indexing never uses my internet quota.
10. As a user, I want a half-written file to be retried instead of failing, so that screenshots being saved at that moment still get indexed.
11. As a user, I want videos and non-image files ignored, so that the index stays clean.
12. As a user, I want text read in both Arabic and English for every screenshot, so that mixed-language screenshots are fully searchable.
13. As a user, I want large screenshots (4K, ultrawide) read correctly, so that big monitors aren't a blind spot.

### App clue

14. As a user, I want each new screenshot to record the app and window title that were in front when I took it, so that I can search `valorant` or a site name.
15. As a user, I want the Snipping Tool overlay ignored when recording the app clue, so that screenshots aren't all labeled "Snipping Tool".
16. As a user, I want private/incognito browser windows to record only the app name, never the title, so that private browsing stays private.
17. As a gamer, I want the app clue read without touching the game process, so that anti-cheat has nothing to object to.

### Search

18. As a user, I want a global hotkey that opens the search window from anywhere, so that searching takes one keystroke.
19. As a user, I want results to update as I type, so that I find things without pressing Enter.
20. As an Arabic speaker, I want `ايصال` to find `إيصال`, `شاشه` to find `شاشة`, and words with diacritics to match words without them, so that spelling variants don't hide results.
21. As an Arabic speaker, I want `فاتورة` to find `الفاتورة`, so that the attached "ال" doesn't break search.
22. As a user, I want 2-letter searches like `IP` or `AI` to match only whole words, so that results aren't full of junk.
23. As a user, I want Arabic-Indic digits (`٣٤٥`) to match Western digits (`345`), so that numbers are found either way.
24. As a user, I want to search by app name, window title, file name, folder name, tags and screenshot text, all in one box, so that I don't have to think about where a word is stored.
25. As a user, I want several words to narrow the results (all must match), so that `valorant ace` finds the exact one.
26. As a user, I want date words like `today`, `yesterday`, `this week`, `last week`, `this month`, `اليوم`, `امبارح`, `أمس`, `الأسبوع ده` and `الأسبوع اللي فات` to filter by date, so that I can narrow by time.
27. As a user, I want results as a thumbnail grid, newest first among equally good matches, so that I can spot the right one visually.
28. As a user, I want each result to show the matching text snippet, app, window title and date, so that I can tell similar screenshots apart.
29. As a user, I want a preview that highlights where my word appears in the image, so that I can confirm the match at a glance.
30. As a user, I want an empty search box to show my most recent screenshots, so that the window is useful immediately.

### Actions on a result

31. As a user, I want `Enter` to copy the image to the clipboard and close the window, so that I can paste it straight into Discord or WhatsApp.
32. As a user, I want `Ctrl+Shift+C` to copy the screenshot's text, so that I can reuse text from images.
33. As a user, I want `Ctrl+Enter` to open the image in my default viewer, so that I can see it full size.
34. As a user, I want `Alt+Enter` to open Explorer with the file selected, so that I can find it on disk.
35. As a user, I want the arrow keys to move between results and `Esc` to close the window, so that I never need the mouse.

### Tags

36. As a gamer, I want a tag-review window after a game closes, showing that session's screenshots, so that I can tag them without being interrupted mid-match.
37. As a gamer, I want tag suggestions based on tags I've used for that game before, so that tagging is one click.
38. As a gamer, I want to select several screenshots and apply a tag to all of them, so that tagging is fast.
39. As a gamer, I want to skip the review window, so that tagging never feels mandatory.
40. As a gamer, I want an optional 3-second "📸 Saved · Win+Shift+F to tag" hint that never takes focus and lets clicks pass through, so that I know the screenshot worked without leaving the game.
41. As a gamer, I want the same Lakta hotkey to open a small tag box for my latest screenshot when I've just taken one in a game, so that I can tag right away when I choose to, with only one hotkey to remember.
42. As a gamer, I want to change the hotkey and turn the hint off, so that they don't clash with my game keybinds or anti-cheat worries.
43. As a user, I want Lakta's hotkey never to override shortcuts my other apps use (like reopening a closed browser tab, or code hints in VS Code), and to warn me if the hotkey I pick is already taken, so that Lakta never breaks the apps I use every day.
44. As a user, I want to add or remove tags on any screenshot from the search window, so that I can tag non-game screenshots too.
45. As a user, I want to reopen the latest game session's tag review from the tray, so that I can tag later if I skipped it.

### Background behavior and privacy

46. As a gamer, I want indexing to pause while a game is in front, then resume, so that it never costs FPS.
47. As a user, I want Lakta to start with Windows and live in the tray, so that it's always ready.
48. As a user, I want a tray menu with Search, Tag recent game screenshots, Pause indexing, Settings and Quit, so that I can control it without the hotkey.
49. As a user, I want to exclude folders and remove individual screenshots from the index (without deleting the file), so that sensitive screenshots aren't searchable.
50. As a user, I want a "clear the whole index" option, so that I can wipe everything Lakta stored.
51. As a user, I want Lakta to never connect to the internet, so that my screenshot text never leaves my PC.

## Implementation Decisions

### Modules

- **Core engine** (a Rust library, no UI): owns all behavior and is the single test seam. It talks to the outside world only through small interfaces ("ports"):
  - **Text recognizer**: given image bytes and a language, returns recognized lines and words with their bounding boxes. The real implementation uses `Windows.Media.Ocr`; tests use a fake.
  - **File probe**: existence, size, modified time, "cloud-only" status, content hash and bytes for a path. Real: the file system. Tests: a fake.
  - **Clock**: the current time. Real: the system clock. Tests: a fake you can move forward.
  - **Thumbnail maker**: image → small thumbnail stored in the app data folder.
- **Store**: SQLite (bundled, with FTS5), inside the core.
- **Windows adapters** (thin, little logic): the folder watcher, the foreground-window event hook, Windows OCR, the cloud-attribute check, known-folder lookup, global hotkeys, the clipboard, Explorer "select file", the in-game hint overlay window, the Run key for autostart.
- **Tauri shell**: tray icon and menu, window lifecycle, and commands that forward to the core engine.
- **Web UI**: plain HTML/CSS/JS, no framework and no build step. Three screens: Search, Tag review, Settings. A strict Content Security Policy blocks all remote loads.

### Engine API (the shape, not the exact signatures)

Events in:
- a file appeared, changed or disappeared at a path
- the foreground window changed (app exe name, window title, whether it covers the whole monitor, monitor info)
- the app started (run reconciliation)

Queries and commands:
- search(query text) → ranked results with snippets and match positions
- recent(n)
- tag / untag (screenshot ids, tag)
- tag suggestions for an app
- the pending game session for review
- remove from index
- indexing status
- settings get/set

The indexing work queue lives in the engine, which decides what to index next and when to pause. The Windows adapters only run the OCR the engine asks for.

### Data model (shape)

- **screenshot**: id, path, content hash, size, modified time, captured-at time, status (`pending` | `indexed` | `skipped_cloud` | `failed`), app exe, window title (nullable), game session id (nullable), OCR text per language, word boxes per language (JSON), thumbnail path.
- **tag**: name (normalized) and display name. **screenshot_tag** is the link between them.
- **game_session**: id, app exe, start, end, reviewed flag.
- **watched_folder**: path, enabled, excluded flag.
- **Search index**: one trigram FTS5 table and one word-tokenized FTS5 table over the *normalized* text of: tags, app exe, window title, file name, folder name, OCR Arabic, OCR English. Column weights rank tags, app and title above file name, and file name above OCR text.
- **Room for v2:** an `embedding` table keyed by screenshot id can be added later without changing anything above.

### Arabic and text normalization

One function, applied both when indexing and when searching:
- Lowercase Latin letters.
- Remove Arabic diacritics (U+064B–U+0652, U+0670) and tatweel (U+0640).
- Unify letters: `أ إ آ ٱ` → `ا`, `ة` → `ه`, `ى` → `ي`, `ؤ` → `و`, `ئ` → `ي`.
- Arabic-Indic and Persian digits → `0–9`.
- Collapse whitespace.

### Query handling

- Split the query into terms; date words become a date filter, not terms.
- Terms of 3+ characters match the trigram index; terms of 1–2 characters match the whole-word index.
- All terms must match (AND).
- Rank by weighted relevance, then by newest first.
- Return at most a few hundred results.

### Indexing pipeline

- **Accepted file types:** `.png`, `.jpg`, `.jpeg`, `.bmp`, matched without case. Everything else is ignored.
- **Cloud-only check:** a file with the recall-on-data-access, recall-on-open or offline attribute is marked `skipped_cloud` without being read. Reconciliation re-checks these.
- **Half-written files:** retry with backoff until the size stops changing and the file opens, up to a limit, then mark `failed`. Failed files are retried on the next startup.
- **Moves and renames:** a new file whose content hash matches a record whose file has disappeared takes over that record, keeping its tags, app clue and OCR text, with no new OCR pass. Deletions remove the record after reconciliation confirms the file is gone.
- **Hashing cost:** the content hash is computed once, when a file is first seen. Reconciliation compares path, size and modified time, and hashes only new or changed files, so startup never re-reads all 5,856 images.
- **Attribute-only changes are ignored.** OneDrive pinning and sync touch file attributes; these never trigger a new OCR pass. The one exception: a `skipped_cloud` file that has become local gets indexed.
- **OCR:** run one pass per installed language (`ar-SA`, `en-US`) and store both. Scale images down to the engine's maximum dimension when they're larger.
- **Priority:** live screenshots go ahead of the backlog. Backlog workers run at low priority, and the worker count comes from the benchmark in the first ticket.
- **Pausing:** pause while "in game" and when paused from the tray. A screenshot taken during a game gets its record, app clue and thumbnail right away; its OCR waits until the game ends.

### App clue and game detection

- **Foreground tracking:** a `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` listener keeps the last foreground window that is *not* on an ignore list: the Snipping Tool and its screen-clipping overlay, Game Bar, the Windows shell, and Lakta itself. It reads only the exe name (via a limited query) and the window title, never game memory.
- **Attaching the clue:** a screenshot that appears while Lakta is running gets the clue recorded at the moment the file was created. Screenshots found during reconciliation have no clue.
- **Private windows:** the title is dropped when it contains a private-browsing marker (InPrivate, Incognito, Private Browsing, and Brave's equivalent).
- **What counts as "in game":** the foreground app covers its whole monitor, or the notification state reports D3D fullscreen or busy; and it isn't a known browser or media player. In Settings, I can mark any app as "game" or "not a game" to override this.
- **Game sessions:** a session starts when a game is first in front and ends when its process exits. Screenshots taken during the session are linked to it. When the session ends with at least one screenshot, the tag-review window opens.

### In-game hint and quick tag

- **The hint:** a native top-most window that never activates, lets clicks pass through and has no taskbar entry. It shows for 3 seconds, only when "in game". On by default, toggled in Settings. It can't appear over true exclusive fullscreen, which is accepted.
- **Quick tag:** there is no second hotkey. While "in game", if a screenshot was taken in the last 60 seconds, the Lakta hotkey opens a small tag box for that screenshot instead of search, with a "search instead" option. It takes focus only because I pressed the hotkey.

### Hotkey

- **One global hotkey,** default `Win+Shift+F` ("find"), configurable.
- **Why a Win-key combo:** a global hotkey overrides that combo in every app. Everyday apps use Ctrl/Alt/Shift combos (`Ctrl+Shift+T` reopens a closed browser tab, `Ctrl+Shift+Space` shows code hints in VS Code), but almost never the Win key.
- **Checked on this PC:** `Win+Shift+F` registers successfully. `Win+Alt+F`, `Win+Alt+T`, `Win+Shift+A` and `Win+Shift+Space` are already taken; `Win+Shift+Space` switches the keyboard language, which matters for Arabic/English typing.
- **Clash detection:** registering only catches clashes with other *global* hotkeys, not shortcuts inside apps (`Ctrl+Shift+T` "registers" fine and would still break the browser). So:
  - If registration fails at startup, Lakta shows a tray notice and opens Settings to pick another combo.
  - The hotkey picker warns when a combo has no Win key.

### Search window behavior

- **Window lifecycle:** the search window is created on first use and then only hidden, never destroyed, so it reopens instantly.
  - **Optional trim:** while hidden, the builder may lower WebView2's memory use with its "low memory target" setting, if Tauri makes it reachable without problems. This is not required.
  - **Other windows:** the tag review and Settings windows are created when needed and destroyed when closed, since they're rarely used.
- **Shortcuts:**
  - `Enter`: copy the image as a bitmap and as PNG, so Discord and WhatsApp paste it as an image, then hide the window.
  - `Ctrl+Shift+C`: copy the OCR text.
  - `Ctrl+Enter`: open the image.
  - `Alt+Enter`: show it in Explorer.
  - Arrow keys move between results; `Esc` hides the window.
- **Arabic display:** all text elements use `dir="auto"`, so Arabic shows right to left.

### Performance targets (measured, not guessed)

- Memory before the search window is first opened: under 30 MB.
- Memory after it has been opened (shown or hidden): under 200 MB. This is accepted in exchange for instant opening.
- From hotkey to a visible, focused search box (after the first open): under 100 ms.
- Search response: under 100 ms at 10,000 screenshots.
- A new screenshot is searchable within 3 s, when not deferred by a game.
- No visible FPS drop in a game while the backlog is indexing (paused).

## Testing Decisions

- **TDD throughout:** write a failing test, make it pass, then refactor.
- **One seam:** almost every test drives the **core engine API** with fake ports (text recognizer, file probe, clock) and an in-memory SQLite database. Tests check behavior you can observe through the API, like "after this file appears, searching `فاتورة` returns it", never internal tables or function calls.
- **Tested through the engine:** normalization (through search results), query parsing and date filters, short and long term matching, ranking order, the cloud-only skip, retries for half-written files, move/rename keeping tags, deletion, reconciliation after downtime, app-clue attachment including the Snipping Tool ignore list and private-window title dropping, the game session start/end and its review trigger, pausing while in game, tag suggestions, and remove-from-index.
- **Windows integration tests** (run on this PC, separate from the fast suite): real Windows OCR on fixture images (an English UI screenshot, an Arabic chat screenshot, a mixed Arabic/English one); real cloud-attribute detection when a OneDrive cloud-only file is available; the known-folder lookup returning the OneDrive Screenshots path.
- **Manual checklist** for things that can't be automated cheaply: global hotkeys, pasting from the clipboard into Discord and WhatsApp, the in-game hint over a borderless game, tray behavior, autostart, and the memory targets.
- **Prior art:** none; this is a new project.

## Out of Scope

AI/visual search, video files, clipboard capture, sync or cloud features, editing, an installer, auto-update, multi-user support, and support for anything other than Windows 11 x64.

## Further Notes

### Calls I made that you can override

- The name Lakta.
- One hotkey, `Win+Shift+F`, for both search and in-game quick tag.
- The in-game hint on by default.
- Autostart on by default.
- The tag review opening on game *exit*, not alt-tab. Valorant stays running between matches, so one review may cover several matches.
- Plain HTML/JS with no framework.
- Keeping the search window hidden in memory (about 100 MB) instead of rebuilding it each time.

### Left to the builder

Crate choices (folder watcher, SQLite binding, image/thumbnail library), the thumbnail format and size, exact retry and backoff timings, the backlog worker count (from the benchmark), how Game Bar's captures folder is located, multi-monitor details of fullscreen detection, the known browser/media-player list, and file layout.

### Open risks

- Windows OCR accuracy on stylized game fonts and small Arabic text. Ticket 1 measures it on real screenshots.
- Whether Vanguard minds a top-most overlay window. That's why the hint can be turned off.
