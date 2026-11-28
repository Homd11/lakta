//! Summaries of benchmark timings.

use std::time::Duration;

/// Average, median and 95th percentile of a set of timings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimingSummary {
    pub count: usize,
    pub mean: Duration,
    pub median: Duration,
    pub p95: Duration,
}

/// Summarizes timings, or `None` when there are none.
pub fn summarize(timings: &[Duration]) -> Option<TimingSummary> {
    if timings.is_empty() {
        return None;
    }
    let mut sorted = timings.to_vec();
    sorted.sort_unstable();
    let count = sorted.len();

    let total: Duration = sorted.iter().sum();
    let mean = total / count as u32;

    let middle = count / 2;
    let median = if count % 2 == 0 {
        (sorted[middle - 1] + sorted[middle]) / 2
    } else {
        sorted[middle]
    };

    // Nearest-rank percentile: the value at rank ceil(0.95 * n).
    let rank = (count * 95).div_ceil(100);
    let p95 = sorted[rank.saturating_sub(1)];

    Some(TimingSummary {
        count,
        mean,
        median,
        p95,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(values: &[u64]) -> Vec<Duration> {
        values.iter().map(|v| Duration::from_millis(*v)).collect()
    }

    #[test]
    fn no_timings_gives_no_summary() {
        assert_eq!(summarize(&[]), None);
    }

    #[test]
    fn summarizes_unsorted_timings() {
        let summary = summarize(&ms(&[30, 10, 20])).unwrap();

        assert_eq!(summary.count, 3);
        assert_eq!(summary.mean, Duration::from_millis(20));
        assert_eq!(summary.median, Duration::from_millis(20));
        assert_eq!(summary.p95, Duration::from_millis(30));
    }

    #[test]
    fn median_of_even_count_is_average_of_middle_two() {
        let summary = summarize(&ms(&[10, 20, 30, 40])).unwrap();

        assert_eq!(summary.median, Duration::from_millis(25));
    }

    #[test]
    fn p95_uses_nearest_rank() {
        // 1..=100 ms: the 95th value by nearest rank is 95 ms.
        let values: Vec<u64> = (1..=100).collect();
        let summary = summarize(&ms(&values)).unwrap();

        assert_eq!(summary.p95, Duration::from_millis(95));
    }
}
