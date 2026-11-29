# 06b: Fixes from the first real-folder run

The author ran `lakta run` and `lakta search` on their real Screenshots folder (5,857 images, Egypt time zone). Two bugs showed up that generated tests couldn't catch.

**Blocked by:** 06

**Status:** ready-for-agent

## 1. Times are an hour off in summer (daylight saving time)

**What happens:**
- `lakta search` showed "Screenshot 2025-04-30 160900.png" as `2025-04-30 15:09`. Every summer screenshot was an hour early; winter ones were right.
- Egypt is UTC+2 in winter and UTC+3 in summer.
- The cause: every timestamp is converted with *today's* UTC offset (`Clock::utc_offset()`).
- Date words have the same flaw. Day boundaries for `today`, `yesterday`, weeks and months use today's offset, so a screenshot near midnight on a day with a different offset can land in the wrong day.

**Fix:**
- **The offset depends on the time.** The `Clock` port gains a way to get the UTC offset in effect at a given instant (Unix seconds), e.g. `utc_offset_at(unix_secs) -> i32`.
- **The real `WindowsClock`** answers it from the Windows time zone, including the year-specific daylight-saving rules, for example via `GetDynamicTimeZoneInformation` + `SystemTimeToTzSpecificLocalTimeEx`. Egypt's rules changed in 2023, so year-specific rules matter.
- **Date-word ranges:**
  - Compute "today" from the offset at *now*.
  - Compute each range boundary (a local midnight) using the offset in effect *at that boundary*. One refinement step is enough: guess with now's offset, then recompute with the offset at the guess.
- **CLI output:** `lakta search` shows each hit's local time using the offset at the hit's `captured_at`.

**Tests:**
- **Core,** with a fake clock that has daylight saving time, e.g. +3 between two instants and +2 otherwise:
  - a summer timestamp formats with +3 and a winter one with +2
  - `today`, `yesterday` and `last month` boundaries are correct when now and the boundary are on different sides of a daylight-saving change
- **Windows:**
  - `utc_offset_at(now)` equals `utc_offset()`
  - offsets for a date in January and in July are each within ±14 h and a multiple of 15 minutes
  - no assertion that they differ, because CI runners may be on UTC

## 2. English words match inside other words

**What happens:** searching `play` returned about 15 screenshots out of 48 whose only match was inside a word: "display", "Display", "displayed", "displaying". Trigram search matches anywhere inside a word. Arabic needs that (`فاتورة` inside `الفاتورة`, and words with `و`, `ب` or `لل` attached), but English doesn't.

**Fix:**
- **Latin-letter terms** must match at the *start of a word* in at least one searchable field (name, folder, body, app, title or tags, all normalized). A word starts at the beginning of the text or after a character that isn't a letter or digit. So `play` matches "PlayStation", "players" and "Playwright", but not "display".
- **Other terms keep matching anywhere,** for Arabic attached prefixes and partial numbers:
  - terms containing Arabic letters
  - terms with no letters, like digits
- **Filter before the 200-result cap.** Fetch the trigram candidates, filter them, then rank and take 200, so filtering never leaves fewer than 200 when more good ones exist.
- **Snippets and highlights** use the same rule, so a "display" line is never the snippet for `play`.
- **No schema change:** keep `SCHEMA_VERSION` at 5. The filter works on the normalized columns already stored in the FTS table.

**Tests:**
- `play` finds "PlayStation 5" and "players" but not "display".
- `فاتورة` still finds `الفاتورة`.
- `4512` still finds `INV4512`.
- A mixed query (`play` with a date word) still works.
- The snippet for `play` is the PlayStation line, not a "display" line in the same screenshot.

## Acceptance

- [ ] Summer and winter timestamps both show the correct local time.
- [ ] Date-word boundaries use the offset at each boundary.
- [ ] Latin terms match at a word start only; Arabic and digit terms still match anywhere.
- [ ] Filtering happens before the result cap.
- [ ] The controller checks against a copy of the author's real index: `play` returns no "display"-only results, and "Screenshot 2025-04-30 160900" shows 16:09.
