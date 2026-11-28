# 02: First search, end to end

**What to build:** The core engine API, which indexes a file through the text-recognizer port and searches the index. It stores data in SQLite with a trigram FTS5 index over normalized text, and does basic Arabic letter normalization.

The CLI gains `lakta index <folder>` (one pass, sequential) and `lakta search <query>`, which prints the path and a snippet for each result. The database lives in `%LOCALAPPDATA%\Lakta`, and `--db` overrides the location.

The OCR output also gets cleaned up, based on what ticket 01's benchmark, the author's `--show-text` check and a probe on generated images showed.

## Merging several OCR languages into one clean text

Windows OCR runs once per enabled language. Each engine also "reads" text in other scripts, and produces garbage when it does:

- The Arabic engine on English text gives reversed or mangled copies (`]oblectO*:t[`, `lnvoice`).
- The English engine on Arabic text gives Latin junk (`فاتورة` → `öJ9j•lJ`).
- Either engine can produce mixed-script noise on graphics and games (`وe`, `uyBإج؟`).

Concatenating the outputs would ruin `Ctrl+Shift+C`, bloat the index and skew ranking. So the merge works per word, using each word's script and its position (bounding box) in the image:

1. **Mixed-script tokens are dropped.** That means letters from two scripts inside one token with no space, like `وe`.
2. **Foreign readings lose to native ones.** A word is foreign when its letters are in a script that *another* enabled engine reads natively: Latin from the Arabic engine when English is enabled, for example. A foreign word is dropped when a native word sits in the same spot. It's kept when nothing else read that spot, because a rough reading beats a missing one. (A synthetic check found the English engine skipping `0x80070005` while the Arabic engine read it correctly.) Each language maps to a script through a small table (`ar` → Arabic, `en`/`fr`/`de`/… → Latin) that contributors can extend.
3. **Overlapping words keep only one,** whether they come from different engines or from overlapping tiles:
   - A word with letters beats a neutral one. Neutral means no letters, like `4512`.
   - Between two words in different scripts, the non-Latin one wins, so Arabic beats Latin junk in the same spot. This rule is tuned for Arabic with English. Scripts with Latin look-alike letters, like Cyrillic, may need a different rule once real screenshots are tested.
   - **Within one engine** (overlapping tiles), the bigger box wins by at least 10%, because a word cut off at a tile edge has a smaller box.
   - **Across engines, box size means nothing,** because engines split words differently. A probe on 16 px code text found the Arabic engine reading `[1, 2, 3]}` as one reversed token, `}2,31`, which replaced the English engine's `2,` and `31}`.
   - **For numbers and punctuation across engines,** a Latin-script engine wins. The Arabic engine reverses them (`45l2`, `}2,31`).
   - **Otherwise,** the earlier enabled language keeps its word.
6. **Symbol-heavy foreign words are dropped** even where nothing else read the spot. That means under 75% letters or digits, like the Arabic engine's reversed copy `]oblectO*:t[`. Error codes like `0x80070005` pass.
4. **Lines are rebuilt from the surviving words.** Checking 10 real Arabic screenshots (dark-mode chats, mixed notes, a shop next to an English panel, a map listing) showed three bugs in the first version, now fixed:
   - **Rows:** a word joins a row if it shares half its height with the row's *first* word. The row's span never grows. Before, a growing row swallowed the next line, interleaving `signed-in … Copilot … still … waiting`.
   - **Columns:** a horizontal gap wider than 2.5× the row's typical word height splits it into separate lines (side-by-side panels). Before, three panels became one run-on line. A side effect: form labels split from their values (`Name:` / `DER HOLLÄNDER …`), which still reads fine. Tables with normal spacing, like opening hours, stay intact.
   - **Direction:** a line reads right to left when its *rightmost* word with letters is Arabic, because RTL text starts at the right edge. The proportion of Arabic letters doesn't decide it, since technical Arabic full of English terms is still RTL.
   - **English inside Arabic:** in RTL lines, runs of words without Arabic letters (English, code, numbers) keep their left-to-right order, like Unicode's bidi rules. Before, `Welcome to the Outlier Community Help Center!` became `Comm Center! Help Community Outlier the to Welcome`, and `Left + (right - Left) / 2` was scrambled.
   - **Punctuation:** punctuation-only columns and rows (an Arabic sentence's final `.` drawn far left or a bit low) join their neighbour instead of becoming lines of their own.
   - **Known leftover:** punctuation at the edge of an English run inside Arabic can land on the wrong side (`Binary). Search`).
5. **The merged text is the only text Lakta stores and indexes.** It's also what `Ctrl+Shift+C` copies. Word boxes are kept, in original image coordinates, for highlighting later (ticket 09).

## Tiling tall and oversized images

The probe showed that Windows OCR loses text unpredictably on tall images. 1080×3500 with 22 px text found 1 of 3 lines, and 1920×6000 found 2 of 3, while 1920×3500 was fine. Neither the aspect ratio nor the engine's 10,000 px limit predicts which images fail. Large screens were fine: 7680×4320 (33 MP) with 24 px text read every line. So:

- **When to tile:**
  - Tall images: taller than 2× their width *and* over 2000 px tall.
  - Wide images: only when they exceed `MaxImageDimension`.
  - Small snips, such as a single wide line (1400×200) or a narrow column (300×1200), are read whole.
- **Why wide images aren't tiled:** cutting a wide image slices words in half. The first version did that to a 1400×200 snip, reading `Erro`, `Invoic` and `رة`.
- **Tall tiles:**
  - They span the full width, so words are never cut.
  - Each is 1.5× the width tall, at least 1600 px, and never over the maximum.
  - Neighbours overlap by 15% (at least 200 px), so no text line is cut.
- **Wide tiles (over the maximum):** as wide as the maximum allows.
- **Images over the maximum on both sides:** a grid of tiles.
- **Tiles replace downscaling.** Shrinking an oversized image also shrinks its text.
- **Merging:** each tile's word boxes are moved back to original coordinates, and duplicates from overlaps are removed by the merge rules above.

## Paths

Windows' file API (StorageFile) rejects relative paths and forward slashes, which failed a first CLI run with `0x800700A1`. The OCR adapter therefore turns every path into an absolute Windows path, and `lakta index` does the same for the folder, so each file has one spelling in the index.

**Blocked by:** 01

**Status:** done, except the author's Arabic check below

- [x] Engine tests use a fake recognizer and an in-memory database.
- [x] An indexed file is found by a word from its OCR text.
- [x] An indexed file is found by its file name.
- [x] A word that isn't in any screenshot finds nothing.
- [x] `فاتورة` finds `الفاتورة`.
- [x] Indexing the same file twice doesn't create a duplicate, including when it's reached through a relative path.
- [x] Merge: mixed-script tokens are dropped (even where no other engine read anything), symbol-heavy foreign junk is dropped, foreign readings lose to native ones, and Arabic beats overlapping Latin junk.
- [x] Merge: a number read by both engines appears once, and a number the Arabic engine split differently doesn't replace the English tokens (real-OCR test on 16 px code text).
- [x] Merge: an Arabic line's words come out in right-to-left reading order.
- [x] Tiling: the tile plan covers the whole image with the overlaps described above, and normal screenshots are a single tile.
- [x] Tiling: a generated 1080×3500 image with 22 px text at the top, middle and bottom has all three lines found. Before tiling, OCR read `Ipha` and `aavo`.
- [x] `lakta bench --show-text` prints the merged text too, so the author can check the merge on real screenshots.
- [x] Manual check: after `lakta index` on a folder of generated screenshots, `lakta search` finds each by an English word, an Arabic word (either spelling), an error code near the bottom of a tall image, two words together, and the file name.
- [ ] **The author:** check the merge on real Arabic screenshots (below).

## Checking Arabic on real screenshots (the author, locally)

`lakta bench` takes any folder. Copy a few screenshots that contain Arabic into a folder and run:

```
lakta bench "D:\arabic-check" --sample 10 --workers 1 --show-text
```

For each image this shows each language's raw text and then the merged text. Check that the merged text reads correctly and in the right order. Don't post the output.
