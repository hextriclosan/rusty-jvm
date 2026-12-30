//! How often a thread was blocked and how often it waited, and for how long: what `ThreadInfo`
//! tells of it. The time is measured only while a program asks for that
//! (`ThreadMXBean.setThreadContentionMonitoringEnabled`).

use crate::vm::threads::thread_status;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Whether the time is measured.
static TIMED: AtomicBool = AtomicBool::new(false);

/// Whether the time is measured.
pub(crate) fn is_timed() -> bool {
    TIMED.load(Ordering::Relaxed)
}

/// Has the time measured from now on, or not anymore.
pub(crate) fn set_timed(timed: bool) {
    TIMED.store(timed, Ordering::Relaxed);
}

/// How often something was so, and for how long as far as that was measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Times {
    pub(crate) count: u64,
    pub(crate) time: Duration,
}

/// What a thread could not go on for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Halt {
    /// The monitor of an object.
    Blocked,
    /// A notification, an unpark, or the end of a sleep.
    Waited,
}

/// The halts of one thread since it started.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Contention {
    pub(crate) blocked: Times,
    pub(crate) waited: Times,
    /// The halt the thread is in, and since when, if that is measured.
    now: Option<(Halt, Instant)>,
}

impl Contention {
    /// The thread gets the state `status`, a [`thread_status`], at `at`. `timed` tells whether
    /// the time is measured.
    pub(crate) fn enter(&mut self, status: i32, at: Instant, timed: bool) {
        if let Some((halt, since)) = self.now.take() {
            self.times(halt).time += at.saturating_duration_since(since);
        }
        let halt = match status {
            thread_status::BLOCKED => Halt::Blocked,
            thread_status::WAITING | thread_status::TIMED_WAITING => Halt::Waited,
            _ => return,
        };
        self.times(halt).count += 1;
        self.now = timed.then_some((halt, at));
    }

    /// The same with the time of the halt the thread is in up to `at` counted in.
    pub(crate) fn up_to(mut self, at: Instant) -> Self {
        if let Some((halt, since)) = self.now.take() {
            self.times(halt).time += at.saturating_duration_since(since);
        }
        self
    }

    /// Forgets the times, and not how often it was.
    pub(crate) fn reset_times(&mut self) {
        self.blocked.time = Duration::ZERO;
        self.waited.time = Duration::ZERO;
        self.now = None;
    }

    fn times(&mut self, halt: Halt) -> &mut Times {
        match halt {
            Halt::Blocked => &mut self.blocked,
            Halt::Waited => &mut self.waited,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn times(count: u64, millis: u64) -> Times {
        Times {
            count,
            time: Duration::from_millis(millis),
        }
    }

    #[test]
    fn should_count_the_halts_of_a_thread_and_measure_them() {
        let start = Instant::now();
        let after = |millis| start + Duration::from_millis(millis);
        let mut contention = Contention::default();

        // it waits, is notified and has to get the monitor again
        contention.enter(thread_status::WAITING, after(0), true);
        contention.enter(thread_status::BLOCKED, after(10), true);
        contention.enter(thread_status::RUNNABLE, after(13), true);
        assert_eq!(contention.waited, times(1, 10));
        assert_eq!(contention.blocked, times(1, 3));

        // the halt it is in counts too, for whoever asks
        contention.enter(thread_status::TIMED_WAITING, after(20), true);
        assert_eq!(contention.waited, times(2, 10));
        assert_eq!(contention.up_to(after(25)).waited, times(2, 15));

        contention.reset_times();
        contention.enter(thread_status::RUNNABLE, after(30), true);
        assert_eq!(contention.waited, times(2, 0));
        assert_eq!(contention.blocked, times(1, 0));
    }

    #[test]
    fn should_count_and_not_measure_when_nobody_asks_for_the_time() {
        let start = Instant::now();
        let later = start + Duration::from_millis(5);
        let mut contention = Contention::default();
        contention.enter(thread_status::BLOCKED, start, false);
        contention.enter(thread_status::RUNNABLE, later, false);
        assert_eq!(contention.blocked, times(1, 0));
        assert_eq!(contention.waited, times(0, 0));
    }
}
