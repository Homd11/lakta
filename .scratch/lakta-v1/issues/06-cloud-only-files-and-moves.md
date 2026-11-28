# 06: Cloud-only files and moves

**What to build:** Two pieces of file handling:

- **Cloud-only files** (recall-on-data-access, recall-on-open or offline attributes, from any cloud-files provider) are recorded as `skipped_cloud` without their bytes ever being read. They're indexed once they become local.
- **Renamed or moved screenshots** inside the watched folders keep their record, tags, app clue and OCR text, matched by a content hash that's computed once per file.

**Blocked by:** 05

**Status:** ready-for-agent

- [ ] A cloud-only file is skipped, and the fake probe confirms its bytes were never read.
- [ ] A cloud-only file that becomes local gets indexed.
- [ ] A rename or move keeps the tags, app clue and OCR text, with no new OCR call.
- [ ] Startup reconciliation doesn't re-hash files whose path, size and modified time haven't changed.
