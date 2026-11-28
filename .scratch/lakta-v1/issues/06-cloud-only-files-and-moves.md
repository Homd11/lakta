# 06: Cloud-only files and moves

**What to build:** Two pieces of file handling:

- **Cloud-only files** (recall-on-data-access, recall-on-open or offline attributes, from any cloud-files provider) are recorded as `skipped_cloud` without their bytes ever being read. They're indexed once they become local.
- **Renamed or moved screenshots** inside the watched folders keep their record, tags, app clue and OCR text, matched by a content hash that's computed once per file.

**Blocked by:** 05

**Status:** ready-for-agent

- [x] A cloud-only file is skipped, and the fake probe confirms its bytes were never read.
- [x] A cloud-only file that becomes local gets indexed.
- [x] A rename or move keeps the tags, app clue and OCR text, with no new OCR call.
- [x] Startup reconciliation doesn't re-hash files whose path, size and modified time haven't changed.

## Notes from the ticket 04–05 reviews (prerequisites)

- **Delay removals.**
  - Ticket 05 queues a removal as due immediately. After a rename, the old record is deleted before the new path's 250 ms readiness look, so move-by-hash has nothing to take over.
  - Delay it with a grace window, or remove only after reconciliation confirms the file is gone, as the spec says. The queue's due times make this a small change.
  - The remove step already re-stats the file, and a change event already cancels a pending removal.
- **Add `skipped_cloud`** to the `status` CHECK constraint in the schema, and bump `SCHEMA_VERSION`.
- **Make the status filter explicit in ranked search** (`status = 'indexed'`). Today it relies on failed rows having no FTS rows, which stops holding once more statuses exist.
