//! The natives of the beans of the heap and of its collector: `sun.management.MemoryImpl`,
//! `MemoryPoolImpl`, `MemoryManagerImpl` and `GarbageCollectorImpl`, and
//! `com.sun.management.internal.GcInfoBuilder`.
//!
//! The heap is one pool, and one collector manages it. The machine code of the just-in-time
//! compiler is the other pool, with a manager of its own. A pool and its manager refer to each
//! other by the natives here, so there is one of each for as long as the VM runs, and they are
//! roots.

use super::runtime::millis_since_start;
use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::gc;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::heap_size::{initial_heap_size, max_heap_size};
use crate::vm::jit;
use std::sync::OnceLock;

/// The name of the pool of the heap, and that of the collector.
const POOL: &str = "Heap";
const COLLECTOR: &str = "Mark Sweep";

/// The names that HotSpot has for the pool of the machine code and for its manager.
const CODE_POOL: &str = "CodeCache";
const CODE_MANAGER: &str = "CodeCacheManager";

const MEMORY_USAGE: &str = "java/lang/management/MemoryUsage";
const POOLS: &str = "[Ljava/lang/management/MemoryPoolMXBean;";
const MANAGERS: &str = "[Ljava/lang/management/MemoryManagerMXBean;";

/// The beans, by their references.
#[derive(Debug, Clone, Copy)]
struct Beans {
    pool: i32,
    collector: i32,
    code_pool: i32,
    code_manager: i32,
}

static BEANS: OnceLock<Beans> = OnceLock::new();

/// The references of the beans, if somebody asked for them: roots of the collector.
pub(crate) fn roots() -> Vec<i32> {
    let beans = BEANS.get();
    beans.map_or_else(Vec::new, |beans| {
        vec![
            beans.pool,
            beans.collector,
            beans.code_pool,
            beans.code_manager,
        ]
    })
}

/// The beans, made when somebody first asks for them. Java makes them, so nothing is locked
/// meanwhile: of two threads that make them at once, one has its beans thrown away.
fn beans() -> Result<Beans> {
    if let Some(beans) = BEANS.get() {
        return Ok(*beans);
    }
    let pool = make_a_pool(POOL, true)?;
    let code_pool = make_a_pool(CODE_POOL, false)?;
    let code_manager = Executor::invoke_static_method(
        "sun/management/ManagementFactoryHelper",
        "createMemoryManager:(Ljava/lang/String;)Ljava/lang/management/MemoryManagerMXBean;",
        &[StringPoolHelper::get_string(CODE_MANAGER)?.into()],
    )?;
    // the class of `jdk.management`, whose beans have what `com.sun.management` tells too
    let collector = Executor::invoke_static_method(
        "com/sun/management/internal/GarbageCollectorExtImpl",
        "createGarbageCollector:(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/management/GarbageCollectorMXBean;",
        &[StringPoolHelper::get_string(COLLECTOR)?.into(), 0.into()],
    )?;
    let made = Beans {
        pool,
        collector: only(&collector)?,
        code_pool,
        code_manager: only(&code_manager)?,
    };
    Ok(*BEANS.get_or_init(|| made))
}

/// Makes the bean of the pool `name`, of the heap or of what is outside it. Its two thresholds are
/// not supported.
fn make_a_pool(name: &str, of_the_heap: bool) -> Result<i32> {
    const NOT_SUPPORTED: i64 = -1;
    let pool = Executor::invoke_static_method(
        "sun/management/ManagementFactoryHelper",
        "createMemoryPool:(Ljava/lang/String;ZJJ)Ljava/lang/management/MemoryPoolMXBean;",
        &[
            StringPoolHelper::get_string(name)?.into(),
            i32::from(of_the_heap).into(),
            NOT_SUPPORTED.into(),
            NOT_SUPPORTED.into(),
        ],
    )?;
    only(&pool)
}

/// Whether `pool` is the bean of the pool of the machine code.
fn is_of_the_code(pool: i32) -> bool {
    BEANS.get().is_some_and(|beans| beans.code_pool == pool)
}

/// The reference that a method returned.
fn only(returned: &[i32]) -> Result<i32> {
    let reference = returned.first().copied();
    reference.ok_or_else(|| Error::new_native("a method that makes a bean returned nothing"))
}

/// An array of the type `of` with the elements `references`.
fn array_of(of: &str, references: &[i32]) -> Result<i32> {
    Ok(HEAP.create_array_with_values(of, references))
}

/// What a `MemoryUsage` tells, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Usage {
    init: i64,
    used: i64,
    committed: i64,
    /// -1 if there is no limit.
    max: i64,
}

impl Usage {
    /// Of a heap that starts with `init` bytes, may never hold more than `max`, and has objects of
    /// `used` bytes where a collection comes at `capacity`. The heap can be past its capacity for a
    /// moment, which a `MemoryUsage` does not take.
    fn of_a_heap(init: u64, used: u64, capacity: u64, max: u64) -> Self {
        let committed = capacity.max(used);
        let as_long = |bytes| i64::try_from(bytes).unwrap_or(i64::MAX);
        Self {
            init: as_long(init),
            used: as_long(used),
            committed: as_long(committed),
            max: as_long(max.max(committed)),
        }
    }

    /// Of the heap of the VM, with `used` bytes of objects and room for `capacity`.
    fn with(used: u64, capacity: u64) -> Self {
        Self::of_a_heap(initial_heap_size(), used, capacity, max_heap_size())
    }

    /// Of the heap of the VM as it is.
    fn now() -> Self {
        Self::with(HEAP.used(), HEAP.capacity())
    }

    /// Of the machine code of the compiler, which starts with none and has no limit.
    fn of_the_code() -> Self {
        let code = jit::code_memory();
        Self {
            init: 0,
            used: code.used as i64,
            committed: code.taken as i64,
            max: -1,
        }
    }

    /// Makes the `MemoryUsage`.
    fn to_java(self) -> Result<i32> {
        let args = [self.init, self.used, self.committed, self.max].map(Into::into);
        Executor::invoke_args_constructor(MEMORY_USAGE, "<init>:(JJJJ)V", &args, None)
    }
}

/// `sun.management.MemoryImpl.getMemoryPools0()[Ljava/lang/management/MemoryPoolMXBean;`
pub(crate) fn get_memory_pools0() -> Result<i32> {
    let beans = beans()?;
    array_of(POOLS, &[beans.pool, beans.code_pool])
}

/// `sun.management.MemoryImpl.getMemoryManagers0()[Ljava/lang/management/MemoryManagerMXBean;`
pub(crate) fn get_memory_managers0() -> Result<i32> {
    let beans = beans()?;
    array_of(MANAGERS, &[beans.code_manager, beans.collector])
}

/// `sun.management.MemoryManagerImpl.getMemoryPools0()[Ljava/lang/management/MemoryPoolMXBean;`
pub(crate) fn pools_of_a_manager(this: i32) -> Result<i32> {
    let beans = beans()?;
    let pool = match this == beans.code_manager {
        true => beans.code_pool,
        false => beans.pool,
    };
    array_of(POOLS, &[pool])
}

/// `sun.management.MemoryPoolImpl.getMemoryManagers0()[Ljava/lang/management/MemoryManagerMXBean;`
pub(crate) fn managers_of_a_pool(this: i32) -> Result<i32> {
    let beans = beans()?;
    let manager = match this == beans.code_pool {
        true => beans.code_manager,
        false => beans.collector,
    };
    array_of(MANAGERS, &[manager])
}

/// `sun.management.MemoryImpl.getMemoryUsage0(Z)Ljava/lang/management/MemoryUsage;`
///
/// Of what it has outside the heap, the VM measures the machine code alone.
pub(crate) fn get_memory_usage0(_this: i32, heap: bool) -> Result<i32> {
    let usage = match heap {
        true => Usage::now(),
        false => Usage::of_the_code(),
    };
    usage.to_java()
}

/// `sun.management.MemoryImpl.setVerboseGC(Z)V`
///
/// Turns the log of `-Xlog:gc` on or off.
pub(crate) fn set_verbose_gc(_this: i32, verbose: bool) -> Result<()> {
    gc::set_logged(verbose);
    Ok(())
}

/// `sun.management.MemoryPoolImpl.getUsage0()Ljava/lang/management/MemoryUsage;`
pub(crate) fn get_usage0(this: i32) -> Result<i32> {
    let usage = match is_of_the_code(this) {
        true => Usage::of_the_code(),
        false => Usage::now(),
    };
    usage.to_java()
}

/// `sun.management.MemoryPoolImpl.getPeakUsage0()Ljava/lang/management/MemoryUsage;`
///
/// Machine code is never freed, so there was never more of it than now.
pub(crate) fn get_peak_usage0(this: i32) -> Result<i32> {
    let usage = match is_of_the_code(this) {
        true => Usage::of_the_code(),
        false => Usage::with(gc::peak_used(), HEAP.capacity()),
    };
    usage.to_java()
}

/// `sun.management.MemoryPoolImpl.resetPeakUsage0()V`
pub(crate) fn reset_peak_usage0(this: i32) -> Result<()> {
    if !is_of_the_code(this) {
        gc::reset_peak_used();
    }
    Ok(())
}

/// `sun.management.MemoryPoolImpl.getCollectionUsage0()Ljava/lang/management/MemoryUsage;`
///
/// What the last collection left, and nothing before the first one. `null` for the machine code,
/// which is not collected.
pub(crate) fn get_collection_usage0(this: i32) -> Result<i32> {
    if is_of_the_code(this) {
        return Ok(0);
    }
    let usage = match gc::history().last {
        Some(last) => Usage::with(last.found.used, last.found.capacity),
        None => Usage::with(0, 0),
    };
    usage.to_java()
}

/// `sun.management.GarbageCollectorImpl.getCollectionCount()J`
pub(crate) fn get_collection_count(_this: i32) -> Result<i64> {
    Ok(gc::history().count as i64)
}

/// `sun.management.GarbageCollectorImpl.getCollectionTime()J`
pub(crate) fn get_collection_time(_this: i32) -> Result<i64> {
    Ok(gc::history().time.as_millis() as i64)
}

/// `com.sun.management.internal.GarbageCollectorExtImpl.setNotificationEnabled(Lcom/sun/management/GarbageCollectorMXBean;Z)V`
///
/// The VM sends no notifications of its collections, whoever listens.
pub(crate) fn set_notification_enabled(_this: i32, _collector: i32, _enabled: bool) -> Result<()> {
    Ok(())
}

/// `com.sun.management.internal.GcInfoBuilder.getNumGcExtAttributes(Ljava/lang/management/GarbageCollectorMXBean;)I`
///
/// What a `GcInfo` has more than every collector tells: how many threads collect.
pub(crate) fn get_num_gc_ext_attributes(_this: i32, _collector: i32) -> Result<i32> {
    Ok(1)
}

/// `com.sun.management.internal.GcInfoBuilder.fillGcAttributeInfo(Ljava/lang/management/GarbageCollectorMXBean;I[Ljava/lang/String;[C[Ljava/lang/String;)V`
pub(crate) fn fill_gc_attribute_info(
    _this: i32,
    _collector: i32,
    _count: i32,
    names_ref: i32,
    types_ref: i32,
    descriptions_ref: i32,
) -> Result<()> {
    let name_ref = StringPoolHelper::get_string("GcThreadCount")?;
    let description_ref = StringPoolHelper::get_string("Number of GC threads")?;
    HEAP.set_array_value(names_ref, 0, vec![name_ref])?;
    HEAP.set_array_value(types_ref, 0, vec!['I' as i32])?;
    HEAP.set_array_value(descriptions_ref, 0, vec![description_ref])
}

/// `com.sun.management.internal.GcInfoBuilder.getLastGcInfo0(Ljava/lang/management/GarbageCollectorMXBean;I[Ljava/lang/Object;[C[Ljava/lang/management/MemoryUsage;[Ljava/lang/management/MemoryUsage;)Lcom/sun/management/GcInfo;`
///
/// `null` before the first collection. The two arrays have a place for each pool, in the order of
/// [`get_memory_pools0`]. A collection leaves the machine code as it is.
pub(crate) fn get_last_gc_info0(
    this: i32,
    _collector: i32,
    _count: i32,
    attributes_ref: i32,
    _types_ref: i32,
    before_ref: i32,
    after_ref: i32,
) -> Result<i32> {
    let Some(last) = gc::history().last else {
        return Ok(0);
    };
    let before = Usage::with(last.found.used_before, last.capacity_before);
    HEAP.set_array_value(before_ref, 0, vec![before.to_java()?])?;
    let after = Usage::with(last.found.used, last.found.capacity);
    HEAP.set_array_value(after_ref, 0, vec![after.to_java()?])?;
    let code = Usage::of_the_code().to_java()?;
    HEAP.set_array_value(before_ref, 1, vec![code])?;
    HEAP.set_array_value(after_ref, 1, vec![code])?;
    let threads = Executor::invoke_static_method(
        "java/lang/Integer",
        "valueOf:(I)Ljava/lang/Integer;",
        &[1.into()],
    )?;
    HEAP.set_array_value(attributes_ref, 0, threads)?;

    Executor::invoke_args_constructor(
        "com/sun/management/GcInfo",
        "<init>:(Lcom/sun/management/internal/GcInfoBuilder;JJJ[Ljava/lang/management/MemoryUsage;[Ljava/lang/management/MemoryUsage;[Ljava/lang/Object;)V",
        &[
            this.into(),
            (last.number as i64).into(),
            millis_since_start(last.started).into(),
            millis_since_start(last.ended).into(),
            before_ref.into(),
            after_ref.into(),
            attributes_ref.into(),
        ],
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_give_a_usage_that_java_takes() {
        let usage = |init, used, committed, max| Usage {
            init,
            used,
            committed,
            max,
        };
        assert_eq!(Usage::of_a_heap(8, 5, 10, 64), usage(8, 5, 10, 64));
        // past the capacity for a moment, and past the maximum
        assert_eq!(Usage::of_a_heap(8, 12, 10, 64), usage(8, 12, 12, 64));
        assert_eq!(Usage::of_a_heap(8, 70, 64, 64), usage(8, 70, 70, 70));
        // no limit at all
        let unlimited = Usage::of_a_heap(8, 5, 10, u64::MAX);
        assert_eq!(unlimited, usage(8, 5, 10, i64::MAX));
    }
}
