# 05: Live folder watching

**What to build:** `lakta run`, a foreground CLI command, that:

- resolves the watched folders: the Screenshots known folder, Game Bar's captures folder if one is found, and any configured folders
- watches them and indexes each new image within 3 seconds
- retries half-written files, and removes deleted ones from the index
- reconciles on startup: catches files added, changed or deleted while Lakta wasn't running
- indexes only `.png`, `.jpg`, `.jpeg` and `.bmp`

**Blocked by:** 02

**Status:** ready-for-agent

- [ ] Engine tests use a fake file probe and a fake clock.
- [ ] A file that appears gets indexed.
- [ ] A half-written file is retried, then indexed.
- [ ] A file that keeps failing is marked failed after the retry limit, and retried on the next start.
- [ ] A deleted file disappears from search.
- [ ] Reconciliation catches files added and removed while Lakta was off.
- [ ] Non-image files are ignored.
- [ ] A change to file attributes only doesn't trigger a new OCR pass.
- [ ] Manual check: after a Win+Shift+S snip, `lakta search` finds it within 3 seconds.
