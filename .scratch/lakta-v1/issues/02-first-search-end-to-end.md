# 02: First search, end to end

**What to build:** The core engine API, which indexes a file through the text-recognizer port and searches the index. It stores data in SQLite with a trigram FTS5 index over normalized text, and does basic Arabic letter normalization.

The CLI gains `lakta index <folder>` (one pass, sequential) and `lakta search <query>`, which prints the path and a snippet for each result. The database lives in `%LOCALAPPDATA%\Lakta`, and `--db` overrides the location.

**Blocked by:** 01

**Status:** ready-for-agent

- [ ] Engine tests use a fake recognizer and an in-memory database.
- [ ] An indexed file is found by a word from its OCR text.
- [ ] An indexed file is found by its file name.
- [ ] A word that isn't in any screenshot finds nothing.
- [ ] `فاتورة` finds `الفاتورة`.
- [ ] Indexing the same file twice doesn't create a duplicate.
- [ ] Manual check: after `lakta index` on a sample folder, `lakta search` finds a known screenshot.
