# 03: Search quality

**What to build:** Search that handles real-world spelling, short words, dates and ranking:

- Full normalization in one place: the Arabic rules, Unicode case folding, removing Latin diacritics, and converting Arabic-Indic and Persian digits.
- A whole-word index for search terms shorter than 3 characters.
- Multiple search terms combined with AND.
- Date words in English, Modern Standard Arabic and Egyptian Arabic, from a table contributors can extend.
- Weighted ranking: tags, app and window title first, then file name, then OCR text. Ties go to the newest.
- A cap on the number of results, and snippets with match positions.
- The most recent screenshots when the query is empty.

**Blocked by:** 02

**Status:** ready-for-agent

- [ ] `ايصال` finds `إيصال`, `شاشه` finds `شاشة`, and words with or without diacritics match each other.
- [ ] `IP` matches the whole word only, not "ship" or "script".
- [ ] `٣٤٥` matches `345`.
- [ ] `valorant ace` returns only screenshots that match both words.
- [ ] `today`, `yesterday`, `this week`, `last week`, `this month`, `اليوم`, `امبارح`, `أمس`, `الأسبوع ده` and `الأسبوع اللي فات` filter by date, tested with a fake clock.
- [ ] Ranking puts a title or tag match above an OCR-only match, with newest first among equal matches.
- [ ] An empty query returns the most recent screenshots.
