//! Traitement parallèle simple qui conserve l'ordre des éléments.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

/// Lectures simultanées : profite des SSD sans trop disperser un disque dur.
pub const FILE_WORKERS: usize = 4;

/// Applique `work` à chaque élément depuis `workers` threads.
pub fn map<T: Sync, R: Send>(items: &[T], workers: usize, work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let workers = workers.min(items.len());
    if workers <= 1 {
        return items.iter().map(work).collect();
    }
    let next = AtomicUsize::new(0);
    let mut results: Vec<(usize, R)> = thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(index) else {
                            return done;
                        };
                        done.push((index, work(item)));
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    });
    results.sort_unstable_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, result)| result).collect()
}

#[cfg(test)]
mod tests {
    use super::map;

    #[test]
    fn ordre_conserve() {
        let items: Vec<u64> = (0..1000).collect();
        let expected: Vec<u64> = items.iter().map(|value| value * 2).collect();
        assert_eq!(map(&items, 6, |value| value * 2), expected);
        assert_eq!(map(&items, 1, |value| value * 2), expected);
        assert!(map(&[] as &[u8], 4, |value| *value).is_empty());
    }
}
