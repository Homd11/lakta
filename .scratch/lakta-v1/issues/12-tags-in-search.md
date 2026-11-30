# 12: Tags in search

**What to build:** Adding and removing tags on any screenshot from the search window. Tags are searchable and rank at the top, and each app gets tag suggestions based on the tags used most often with it.

**Blocked by:** 08

**Status:** done (2026-11-30)

- [x] A tag added from the search window makes the screenshot findable by that tag, ranked above OCR-only matches.
- [x] A removed tag no longer matches.
- [x] Suggestions for an app list its most-used tags.
- [x] Tags are normalized, so `Ace` and `ace` are the same tag.

Checked live in the real window on generated images:
- A tag added with Ctrl+T ranked its screenshot above an image whose text has the same word, and FALCON matched Falcon.
- Removing it by keyboard (Shift+Tab to its button, then Enter) made it stop matching.
- A renamed file kept its tag.

From this ticket on, the database holds user data. It's migrated in place, never dropped, and a database from a newer Lakta is refused.
