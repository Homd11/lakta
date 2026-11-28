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
