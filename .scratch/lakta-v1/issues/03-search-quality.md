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

**Status:** done

- [x] `ايصال` finds `إيصال`, `شاشه` finds `شاشة`, and words with or without diacritics match each other.
- [x] `IP` matches the whole word only, not "ship" or "script". Checked with real OCR on generated screenshots.
- [x] `٣٤٥` matches `345`.
- [x] `valorant ace` returns only screenshots that match both words, including mixes of short and long terms (`ip address`).
- [x] `today`, `yesterday`, `this week`, `last week`, `this month`, `اليوم`, `امبارح`, `أمس`, `الأسبوع ده` and `الأسبوع اللي فات` filter by date, tested with a fake clock. They were also checked on the author's 10 real Arabic screenshots against their capture dates.
- [x] Ranking: tags, app and window title are weighted above the file name, which is above the OCR text. The file-name-over-OCR order is tested now; the title and tag columns exist and fill in with tickets 10 and 12. Newest first among equal matches.
- [x] An empty query returns the most recent screenshots.

## What was built

- **Normalization** (`normalize`):
  - Accents removed from Latin letters, both precomposed and typed as separate marks, using canonical decomposition. Marks stay on scripts that need them (Devanagari, …).
  - `ß` → `ss`, plus `ł`, `ø`, `đ`, `æ`, `œ`, `þ`, `ı`.
  - Arabic-Indic and Persian digits → `0–9`. Persian `ی`/`ک` → `ي`/`ك`.
  - Hamza and maddah typed as separate marks behave like the precomposed letters.
  - `normalize_with_map` keeps a map back to the original characters, for highlighting.
- **Query parsing** (`query::parse`): normalized terms are split into long (3+ characters, trigram index) and short (whole-word index), and duplicates are dropped. Date phrases are matched longest first.
- **Date words:**
  - English: today, yesterday, this/last week, this/last month.
  - Modern Standard Arabic: اليوم, أمس, البارحة, هذا الأسبوع, الأسبوع الماضي/السابق/الحالي, هذا الشهر, الشهر الماضي/السابق/الحالي.
  - Egyptian Arabic: النهارده, امبارح, الأسبوع ده/دا, الأسبوع اللي فات, الشهر ده, الشهر اللي فات.
  - Ranges are computed in the user's local days.
- **Engine:**
  - Each screenshot now stores `captured_at`. The CLI uses the file's modified time.
  - A `Clock` port supplies now and the local UTC offset; `WindowsClock` reads the Windows time zone, including daylight saving.
  - A second FTS5 table (unicode61 tokenizer) serves short terms.
  - Results are ranked with `bm25`, column weights name 4, folder 1, body 1, app 5, title 4, tags 8, then newest first. They're capped at 200.
  - Each hit carries its snippet, highlight ranges in the original text and `captured_at`.
- **Schema versioning:** `user_version` 2. An older index is dropped and rebuilt, since it's a cache that re-indexing restores. Once tags exist (ticket 12), schema changes must migrate instead.
- **CLI:** `lakta search` prints each hit's local capture time.

## Decisions

- **"This week" means the last 7 days including today, and "last week" the 7 days before that.** Weeks start on Saturday, Sunday or Monday depending on the country. A rolling week behaves the same everywhere.
- **"Last month"** was added alongside "this month" at no extra cost.
- **Date words always act as filters.** Searching for the literal word "today" inside screenshots isn't possible for now. Quoting could allow it later.

## Known limitations (found while verifying)

- **Windows' Arabic OCR can't read Arabic-Indic digits.** A probe with generated images at 32–64 px read `٤٥١٢` as `-tOli`, `F(f0` or `tolf`, and `٢٥` as `ro`. Western digits read perfectly in both engines. So typing `٤٥١٢` finds screenshots showing `4512`, but screenshots showing Arabic-Indic numbers can't be found by them. This belongs in the README. A rule that "Arabic-Indic digits beat a Latin misreading" was tried and removed, because the probe showed the misreading comes from the Arabic engine itself.
- **`ال` attached to an English word** (`الـPolicy`) is read as `PolicyJl` by both engines. A search for `Policy` still finds it.
