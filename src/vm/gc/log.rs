//! `-Xlog:gc`: a line on the standard output for every collection, as HotSpot's unified logging
//! writes it for a full collection under the `gc` tag:
//!
//! ```text
//! [0.137s][info][gc] GC(0) Pause Full (Allocation Failure) 15M->2M(16M) 3.731ms
//! ```
//!
//! The time since the VM started, the number of the collection, why it ran, what the objects on
//! the heap took before and take after it with the capacity of the heap in parentheses, and how
//! long the world was stopped for it.

use super::{Cause, Collection};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Whether the collections are logged.
static ENABLED: AtomicBool = AtomicBool::new(false);

/// When the VM started, as far as the log can tell: the time its lines count from.
static STARTED: OnceLock<Instant> = OnceLock::new();

/// Turns the log on if `jvm_options` ask for it, and starts its clock.
pub(super) fn init(jvm_options: &[String]) {
    STARTED.get_or_init(Instant::now);
    ENABLED.store(asked_for(jvm_options), Ordering::Relaxed);
}

/// For how long the VM runs, as far as the collector can tell.
pub(crate) fn since_the_start() -> Duration {
    STARTED.get().map(Instant::elapsed).unwrap_or_default()
}

/// Whether the collections are logged.
pub(crate) fn is_logged() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Turns the log on or off, as `MemoryMXBean.setVerbose` does.
pub(crate) fn set_logged(logged: bool) {
    ENABLED.store(logged, Ordering::Relaxed);
}

/// Whether one of `jvm_options` selects the `gc` tag for the log: `-Xlog:gc`, or `-Xlog:gc*`,
/// which adds the tags HotSpot logs along with it and there are none of here. Nothing else of
/// what `-Xlog` takes on HotSpot is read: no other tags, levels, outputs or decorations.
fn asked_for(jvm_options: &[String]) -> bool {
    jvm_options
        .iter()
        .any(|option| matches!(option.as_str(), "-Xlog:gc" | "-Xlog:gc*"))
}

/// Logs `collection`, the one with the number `number`, which ran for `cause` and stopped the
/// world for `pause`.
pub(super) fn collection(number: u64, cause: Cause, collection: &Collection, pause: Duration) {
    if !is_logged() {
        return;
    }
    let uptime = since_the_start();
    // a standard output that is gone is no reason to end the program
    let _ = writeln!(
        std::io::stdout(),
        "{}",
        line(uptime, number, cause, collection, pause)
    );
}

fn line(
    uptime: Duration,
    number: u64,
    cause: Cause,
    collection: &Collection,
    pause: Duration,
) -> String {
    const M: u64 = 1024 * 1024;
    format!(
        "[{:.3}s][info][gc] GC({number}) Pause Full ({cause}) {}M->{}M({}M) {:.3}ms",
        uptime.as_secs_f64(),
        collection.used_before / M,
        collection.used / M,
        collection.capacity / M,
        pause.as_secs_f64() * 1000.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_write_a_collection_as_hotspot_does() {
        let collection = Collection {
            live: 20_000,
            freed: 300_000,
            used_before: 15 * 1024 * 1024 + 900_000,
            used: 2 * 1024 * 1024 + 1,
            capacity: 16 * 1024 * 1024,
            cleared: 12,
            soft_kept: 3,
        };
        assert_eq!(
            line(
                Duration::from_micros(137_400),
                0,
                Cause::AllocationFailure,
                &collection,
                Duration::from_nanos(3_730_600),
            ),
            "[0.137s][info][gc] GC(0) Pause Full (Allocation Failure) 15M->2M(16M) 3.731ms"
        );
        assert_eq!(
            line(
                Duration::from_secs(75),
                12,
                Cause::SystemGc,
                &collection,
                Duration::from_micros(250),
            ),
            "[75.000s][info][gc] GC(12) Pause Full (System.gc()) 15M->2M(16M) 0.250ms"
        );
        assert_eq!(
            line(
                Duration::ZERO,
                1,
                Cause::Stress,
                &collection,
                Duration::ZERO
            ),
            "[0.000s][info][gc] GC(1) Pause Full (GCStressAtSafepoints) 15M->2M(16M) 0.000ms"
        );
    }

    #[test]
    fn should_log_only_when_the_gc_tag_is_selected() {
        let asked_for = |options: &[&str]| -> bool {
            let options: Vec<String> = options.iter().map(|option| option.to_string()).collect();
            super::asked_for(&options)
        };
        assert!(!asked_for(&[]));
        assert!(!asked_for(&["-Xmx64m", "-Xss1m"]));
        assert!(asked_for(&["-Xlog:gc"]));
        assert!(asked_for(&["-Xmx64m", "-Xlog:gc*"]));
        // not read: other tags, levels and outputs
        assert!(!asked_for(&["-Xlog"]));
        assert!(!asked_for(&["-Xlog:gc+heap"]));
        assert!(!asked_for(&["-Xlog:gc=debug"]));
        assert!(!asked_for(&["-Xlog:gc:file=gc.log"]));
        assert!(!asked_for(&["-Xlog:class+load"]));
    }
}
