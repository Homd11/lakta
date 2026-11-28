//! Picking a repeatable random sample of items, for benchmarks.

/// Returns up to `n` items chosen at random, the same choice for the same seed.
pub fn sample<T: Clone>(items: &[T], n: usize, seed: u64) -> Vec<T> {
    let mut rng = fastrand::Rng::with_seed(seed);
    let mut indices: Vec<usize> = (0..items.len()).collect();
    rng.shuffle(&mut indices);
    indices
        .into_iter()
        .take(n)
        .map(|index| items[index].clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returns_requested_number_of_distinct_items() {
        let items: Vec<u32> = (0..100).collect();

        let mut picked = sample(&items, 10, 7);
        picked.sort_unstable();
        picked.dedup();

        assert_eq!(picked.len(), 10);
    }

    #[test]
    fn returns_everything_when_asking_for_more_than_exists() {
        let items = vec![1, 2, 3];

        let mut picked = sample(&items, 50, 7);
        picked.sort_unstable();

        assert_eq!(picked, vec![1, 2, 3]);
    }

    #[test]
    fn same_seed_gives_same_sample() {
        let items: Vec<u32> = (0..1000).collect();

        assert_eq!(sample(&items, 20, 42), sample(&items, 20, 42));
    }

    #[test]
    fn different_seeds_give_different_samples() {
        let items: Vec<u32> = (0..1000).collect();

        assert_ne!(sample(&items, 20, 1), sample(&items, 20, 2));
    }
}
