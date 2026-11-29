//! Turning what the user typed into search terms and a date filter.
//!
//! Date words (English, Modern Standard Arabic, Egyptian Arabic) become a
//! date range instead of search terms. Contributors: add date words for
//! other languages to `DATE_WORDS`.

use crate::normalize::normalize;

/// Trigram search can't match terms shorter than this; shorter ones go to
/// the whole-word index.
pub const MIN_TRIGRAM_CHARS: usize = 3;

/// A time range in Unix seconds: `start` inclusive, `end` exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateRange {
    pub start: i64,
    pub end: i64,
}

/// A parsed query.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Query {
    /// Normalized terms of 3+ characters, matched anywhere (trigrams).
    pub long_terms: Vec<String>,
    /// Normalized terms of 1–2 characters, matched as whole words.
    pub short_terms: Vec<String>,
    pub range: Option<DateRange>,
}

impl Query {
    /// No terms and no date filter: show recent screenshots.
    pub fn is_empty(&self) -> bool {
        self.long_terms.is_empty() && self.short_terms.is_empty() && self.range.is_none()
    }
}

/// A relative date span a date word stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Span {
    Today,
    Yesterday,
    /// The last 7 days including today: weeks start on different days in
    /// different countries, so this avoids picking one.
    ThisWeek,
    /// The 7 days before `ThisWeek`.
    LastWeek,
    ThisMonth,
    LastMonth,
}

/// Date words and phrases, written naturally; they're normalized when
/// compared, so spelling variants (أ/ا, ة/ه) are covered automatically.
const DATE_WORDS: &[(&str, Span)] = &[
    ("today", Span::Today),
    ("اليوم", Span::Today),
    ("النهارده", Span::Today),
    ("انهارده", Span::Today),
    ("yesterday", Span::Yesterday),
    ("امبارح", Span::Yesterday),
    ("أمس", Span::Yesterday),
    ("البارحة", Span::Yesterday),
    ("this week", Span::ThisWeek),
    ("الأسبوع ده", Span::ThisWeek),
    ("الأسبوع دا", Span::ThisWeek),
    ("هذا الأسبوع", Span::ThisWeek),
    ("الأسبوع الحالي", Span::ThisWeek),
    ("last week", Span::LastWeek),
    ("الأسبوع اللي فات", Span::LastWeek),
    ("الأسبوع الماضي", Span::LastWeek),
    ("الأسبوع السابق", Span::LastWeek),
    ("this month", Span::ThisMonth),
    ("الشهر ده", Span::ThisMonth),
    ("هذا الشهر", Span::ThisMonth),
    ("الشهر الحالي", Span::ThisMonth),
    ("last month", Span::LastMonth),
    ("الشهر اللي فات", Span::LastMonth),
    ("الشهر الماضي", Span::LastMonth),
    ("الشهر السابق", Span::LastMonth),
];

const DAY: i64 = 86_400;

/// Parses `text` typed at `now` (Unix seconds) by a user whose local time is
/// `offset_at(t)` seconds ahead of UTC at Unix second `t`.
pub fn parse(text: &str, now: i64, offset_at: impl Fn(i64) -> i32) -> Query {
    let normalized = normalize(text);
    let tokens: Vec<&str> = normalized.split_whitespace().collect();

    // Longest phrases first, so "last week" wins over a shorter match.
    let mut phrases: Vec<(Vec<String>, Span)> = DATE_WORDS
        .iter()
        .map(|(phrase, span)| {
            let words = normalize(phrase)
                .split_whitespace()
                .map(str::to_owned)
                .collect();
            (words, *span)
        })
        .collect();
    phrases.sort_by_key(|(words, _)| std::cmp::Reverse(words.len()));

    let mut query = Query::default();
    let mut index = 0;
    while index < tokens.len() {
        let matched = phrases.iter().find(|(words, _)| {
            tokens.len() - index >= words.len()
                && words
                    .iter()
                    .zip(&tokens[index..])
                    .all(|(word, token)| word == token)
        });
        if let Some((words, span)) = matched {
            if query.range.is_none() {
                query.range = Some(span_range(*span, now, &offset_at));
            }
            index += words.len();
            continue;
        }

        let term = tokens[index].to_owned();
        let terms = if term.chars().count() >= MIN_TRIGRAM_CHARS {
            &mut query.long_terms
        } else {
            &mut query.short_terms
        };
        if !terms.contains(&term) {
            terms.push(term);
        }
        index += 1;
    }
    query
}

/// The Unix-second range for `span`, in the user's local days.
fn span_range(span: Span, now: i64, offset_at: &impl Fn(i64) -> i32) -> DateRange {
    let offset = i64::from(offset_at(now));
    let today = (now + offset).div_euclid(DAY);
    let (year, month, _) = civil_from_days(today);
    let first_of_month = days_from_civil(year, month, 1);
    let (start_day, end_day) = match span {
        Span::Today => (today, today + 1),
        Span::Yesterday => (today - 1, today),
        Span::ThisWeek => (today - 6, today + 1),
        Span::LastWeek => (today - 13, today - 6),
        Span::ThisMonth => (first_of_month, today + 1),
        Span::LastMonth => {
            let (previous_year, previous_month) = if month == 1 {
                (year - 1, 12)
            } else {
                (year, month - 1)
            };
            (
                days_from_civil(previous_year, previous_month, 1),
                first_of_month,
            )
        }
    };
    DateRange {
        start: local_midnight(start_day, offset_at, offset),
        end: local_midnight(end_day, offset_at, offset),
    }
}

/// The Unix second at which local day `day` begins. The offset can differ
/// from the offset at `now` when a clock change lies between, so guess with
/// `guess_offset` and correct once with the offset in effect at the guess.
fn local_midnight(day: i64, offset_at: &impl Fn(i64) -> i32, guess_offset: i64) -> i64 {
    let guess = day * DAY - guess_offset;
    day * DAY - i64::from(offset_at(guess))
}

/// Days since 1970-01-01 for a calendar date (proleptic Gregorian).
///
/// Howard Hinnant's `days_from_civil` algorithm.
pub fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let (month, day) = (i64::from(month), i64::from(day));
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The calendar date for days since 1970-01-01 (proleptic Gregorian).
///
/// Howard Hinnant's `civil_from_days` algorithm.
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    // Both are small and positive by construction.
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cairo in winter: UTC+2.
    const OFFSET: i32 = 2 * 3600;

    fn fixed(_: i64) -> i32 {
        OFFSET
    }

    /// Unix seconds for UTC date and time.
    fn utc(year: i64, month: u32, day: u32, hour: i64) -> i64 {
        days_from_civil(year, month, day) * 86_400 + hour * 3600
    }

    /// Cairo with summer time: UTC+3 from 2026-04-24 00:00 local until
    /// 2026-10-30 00:00 local, UTC+2 otherwise.
    fn summer_time(t: i64) -> i32 {
        if (utc(2026, 4, 23, 22)..utc(2026, 10, 29, 21)).contains(&t) {
            3 * 3600
        } else {
            2 * 3600
        }
    }

    #[test]
    fn a_day_that_starts_before_a_clock_change_uses_the_old_offset() {
        // Now is 10:00 local (+3) on the first summer day, which began at
        // local midnight in winter time.
        let now = utc(2026, 4, 24, 7);

        let today = parse("today", now, summer_time).range;
        let yesterday = parse("yesterday", now, summer_time).range;

        assert_eq!(today, range(utc(2026, 4, 23, 22), utc(2026, 4, 24, 21)));
        assert_eq!(yesterday, range(utc(2026, 4, 22, 22), utc(2026, 4, 23, 22)));
    }

    #[test]
    fn last_month_spans_clock_changes_at_each_end() {
        // In May, last month (April) starts in winter time, ends in summer.
        assert_eq!(
            parse("last month", utc(2026, 5, 10, 9), summer_time).range,
            range(utc(2026, 3, 31, 22), utc(2026, 4, 30, 21))
        );
        // In November, last month (October) starts in summer, ends in winter.
        assert_eq!(
            parse("last month", utc(2026, 11, 5, 9), summer_time).range,
            range(utc(2026, 9, 30, 21), utc(2026, 10, 31, 22))
        );
    }

    /// Unix seconds for a local date and time at OFFSET.
    fn local(year: i64, month: u32, day: u32, hour: i64) -> i64 {
        days_from_civil(year, month, day) * 86_400 + hour * 3600 - i64::from(OFFSET)
    }

    /// 2026-11-28 15:00 local.
    fn now() -> i64 {
        local(2026, 11, 28, 15)
    }

    fn range(start: i64, end: i64) -> Option<DateRange> {
        Some(DateRange { start, end })
    }

    #[test]
    fn converts_dates_to_days_and_back() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 1, 1), 10_957);
        assert_eq!(days_from_civil(2024, 2, 29), 19_782);
        for days in [-1, 0, 59, 10_957, 19_782, 20_420] {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), days, "{y}-{m}-{d}");
        }
    }

    #[test]
    fn splits_terms_into_long_and_short() {
        let query = parse("Invoice IP 4512 ok", now(), fixed);

        assert_eq!(query.long_terms, vec!["invoice", "4512"]);
        assert_eq!(query.short_terms, vec!["ip", "ok"]);
        assert_eq!(query.range, None);
    }

    #[test]
    fn normalizes_terms() {
        let query = parse("إيصال ٣٤٥", now(), fixed);

        assert_eq!(query.long_terms, vec!["ايصال", "345"]);
    }

    #[test]
    fn repeated_terms_are_kept_once() {
        assert_eq!(
            parse("error ERROR", now(), fixed).long_terms,
            vec!["error"]
        );
    }

    #[test]
    fn today_is_since_local_midnight() {
        let today = range(local(2026, 11, 28, 0), local(2026, 11, 29, 0));

        for word in ["today", "Today", "اليوم", "النهارده", "النهاردة"] {
            let query = parse(word, now(), fixed);
            assert_eq!(query.range, today, "{word}");
            assert!(
                query.long_terms.is_empty() && query.short_terms.is_empty(),
                "{word}"
            );
        }
    }

    #[test]
    fn yesterday_is_the_previous_local_day() {
        let yesterday = range(local(2026, 11, 27, 0), local(2026, 11, 28, 0));

        for word in ["yesterday", "امبارح", "أمس", "امس"] {
            assert_eq!(parse(word, now(), fixed).range, yesterday, "{word}");
        }
    }

    #[test]
    fn this_week_is_the_last_seven_days() {
        let this_week = range(local(2026, 11, 22, 0), local(2026, 11, 29, 0));

        for phrase in ["this week", "الأسبوع ده", "الاسبوع ده", "هذا الأسبوع"]
        {
            assert_eq!(parse(phrase, now(), fixed).range, this_week, "{phrase}");
        }
    }

    #[test]
    fn last_week_is_the_seven_days_before() {
        let last_week = range(local(2026, 11, 15, 0), local(2026, 11, 22, 0));

        for phrase in ["last week", "الأسبوع اللي فات", "الأسبوع الماضي"]
        {
            assert_eq!(parse(phrase, now(), fixed).range, last_week, "{phrase}");
        }
    }

    #[test]
    fn this_month_starts_on_the_first() {
        let this_month = range(local(2026, 11, 1, 0), local(2026, 11, 29, 0));

        for phrase in ["this month", "الشهر ده", "هذا الشهر"] {
            assert_eq!(parse(phrase, now(), fixed).range, this_month, "{phrase}");
        }
    }

    #[test]
    fn last_month_in_january_is_december() {
        let january = local(2027, 1, 10, 9);

        assert_eq!(
            parse("last month", january, fixed).range,
            range(local(2026, 12, 1, 0), local(2027, 1, 1, 0))
        );
        assert_eq!(
            parse("الشهر اللي فات", january, fixed).range,
            range(local(2026, 12, 1, 0), local(2027, 1, 1, 0))
        );
    }

    #[test]
    fn date_words_combine_with_search_terms() {
        let query = parse("invoice امبارح IP", now(), fixed);

        assert_eq!(query.long_terms, vec!["invoice"]);
        assert_eq!(query.short_terms, vec!["ip"]);
        assert_eq!(
            query.range,
            range(local(2026, 11, 27, 0), local(2026, 11, 28, 0))
        );
    }

    #[test]
    fn a_word_that_only_starts_a_phrase_stays_a_term() {
        // "last" alone is not a date; "week" alone is not either.
        let query = parse("last error week", now(), fixed);

        assert_eq!(query.long_terms, vec!["last", "error", "week"]);
        assert_eq!(query.range, None);
    }

    #[test]
    fn an_empty_query_is_empty() {
        assert!(parse("   ", now(), fixed).is_empty());
        assert!(!parse("today", now(), fixed).is_empty());
    }
}
