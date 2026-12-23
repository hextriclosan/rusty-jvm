use crate::vm::error::Result;
use crate::vm::gc;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::heap_size::max_heap_size;

/// A size of the heap as a Java `long`, a size past what one holds being no limit at all.
fn as_long(bytes: u64) -> i64 {
    i64::try_from(bytes).unwrap_or(i64::MAX)
}

/// `java.lang.Runtime.maxMemory()J`
///
/// The most the heap may ever hold: `-Xmx`'s, or the default.
pub(crate) fn max_memory(_this: i32) -> Result<i64> {
    Ok(as_long(max_heap_size()))
}

/// `java.lang.Runtime.gc()V`
///
/// Collects the garbage. See [`gc`].
pub(crate) fn gc(_this: i32) -> Result<()> {
    gc::collect(gc::Cause::SystemGc)?;
    Ok(())
}

/// `java.lang.Runtime.availableProcessors()I`
pub(crate) fn available_processors(_this: i32) -> Result<i32> {
    let available_parallelism = std::thread::available_parallelism()?;
    Ok(available_parallelism.get() as i32)
}

/// `java.lang.Runtime.totalMemory()J`
///
/// The capacity of the heap: what it may hold before it is collected. The collector sets it
/// after every collection, never above `maxMemory()`.
pub(crate) fn total_memory(_this: i32) -> Result<i64> {
    Ok(as_long(HEAP.capacity()))
}

/// `java.lang.Runtime.freeMemory()J`
///
/// What is left of the capacity of the heap: nothing if the VM's own allocations have taken the
/// heap past it.
pub(crate) fn free_memory(_this: i32) -> Result<i64> {
    Ok(as_long(HEAP.capacity().saturating_sub(HEAP.used())))
}
