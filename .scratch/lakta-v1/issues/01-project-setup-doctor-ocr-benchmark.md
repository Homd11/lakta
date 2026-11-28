# 01: Project setup, `lakta doctor`, and the OCR benchmark

**What to build:** A Cargo workspace with the core library and a `lakta` command-line tool.

- `lakta doctor` prints everything needed to debug Lakta on any PC:
  - Windows version and build
  - installed OCR languages and which ones Lakta would enable by default
  - the real Screenshots folder (via the Windows known-folder lookup), whether it exists, and how many images it holds
  - whether the default hotkey `Win+Shift+F` can be registered
  - where Lakta keeps its data
- `lakta bench <folder>` runs Windows OCR on a random sample of images, in each enabled language and with 1, 2 and 4 workers, and prints **aggregate numbers only**: time per image (average, median, p95) per language, images per second per worker count, and the share of images where any text was found. It never prints or saves recognized text unless `--show-text` is passed, for local inspection only. It skips cloud-only files.

**Blocked by:** None (can start immediately).

**Status:** done, except the author's accuracy check

- [x] The pure logic is written test-first and `cargo test` passes: choosing the default OCR languages, picking only image files for the sample, and computing the stats.
- [x] On the author's PC, `lakta doctor` shows `ar-SA` and `en-US`, the OneDrive Screenshots path, and that `Win+Shift+F` is available.
- [x] `lakta bench` runs on 50 of the author's real screenshots and prints the numbers.
- [ ] `docs/benchmarks/ocr-v1.md` records the aggregate results (no screenshot text), the default worker-count rule, and a go/no-go on Arabic and game-screenshot accuracy based on a local manual check of about 10 images.
