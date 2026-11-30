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

| Token        | Light     | Dark      | Job                                            |
|--------------|-----------|-----------|------------------------------------------------|
| `--sheet`    | `#FBFBFC` | `#24272E` | Search row, preview pane, footer               |
| `--canvas`   | `#EDEFF2` | `#1A1C21` | The results well behind the thumbnails         |
| `--graphite` | `#1B1F27` | `#E6E8EC` | Primary text                                   |
| `--pencil`   | `#5B6371` | `#A0A7B3` | Secondary text, key hints, group headers       |
| `--line`     | `#D9DCE2` | `#383C46` | Dividers, thumbnail edges, keycaps             |
| `--ink`      | `#2447C9` | `#8CA8FF` | Selection ring, focus, progress, links         |
| `--marker`   | `#FFE03A` | `#F2D33C` | Matched words: text band and image marks       |
| `--on-marker`| `#1B1F27` | `#17191E` | Text sitting on the marker band                |

Checked contrast: graphite and pencil on both neutrals are at least 4.5:1, ink
is at least 6:1 against both neutrals, and text on the marker band is over 12:1.

The marker on an image is translucent (about 55%) with a hairline darker edge,
so the word under it stays readable on light screenshots and the mark still
shows on dark ones (games, dark-mode apps).

## Type

One family: the Windows UI font. `Segoe UI Variable Text` for Latin, falling
back per glyph to `Segoe UI`, which carries Arabic. No web fonts, so nothing is
downloaded and the window matches the rest of Windows.

| Role        | Size / line | Weight | Used for                                 |
|-------------|-------------|--------|------------------------------------------|
| Query       | 20 / 28     | 400    | The search box, the focal point          |
| Body        | 14 / 20     | 400    | Snippets, notices                        |
| Strong      | 14 / 20     | 600    | File name in the preview, notice titles  |
| Meta        | 13 / 18     | 400    | Dates, folders, group headers (600)      |
| Key         | 12 / 16     | 400    | Keycaps and their labels                 |

Arabic text is set one step larger (body 15/24, meta 14/20), since Arabic
letters read smaller than Latin ones at the same size and need taller lines for
the dots and marks. Every count, time and size uses tabular Latin digits in
both languages (OCR can't read Arabic-Indic digits, and searches match the
digits people type).

Sentence case everywhere. No capitals for labels, no tracking, no eyebrows.

## Layout

```
┌──────────────────────────────────────────────────────────────────────┐
│ ⌕  invoice│                                      Reading 412 of 5,885 │ 56px search row
├══════════════════════════════════════════════════════════════════════┤ 2px progress (only while reading)
│                                           │ ┌──────────────────────┐ │
│ ▭▭▭▭  ▭▭▭▭▭▭▭  ▭▭  ▭▭▭▭▭▭                 │ │   preview image,     │ │
│ ▭▭▭▭▭▭  ▭▭▭▭  ▭▭▭▭▭▭▭▭                    │ │   word marked        │ │
│ ▭▭  ▭▭▭▭▭▭▭▭  ▭▭▭▭  ▭▭▭▭                  │ └──────────────────────┘ │
│        justified rows, ~120px tall,       │ matched line, word in    │
│        each thumbnail at its own shape,   │ a marker band            │
│        matches marked in yellow           │                          │
│                                           │ Today at 2:32 PM         │
│                                           │ Screenshot 2026-11-30.png│
│                                           │ C:\…\Pictures\Screenshots│
├───────────────────────────────────────────┴──────────────────────────┤
│ 37 matches                      Enter Copy  Ctrl+Enter Open  Esc Close │ 36px footer
└──────────────────────────────────────────────────────────────────────┘
```

- **The window is the search box.** No inner field border: the whole top row
  is the input, as in other Windows launchers. A magnifier icon at the start,
  progress text at the end.
- **Results** fill justified rows: each thumbnail keeps its own shape, and every
  row stretches to the full width, so phone screenshots, ultrawide shots and
  snips of one button all read correctly. Tile shapes are clamped to aspect
  ratios 0.6 to 2.4. A screenshot outside that range is cropped, never
  letterboxed, and the crop centres on the first matched word, so its mark is
  always in view. With no match (the recent view), tall images show their top
  and wide ones their middle.
- **Preview pane**, 320px, at the trailing side: the selected screenshot larger
  with its marks, the matched line as text, then when and where. Wide images
  show whole; tall ones are cropped to 0.6 around the match, at most 300px
  tall. Below 760px window width the pane folds away.
- **Footer**: the result count at the start, key hints at the end. Hints show
  only keys that work.
- **Empty box**: the most recent screenshots, grouped under day headings
  (Today, Yesterday, then dates). Day headings appear only here. Search results
  are ordered by match quality, so grouping them by day would hide the best
  match.
- Default size 880 × 560, centred on the monitor with the mouse, in its upper
  third. Resizable down to 600 × 400. No title bar: rounded corners and the
  window shadow come from Windows 11 itself; the search row and footer drag the
  window. `Esc` or a click outside the window hides it.
- **Surfaces, not Mica.** The search row and footer sit on `--sheet` and the
  results on the darker `--canvas`, split by 1px lines. Mica would need a
  transparent window and page, adding repaint risk every time the hidden window
  is shown, and Windows 10 doesn't have it.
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

**Thumbnail tile.** 6px radius, no shadow. A 1px `--edge` line is drawn over
the image (graphite at 14% in light, near-white at 16% in dark), so every
screenshot keeps an outline on either theme. In dark mode, unselected thumbnails
are dimmed to 90% brightness so white screenshots don't glare.
- Hover: edge turns `--pencil`, and a small `--sheet` label with the time
  appears at the bottom start corner ("2:32 PM", "Yesterday", "28 Nov"). The
  bottom end corner stays free for the app badge (ticket 10).
- Selected: 2px `--ink` ring, 2px outside the edge.
- Loading: the tile's shape filled with `--loading`. No shimmer.
- Missing image (file deleted since indexing): the shape with the file name
  centred in `--pencil`.
- Marks: one per matched word box, padded slightly past the word like a real
  highlighter stroke, at least 3px tall so they stay visible on small tiles.

**Search row states.**
- Indexing: `Reading 412 of 5,885` and a 2px `--ink` bar under the row.
- Paused: `Paused at 412 of 5,885` and a `Resume` text button.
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
