# 07: Background indexing of existing screenshots

**What to build:** A backlog queue that indexes existing screenshots in the background:

- New screenshots always go ahead of the backlog.
- Backlog workers run at low priority. Their count follows the rule from the benchmark in ticket 01, scaled to the PC's CPU cores.
- A progress status ("1,234 / 5,856").
- Pause and resume through the engine API.

**Blocked by:** 05, 01

**Status:** ready-for-agent

- [ ] A new file is indexed before the remaining backlog.
- [ ] The progress counts are correct.
- [ ] While paused, no OCR calls happen; after resume, indexing continues.
- [ ] Manual check: a full index of the author's folder completes, with its total time recorded (aggregate only).
- [ ] **One OCR engine per language per worker thread,** created once when the worker starts and reused for every image, never created and torn down per image. `lakta bench` already works this way. The `Invoic` flake below only appeared when many engines started at the same moment.
- [ ] **Parallel OCR quality check** (from ticket 02). In about 1 of 8 test runs, with OCR engines started in parallel, Windows OCR read "Invoice" as "Invoic". Repeated probes couldn't reproduce it in steady state. Before settling on the worker count, `lakta bench` reports how many images got different text with N workers than with 1. If parallel runs differ noticeably on real screenshots, start engines one at a time, or cut the worker count.

## Notes from the ticket 04–05 reviews (prerequisites)

- **First step: move OCR out of the engine.** Today `process_due` runs OCR inline, through the one `TextRecognizer` the engine owns. Split it:
  1. The engine hands out the next job (live first, honouring pause).
  2. A worker, with one OCR engine per language created once and reused, runs the OCR.
  3. The engine stores the result after re-checking the file's size and modified time.
  4. Keep the existing behaviour tests green.
- **Probe errors** (`FileProbe::stat` returning `Err`) are currently dropped until the next reconcile or event. Retry them with backoff, and report them.
- **Backlog newest first (found on the author's real folder).** Today the backlog is processed in alphabetical path order, because the queue is keyed by lowercased path. Snips from earlier the same day ("Screenshot 2026-11-29 …") come *last* among 5,857 files. Process the backlog by modified time, newest first; live files still go ahead of everything.
- **Removals wait for the whole index queue (from ticket 06).** A removal runs only when no index task is queued, so moves made while Lakta was off are detected first. During a long first-run backlog, a screenshot deleted meanwhile stays searchable until the backlog drains. When the worker pool lands:
  - Let live removals run after their 3 s grace delay, regardless of the backlog.
  - Keep only removals found by reconcile waiting for the backlog.
- **Revisit performance at about 10,000 files:**
  - `process_due` clones every due key on each call.
  - `reconcile` is O(folders × rows).
