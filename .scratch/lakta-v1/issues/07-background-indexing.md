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
