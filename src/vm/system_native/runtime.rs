use crate::vm::error::Result;
use crate::vm::heap::heap_size::max_heap_size;
use crate::vm::safepoint;

/// The maximum heap size as a Java `long`, a size past what one holds being no limit at all.
fn max_memory_bytes() -> i64 {
    i64::try_from(max_heap_size()).unwrap_or(i64::MAX)
}

/// `java.lang.Runtime.maxMemory()J`
pub(crate) fn max_memory(_this: i32) -> Result<i64> {
    Ok(max_memory_bytes())
}

/// `java.lang.Runtime.gc()V`
///
/// Stops the world, as a collection has to before anything else, and starts it again: there is no
/// collector yet to run in between, so nothing is taken off the heap. Every thread still stops and
/// puts its roots on file, which is the half of a collection the rest of the VM has to get right.
pub(crate) fn gc(_this: i32) -> Result<()> {
    drop(safepoint::stop_the_world());
    Ok(())
}

/// `java.lang.Runtime.availableProcessors()I`
pub(crate) fn available_processors(_this: i32) -> Result<i32> {
    let available_parallelism = std::thread::available_parallelism()?;
    Ok(available_parallelism.get() as i32)
}

/// `java.lang.Runtime.totalMemory()J`
pub(crate) fn total_memory(_this: i32) -> Result<i64> {
    // Not above maxMemory(), as callers rely on that
    Ok(max_memory_bytes()) // todo: implement me with GC
}

/// `java.lang.Runtime.freeMemory()J`
pub(crate) fn free_memory(_this: i32) -> Result<i64> {
    // Not above totalMemory(), as callers rely on that
    Ok(max_memory_bytes()) // todo: implement me with GC
}
