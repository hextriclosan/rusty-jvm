//! What the collections did so far, for whoever asks from outside: the beans of
//! `java.lang.management`, and the log, which numbers the collections.

use super::Collection;
use crate::vm::heap::heap::HEAP;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// All collections since the VM started.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct History {
    /// How many there were.
    pub(crate) count: u64,
    /// How long the world was stopped for all of them.
    pub(crate) time: Duration,
    /// The last one, if there was one.
    pub(crate) last: Option<LastCollection>,
}

/// The last collection, and when it ran.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LastCollection {
    /// Its number, the first one being 1.
    pub(crate) number: u64,
    pub(crate) started: Instant,
    pub(crate) ended: Instant,
    /// How many bytes the heap might hold before it.
    pub(crate) capacity_before: u64,
    pub(crate) found: Collection,
}

impl History {
    const NONE: History = History {
        count: 0,
        time: Duration::ZERO,
        last: None,
    };

    /// Adds a collection that found `found`.
    fn add(&mut self, started: Instant, ended: Instant, capacity_before: u64, found: Collection) {
        self.count += 1;
        self.time += ended - started;
        self.last = Some(LastCollection {
            number: self.count,
            started,
            ended,
            capacity_before,
            found,
        });
    }
}

static HISTORY: Mutex<History> = Mutex::new(History::NONE);

/// The most that the objects on the heap took of it, as far as somebody looked: when a collection
/// starts, and when somebody asks. In between the heap only grows.
static PEAK_USED: AtomicU64 = AtomicU64::new(0);

/// Records a collection that started at `started` and ends now. Returns how many there were
/// before it, and how long it took.
pub(super) fn record(
    started: Instant,
    capacity_before: u64,
    found: Collection,
) -> (u64, Duration) {
    let ended = Instant::now();
    PEAK_USED.fetch_max(found.used_before, Ordering::Relaxed);
    let mut history = HISTORY.lock();
    history.add(started, ended, capacity_before, found);
    (history.count - 1, ended - started)
}

/// The collections so far.
pub(crate) fn history() -> History {
    *HISTORY.lock()
}

/// The most that the objects on the heap ever took of it, in bytes, since the VM started or since
/// [`reset_peak_used`].
pub(crate) fn peak_used() -> u64 {
    let used = HEAP.used();
    PEAK_USED.fetch_max(used, Ordering::Relaxed).max(used)
}

/// Starts to look for the [`peak_used`] anew, from what the objects take now.
pub(crate) fn reset_peak_used() {
    PEAK_USED.store(HEAP.used(), Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_count_the_collections_and_keep_the_last_one() {
        let found = |used_before| Collection {
            live: 1,
            freed: 2,
            used_before,
            used: 10,
            capacity: 100,
            cleared: 0,
            soft_kept: 0,
        };
        let start = Instant::now();
        let after = |millis| start + Duration::from_millis(millis);

        let mut history = History::default();
        assert!(history.last.is_none());
        history.add(after(5), after(7), 80, found(70));
        history.add(after(20), after(25), 100, found(90));

        assert_eq!(history.count, 2);
        assert_eq!(history.time, Duration::from_millis(7));
        let last = history.last.unwrap();
        assert_eq!((last.number, last.capacity_before), (2, 100));
        assert_eq!((last.started, last.ended), (after(20), after(25)));
        assert_eq!(last.found, found(90));
    }
}
