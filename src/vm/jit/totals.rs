//! What the compiler did since the VM started, for who asks the VM about itself: how long it
//! compiled, and how much memory the code takes.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// How long the compiler worked, in nanoseconds, with what it did not compile in the end.
static NANOS: AtomicU64 = AtomicU64::new(0);

/// The bytes of machine code of all methods.
static BYTES: AtomicU64 = AtomicU64::new(0);

/// The bytes of the pages that have code.
static TAKEN: AtomicU64 = AtomicU64::new(0);

/// The memory of the code of methods, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CodeMemory {
    /// What the code is.
    pub(crate) used: u64,
    /// What was taken for it: the whole pages that it is on.
    pub(crate) taken: u64,
}

/// Counts a compile that took `took` and made `bytes` of machine code, or 0 if it made none.
pub(super) fn count(took: Duration, bytes: usize) {
    NANOS.fetch_add(took.as_nanos() as u64, Ordering::Relaxed);
    BYTES.fetch_add(bytes as u64, Ordering::Relaxed);
}

/// Counts `bytes` of memory, whole pages, that got their first code.
#[cfg_attr(not(feature = "jit"), allow(dead_code))]
pub(super) fn count_memory(bytes: usize) {
    TAKEN.fetch_add(bytes as u64, Ordering::Relaxed);
}

/// How long the compiler worked since the VM started.
pub(crate) fn compile_time() -> Duration {
    Duration::from_nanos(NANOS.load(Ordering::Relaxed))
}

/// The memory of the code. It only grows: code is never freed.
pub(crate) fn code_memory() -> CodeMemory {
    // in this order: what was used then is in what is taken now
    let used = BYTES.load(Ordering::Relaxed);
    CodeMemory {
        used,
        taken: TAKEN.load(Ordering::Relaxed).max(used),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_count_each_compile() {
        // other tests of this process can compile at the same time: the totals only grow
        let (time, memory) = (compile_time(), code_memory());
        count(Duration::from_millis(3), 100);
        count(Duration::from_millis(2), 0);
        count_memory(4096);
        assert!(compile_time() >= time + Duration::from_millis(5));
        let now = code_memory();
        assert!(now.used >= memory.used + 100);
        assert!(now.taken >= memory.taken + 4096);
    }
}
