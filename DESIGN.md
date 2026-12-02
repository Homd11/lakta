# Lakta design

How the search window looks and behaves, and why. Read this before changing
anything in `crates/lakta-app/ui/`.

## The surface

Lakta's search window is a tool people use mid-task. They press `Win+Shift+F`
in the middle of a chat, a game or a document, type a word they remember from a
screenshot, spot the right image, and leave. Most visits last a few seconds.
The window has to look like it belongs on Windows 11, open instantly, and stay
out of the way.

The window follows the Windows light or dark setting, because it pops up over
whatever the person is doing, at any hour.

## The idea: a highlighter for screenshots

Everyone who went to school knows the highlighter: you mark the words you will
need again, and later your eye finds the yellow on the page before it reads a
single line. Lakta does that to screenshots. The word you type is marked in
yellow **on the screenshot itself**, where it sits in the image, on every
thumbnail and on the preview.

This is possible because the index already stores where each OCR word sits in
the image (`screenshot.words`, with boxes). No other screenshot browser can show
this, so it is the one thing this design spends its boldness on. Everything else
stays quiet and native.

**The marker stroke is the signature.** A match is drawn the way a highlighter
lands: slanted, with uneven ends, sitting a little low on the word, the same
stroke as the logo's marked line. On images it's a translucent stroke over the
word box; in text it's a band with slanted ends. It marks matches and nothing
else, so the eye learns it once.

What we rejected, and why:

- **A photo-gallery look** (Photos, Google Photos): grey grid, date headers,
  system accent. That's the category default, and it treats screenshots as
  pictures, when people come here for the *words* in them.
- **A contact sheet with grease-pencil marks** is the literal reading of the
  name (لقطة, "a shot"). Film edges and frame numbers turn a working window into
  a costume.
- **The Snipping Tool's dimmed overlay** copies a tool's interface onto another
  tool.

## Palette

Two working colours on cool graphite neutrals: ballpoint blue ink and
highlighter yellow. Blue means "you are here" (selection, focus, the progress
bar). Yellow means "your word is here" (matches) and nothing else, ever. Neither
appears as decoration.

| Token          | Light            | Dark             | Job                                          |
|----------------|------------------|------------------|----------------------------------------------|
| `--glass`      | `#F1F3F6`        | `#1F2126`        | The search window and quick tag: every pane  |
| `--glass-top`  | `#FFFFFF`        | `#282B32`        | The search row                               |
| `--hairline`   | graphite 10%     | near-white 9%    | Lines between panes, above the OCR text      |
| `--raised`     | `#FFFFFF`        | `#2B2E36`        | Keycaps, notices, chips, the review's header |
| `--sheet`      | `#F7F8FA`        | `#23262D`        | The review's footer, Settings' section list  |
| `--canvas`     | `#ECEEF2`        | `#1A1C21`        | The review's cards, Settings' open section   |
| `--card`       | `#E1E4E9`        | `#262930`        | Behind a missing picture                     |
| `--placeholder`| graphite 6%      | near-white 6%    | Under a picture still loading; a review card |
| `--graphite`   | `#1B1F27`        | `#E6E8EC`        | Primary text                                 |
| `--pencil`     | `#5B6371`        | `#A0A7B3`        | Secondary text, key hints                    |
| `--line`       | `#D9DCE2`        | `#383C46`        | Keycaps, chips, fields                       |
| `--ink`        | `#2447C9`        | `#8CA8FF`        | Selection ring, focus, progress, links       |
| `--marker`     | `#FFE03A`        | `#F2D33C`        | Matched words: text band and image strokes   |
| `--on-marker`  | `#1B1F27`        | `#17191E`        | Text sitting on the marker band              |

Over Acrylic (see Layout), `--glass` and `--glass-top` turn translucent:
light `rgb(246 247 250 / 0.78)` and white at 50%, dark `rgb(28 30 36 / 0.80)`
and white at 4%. Windows' own Acrylic tint sits under them, so text keeps its
contrast whatever the desktop behind looks like.

Checked contrast: graphite and pencil on both neutrals are at least 4.5:1, ink
is at least 6:1 against both neutrals, and text on the marker band is over 12:1.

The marker on an image is a translucent stroke (about 60%, no edge line), so the
word under it stays readable on light screenshots and the stroke still shows on
dark ones (games, dark-mode apps).

## Type

One family: the Windows UI font. `Segoe UI Variable Text` for Latin, falling
back per glyph to `Segoe UI`, which carries Arabic. No web fonts, so nothing is
downloaded and the window matches the rest of Windows.

| Role        | Size / line | Weight | Used for                                 |
|-------------|-------------|--------|------------------------------------------|
| Query       | 22 / 30     | 400    | The search box, the focal point          |
| Body        | 14 / 20     | 400    | Notices, empty states; OCR text at 14/22 |
| Lead        | 15 / 22     | 600    | The preview's first line, notice titles  |
| Meta        | 13 / 18     | 400    | Dates, app; day headings in 600 graphite |
| Key         | 12 / 16     | 400    | Keycaps and labels, the file line        |

Arabic text is set one step larger (query 22/34, body 15/24, meta 14/20), since Arabic
letters read smaller than Latin ones at the same size and need taller lines for
the dots and marks. Every count, time and size uses tabular Latin digits in
both languages (OCR can't read Arabic-Indic digits, and searches match the
digits people type).

Sentence case everywhere. No capitals for labels, no tracking, no eyebrows.

## Layout

```
┌──────────────────────────────────────────────────────────────────────┐
│ ⌕  invoice│                                      Reading 412 of 5,885 │ 52px search row, --glass-top
├══════════════════════════════════════════════════════════════════════┤ 2px progress (only while reading)
│ results, on --glass, 60%                  │ preview, on --glass, 40%  │
│ ▭▭▭  ▭▭▭▭  ▭▭▭                            │ ┌────────────────────────┐│
│ ▭▭▭▭  ▭▭  ▭▭▭▭                            │ │ picture, larger than   ││
│ ▭▭▭  ▭▭▭  ▭▭▭▭                            │ │ any tile, word stroked ││
│   justified rows about 100px tall,        │ └────────────────────────┘│
│   3 to 4 tiles a row, whole images,       │ invoice.rs - billing      │ the title leads
│   no cards behind them,                   │ Code Editor, Yesterday    │
│   matches drawn as marker strokes         │ Screenshot … in Screenshots│
│                                           │ ─────────────────────────│ hairline
│                                           │ all OCR text, scrolls,    │
│                                           │ opens at the first match  │
├───────────────────────────────────────────┴───────────────────────────┤
│ 37 matches   Enter Copy image  Ctrl+Shift+C Copy text  Ctrl+Enter Open  Esc Close │ 34px footer
└──────────────────────────────────────────────────────────────────────┘
```

- **The window is the search box.** No inner field border: the whole top row
  is the input, as in other Windows launchers. A magnifier icon at the start,
  progress text at the end.
- **Results** fill justified rows: each thumbnail keeps its own shape, and every
  row stretches to the full width, so phone screenshots, ultrawide shots and
  snips of one button all read correctly. Rows aim at 100px, so 3 to 4 tiles fit
  a row. Tile shapes are clamped to aspect ratios 0.6 to 2.0.
  - Ordinary and wide screenshots always show whole, never cut at the sides. A
    shape wider than 2.0 sits centred, with clear space on either side.
  - Only tall scrolling screenshots (narrower than 0.6) fill their tile,
    cropped around the first matched word so its mark is always in view, or at
    their top when nothing matched (the recent view).
- **Preview pane**, about 40% of the width (at least 300px), at the trailing
  side. It is the focal point, so its picture is always larger than any tile.
  - The picture with its marks: wide images show whole, tall ones are cropped
    to 0.6 around the match, at most 260px tall.
  - What tells screenshots apart comes first: the window title that was in
    front when it was taken (marked where the search matched it), in the Lead
    style. Then the app and the friendly time ("Code Editor, Yesterday at 1:34
    PM"). Last, in the Key size, the file and its folder ("Screenshot …png in
    Screenshots"), since a file name is mostly a timestamp; the full path is
    its tooltip, never printed. A title that only repeats the app shows once,
    and a screenshot without a clue (found at startup, or taken in a private
    browser window) leads with its app, or with its file name; the file
    line then names only the folder.
  - Its tags, as small `--raised` chips with a remove button, then an "Add a
    tag" field. A tag the search matched is marked in `--marker`. While the
    field has focus, the tags used most with this screenshot's app are offered
    below it (up to 6, the typed start filters them); clicking one adds it.
  - Below them, a hairline, then the screenshot's whole OCR text, with no box
    around it, filling the rest of the pane and scrolling on its own. It opens at the first
    match, with every match marked, and uses `dir="auto"`. With no text:
    "No text was found in this screenshot."
  - Below 760px window width the pane folds away.
- **Footer**: the result count at the start, then the keys: `Enter` Copy
  image, `Ctrl+Shift+C` Copy text, `Ctrl+Enter` Open, `Alt+Enter` Show in
  folder, `Esc` Close. A key that isn't wired yet shows at half opacity with
  the tooltip "Coming in the next update". Narrow windows drop Show in folder,
  then Open, then Copy text. When an action fails, the count's place shows
  why for 4 seconds (see Keyboard and focus).
- **Empty box**: the most recent screenshots, grouped under day headings
  (Today, Yesterday, then dates). Day headings appear only here. Search results
  are ordered by match quality, so grouping them by day would hide the best
  match.
- Default size 960 × 600, centred on the monitor with the mouse, in its upper
  third. Resizable down to 600 × 400. No title bar. The app asks Windows 11 for
  rounded corners (`DWMWA_WINDOW_CORNER_PREFERENCE`); the shadow and the 1px
  frame come from Windows. The search row and footer drag the window. `Esc` or
  a click outside the window hides it.
- **One tint, on Acrylic where Windows has it.** The search window and quick
  tag pop up over whatever you were doing, so on Windows 11 22H2 and later
  they sit on Windows' Acrylic (the transient-window system backdrop, as Start
  uses) and their panes are layers of one tint, `--glass`, with the search row
  a lighter `--glass-top` and hairlines between. The app turns the backdrop on
  and tells the page with `init().backdrop`; the page then makes itself
  translucent. Where Windows has no backdrop (Windows 10, older Windows 11) or
  it fails, the same layout is painted solid. The tag review and Settings are
  windows you stay in, so they stay solid. A transparent window can repaint
  late when the hidden window is shown again: that is checked live.
- **Placeholder** teaches the date search: "Type a word or a date, like
  “yesterday”" / "اكتب كلمة أو تاريخًا، مثل «امبارح»".

## Right to left

The layout mirrors in Arabic: the magnifier sits on the right, the preview pane
on the left, rows fill from the right, and the arrow keys follow what the
person sees (Left moves to the next result). Use logical CSS properties only
(`inline-start`, `margin-inline`, `inset-inline`), never `left` or `right`.

All user text (queries, snippets, file names, folders) gets `dir="auto"`, so an
English snippet stays left to right inside the Arabic window and the reverse.
Paths are wrapped in `<bdi>`. Keycap names (`Enter`, `Esc`, `Ctrl`) stay in
English because that is what the keys say.

## Components and states

**Thumbnail tile.** No card behind it: the picture sits on the window, 3px
corners, with a crisp 1px `--edge` line drawn on the picture itself (graphite at
16% in light, near-white at 14% in dark), so every screenshot keeps an outline
on either theme and an unusual shape leaves clear space, not a grey box. No
dimming or overlay: every tile shows its screenshot as it is.
- Hover: the edge turns `--pencil`, and two small `--raised` labels appear: the
  time at the bottom start corner ("2:32 PM", "Yesterday", "28 Nov") and the
  app that was in front at the bottom end corner ("Google Chrome"). A tile
  narrower than 150px keeps only the time.
- Selected: 2px `--ink` ring, 3px outside the tile, so it never touches a
  bright image, and a faint `--placeholder` tint inside, so a very wide snip,
  centred in a taller tile, still sits in something.
- Loading: the picture's shape tinted `--placeholder`. No shimmer.
- Missing image (file deleted since indexing): the shape on `--card` with the
  file name centred in `--pencil`.
- Marks: one marker stroke per matched word box (see the idea), padded slightly
  past the word, at least 3px tall so they stay visible on small tiles.

**Search row states.**
- Indexing: `Reading 412 of 5,885` and a 2px `--ink` bar under the row.
- Paused: `Paused at 412 of 5,885` and a `Resume` text button.
- In a game: `Paused while you play`, with the bar in `--pencil` and no button.
  Reading picks up on its own once the game is no longer in front. New
  screenshots still show at once, found by app and file name until their text
  is read.
- Idle: nothing. The count lives in the footer.

**Notices.** These sit at the top of the results well: a full 1px border, an
icon, a title, one or two sentences, and at most one action. Never a coloured
stripe down one side.
- *Windows 10, first run*: Win+Shift+S snips aren't saved as files there, so
  Lakta can't see them, and here is what to use instead. Dismissed once, it
  never returns.
- *No OCR language*: Windows has no text-recognition language, with a button
  that opens language settings.
- *Index error*: what failed, and that Lakta keeps trying.

**Empty and no-result states teach the tool.**
- First run with nothing read yet: Lakta is reading the screenshots for the
  first time, and new snips are read first.
- No screenshots in the watched folders: which folders Lakta watches.
- No match: "No screenshot contains “xyz”". Then the next step: try part of
  the word, or a date such as "yesterday". While reading is still going on,
  also say that more results may appear.

## Keyboard and focus

Focus stays in the search box. The results are a listbox driven by
`aria-activedescendant`, and the first result is always selected. Arrow keys
follow the Windows Start menu:

- `Down` and `Up` move between rows, picking the tile nearest the same spot.
  Moving `Up` from the top row puts the arrows back into the text.
- Once in the results, `Left` and `Right` move between tiles. Before that, they
  move the text cursor.
- Typing puts the arrows back into the text and selects the first result again.

The selected tile scrolls into view. `Esc` hides the window, and opening it
again selects the last query, so typing replaces it. The result count is
announced politely once typing settles.

Actions work on the selected result, from anywhere in the window:

| Keys           | Action                                            | Then          |
|----------------|---------------------------------------------------|---------------|
| `Enter`        | Copy the image (as a bitmap and as PNG)            | Hide          |
| `Ctrl+Shift+C` | Copy the screenshot's whole OCR text               | Hide          |
| `Ctrl+Enter`   | Open the image in the default viewer               | Hide          |
| `Alt+Enter`    | Open Explorer with the file selected               | Hide          |
| Double-click   | Same as `Ctrl+Enter`                               | Hide          |
| `Ctrl+T`       | Move to the tag field of the selected screenshot   | Stay          |

In the tag field, `Enter` adds what's typed and `Esc` goes back to the search
box; no other window key acts there. Tags are compared without regard to case
or Arabic spelling variants, so `Ace` and `ace` are one tag, kept as first
typed.

Every action leaves the window, because the next step happens elsewhere
(pasting, viewing). The window hides only once the action succeeded. If it
fails (the file was moved or deleted, or the clipboard is busy), the window
stays, and the footer's count is replaced for 4 seconds by one short line
saying what went wrong, in `--graphite`: "Couldn't copy: the file was moved
or deleted." Nothing happens when there is no selected result.

## Tag review window

After a game closes with screenshots, a second window (960 × 640, created when
needed and closed for good afterwards) shows that session's screenshots, oldest
first, so they can be tagged in one go.

- **Header** (`--raised`): "Tag your Arena screenshots", then "12 screenshots,
  from Today at 8:10 PM". At the end: "12 of 12 selected" and a Select all /
  Select none text button.
- **Cards** on `--canvas`: a grid of 200px+ cards. Each picture shows whole
  (contain) in a faintly tinted (`--placeholder`) box, edged by its own pixels,
  with a round check at the start corner (filled `--ink` when selected). Under
  it are its tags as removable chips, or nothing. **Every card starts
  selected**, because tagging the whole session is the usual case, so the
  exception is what shows: a card left out fades to 45%, and no ring marks
  the selected ones.
- **Footer** (`--sheet`): "Tag the selected:", then suggested tags (`+` chips:
  the tags used most with this game) and an "Add a tag" field, which apply to
  every selected card. At the end are Skip and Save. Save is the only filled
  `--ink` button in the app. With nothing selected, the label says "Select
  screenshots to tag them." and the field is disabled.
- **Nothing is written until Save.** Skip closes it without changes. Both mark
  the session reviewed. The tray's "Tag recent game screenshots" reopens the
  latest session.
- **Keys:** arrows move between cards, `Space` selects, `Ctrl+A` selects all
  or none, `Enter` in the field adds the tag, `Ctrl+Enter` saves, and `Esc`
  skips.

## Quick tag

The hotkey, pressed while a game is in front and within 60 seconds of a
screenshot taken in it, opens this small box (520 × 220) for that screenshot
instead of search. At any other time the hotkey opens search as always.

- **Window:** frameless with rounded corners like the search window, centred
  on the game's monitor, not in the taskbar. Created on first use, then hidden
  and kept, like the search window.
- **Body** (`--glass`, over Acrylic like the search window): the picture
  (136px wide, contain, in a faintly tinted box) at the
  start. Next to it: "Tag this screenshot", then "Arena, Today at 8:10 PM" in
  `--pencil`, its tags as removable chips, then the "Add a tag" field with up
  to five `+` suggestions (the tags used most with this game).
- **Each tag is saved the moment it's added** (Enter or a suggestion), and a
  removed one at once too. There is no Save button.
- **Footer** (a hairline above it): `Enter` Add tag, `Esc` Back to the game. At the end,
  a "`Ctrl+F` Search instead" text button.
- **Keys:** `Enter` adds the typed tag; with nothing typed it closes. `Esc`
  closes. `Ctrl+F` hides the box and opens search. Closing gives the focus
  back to the game.
- **Gone:** if the screenshot was moved or deleted, it says "This screenshot
  was moved or deleted." and the field is hidden.

## In-game hint

For 3 seconds after each screenshot taken in a game, a small notice says it
was saved and how to tag it.

- **A native window, not a page:** it never takes the focus, clicks pass
  through it, it's always on top, and it has no taskbar entry.
- **Where:** the bottom end corner of the game's monitor (bottom right, or
  bottom left in Arabic), 24px from the edges, where game launchers show their
  own screenshot notices.
- **What:** the camera glyph (Segoe Fluent Icons E722) in `--ink`, then
  "Screenshot saved" in `--graphite` and, below it, "Win+Shift+F to tag it"
  in `--pencil`, with the hotkey as set. `--raised` background, a 1px
  `--line` border and Windows 11 rounded corners, light or dark like Windows.
- **When:** a second screenshot within the 3 seconds restarts them. No hint
  when the hotkey isn't registered (it would name a key that does nothing), and
  none when it's turned off (`"gameHint": false` in settings.json; the
  Settings window gets the switch).

## Settings window

Opened from the tray's Settings item (760 × 560, min 600 × 440). A normal
window with Windows' own title bar, in the taskbar, destroyed when closed.

- **Sections** down the start side on `--sheet` (200px): General, Folders,
  Text recognition, Games, Index, each with its Fluent glyph. The open one is
  `--raised` with Windows 11's short `--ink` bar at its start edge. Up and
  Down move between them.
- **The open section** on `--canvas`, at most 680px wide: its name (20px),
  then groups of rows. A row is `--raised` with a 1px `--line` border and
  6px corners: the setting and one line on what it does at the start, its
  control at the end. A message about a row (saved, taken, a warning) goes
  under it, inside the row.
- **Every change is saved at once.** There's no Save button. The interface
  language needs a restart: a bar on top says "Some changes take effect when
  Lakta restarts." with a Restart Lakta button.
- **Controls:** on/off switches drawn like Windows 11's (the on state filled
  `--ink`); a three-way choice (Automatic, Game, Not a game) as a segmented
  control whose chosen part is raised with `--ink` text; Windows' own
  dropdowns, styled flat.
- **Shortcut:** Win, Ctrl, Alt and Shift as keycaps that toggle, a dropdown for
  the key (A to Z, 0 to 9, F1 to F12), and "Use this shortcut". Picking keys
  can't be done by pressing them, since Windows keeps many Win combinations
  to itself. Without Win it warns; without Win, Ctrl or Alt it won't save.
  Another app holding it says so in the row.
- **Folders:** the watched folders as rows of paths (a long path ends in an
  ellipsis; the whole path is in its tooltip), each with a Remove text button,
  and an "Add a folder" button under the list, which opens Windows’ folder
  picker. Lakta reads the files right in each folder, not the folders inside
  it, and the text says so; so there is no list of skipped folders in v1.
- **Index:** how many screenshots can be searched, and "Clear and rebuild"
  with a second step in the row that says the tags go too.

## Remove from search

At the end of the search window's preview, a quiet `--pencil` text button,
"Remove from search". The first click turns it into "Click again to remove it
from search" for 4 seconds; the second removes it, and the footer says
"Removed from search. The file wasn't touched." Lakta never reads that file
again. Delete is not used: in the search box it deletes the next character.

## Motion

The window appears at once, with no fade or slide, because it is answering a
hotkey. The selection ring jumps without easing, and results swap without
transitions. The progress bar is the only thing that animates (width, 200ms
ease-out). `prefers-reduced-motion` turns that off too.

## Browser details we own

Text selection uses `--ink` at 25%. The caret is `--ink`. Scrollbars are thin
and use `--line` on `--canvas`. Focus rings are the selection ring. Numbers use
`font-variant-numeric: tabular-nums`.

This is an app window, not a page, so the WebView's browser features are off:
the right-click menu (everywhere), `Ctrl` + wheel and `Ctrl` + `+`/`-`/`0` zoom,
reload, find, print, and back/forward. Only the snippet and the file details in
the preview can be selected as text; tiles and chrome can't.

## Searching as you type

- A search starts 60ms after the last keystroke, and an answer that arrives
  after a newer search started is thrown away, so results never come back out
  of order.
- The first 30 tiles are drawn before the first paint, the rest on the next
  frame, and thumbnails load lazily.
- Search sends word boxes for the top 40 results only. Tiles further down ask
  for theirs (`marks(query, ids)`) as they come within 400px of view.

## Words

Plain, short and specific. Name things by what the person does: "Copy", not
"Copy image to clipboard"; "Reading 412 of 5,885", not "Indexing in progress".
Errors say what happened and what to do. Arabic is Modern Standard Arabic,
written fresh rather than translated word for word, with correct plural forms
through `Intl.PluralRules`.

## Logo

The "marked line": lines of text on an ink tile, one of them highlighted. It
is the moment the app exists for, a found word marked in yellow.

- `crates/lakta-app/icons/icon.svg` is the app icon. Its lines are rounded and
  its highlighter stroke is chisel-cut.
- `crates/lakta-app/icons/tray.svg` is the same mark cut to whole pixels, so it
  stays sharp at 16 px. Its solid tile reads on light and dark taskbars alike,
  so there is one tray icon, not two.
- Colours: `--ink` `#2447C9` tile, `#AFC0FF` text lines, `--marker` `#FFE03A`
  stroke.

## Gate against generic defaults

Before adding anything to this window, check:

- Yellow appears only on matched words. Blue appears only on selection, focus
  and progress.
- No cards, eyebrows, gradients, glows, glass or coloured side stripes.
  Middle-dot meta strings, emoji icons and progress rings are out too.
- Icons come from Segoe Fluent Icons (Segoe MDL2 Assets on Windows 10), the
  icon font Windows itself uses.
- One family, five type roles. A new role needs a reason here first.
- Every new state is added to this file.
