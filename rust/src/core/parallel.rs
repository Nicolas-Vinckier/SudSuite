//! Traitement parallèle simple qui conserve l'ordre des éléments.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use super::interrupt::checkpoint;

/// Lectures simultanées : profite des SSD sans trop disperser un disque dur.
pub const FILE_WORKERS: usize = 4;

/// Répartit `limit` threads entre `files` fichiers et les pages de chacun.
pub fn split(files: usize, limit: usize) -> (usize, usize) {
    let outer = files.min(limit).max(1);
    (outer, limit.div_ceil(outer))
}

/// Applique `work` à chaque élément depuis `workers` threads.
pub fn map<T: Sync, R: Send>(items: &[T], workers: usize, work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    map_with(items, workers, || (), |(), item| work(item))
}

/// Comme `map`, avec un état propre à chaque thread (un fichier ouvert, par exemple).
pub fn map_with<T: Sync, S, R: Send>(
    items: &[T],
    workers: usize,
    state: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, &T) -> R + Sync,
) -> Vec<R> {
    let workers = workers.min(items.len());
    let work = |state: &mut S, item: &T| {
        checkpoint();
        work(state, item)
    };
    if workers <= 1 {
        let mut state = state();
        return items.iter().map(|item| work(&mut state, item)).collect();
    }
    let next = AtomicUsize::new(0);
    let mut results: Vec<(usize, R)> = thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    let mut state = state();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(index) else {
                            return done;
                        };
                        done.push((index, work(&mut state, item)));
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
