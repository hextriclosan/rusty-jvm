//! The natives of `sun.management.ThreadImpl`, and the counts of the threads in
//! `sun.management.VMManagementImpl`.

use crate::vm::error::Result;
use crate::vm::exception::pending_helpers::{
    set_pending_illegal_argument_exception, set_pending_null_pointer_exception,
};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::HeapValue;
use crate::vm::helper::{i64_to_vec, vec_to_i64};
use crate::vm::jni::java_thread::{JavaThread, TempRootsGuard};
use crate::vm::method_area::known_field::KnownField;
use crate::vm::os_thread::CpuTime;
use crate::vm::stack::slot::Slot;
use crate::vm::system_native::thread::stack_trace_of;
use crate::vm::threads::thread_status;
use crate::vm::{contention, monitor, safepoint, threads};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const THREADS: &str = "[Ljava/lang/Thread;";
const THREAD_INFOS: &str = "[Ljava/lang/management/ThreadInfo;";
const OBJECTS: &str = "[Ljava/lang/Object;";
const SYNCHRONIZER: &str = "java/util/concurrent/locks/AbstractOwnableSynchronizer";

static ID_OF_A_THREAD: KnownField = KnownField::new("java/lang/Thread", "tid");
static BLOCKER_OF_A_THREAD: KnownField = KnownField::new("java/lang/Thread", "parkBlocker");
static OWNER_OF_A_SYNCHRONIZER: KnownField = KnownField::new(SYNCHRONIZER, "exclusiveOwnerThread");

/// Whether the program wants the CPU time of the threads. It costs nothing until somebody asks.
static CPU_TIME_ENABLED: AtomicBool = AtomicBool::new(true);

/// The live threads in the order of their ids, by their `java.lang.Thread`, and what holds them.
fn live_threads() -> Result<(Vec<i32>, TempRootsGuard)> {
    // nothing from here to the roots lets the world stop
    let live = threads::live_threads();
    let guard = hold(&live);
    let mut by_id = Vec::with_capacity(live.len());
    for thread_ref in live {
        by_id.push((ID_OF_A_THREAD.long(thread_ref)?, thread_ref));
    }
    by_id.sort_unstable();
    let live = by_id.into_iter().map(|(_, thread_ref)| thread_ref);
    Ok((live.collect(), guard))
}

/// Holds the objects of `references` for as long as what it returns lives.
fn hold(references: &[i32]) -> TempRootsGuard {
    let not_null = references.iter().filter(|reference| **reference != 0);
    JavaThread::hold_temp_roots(not_null.map(|reference| Slot::Ref(*reference)))
}

/// The live thread of the id `id`, the calling one for 0.
fn thread_of_id(id: i64) -> Result<Option<i32>> {
    if id == 0 {
        return Ok(JavaThread::current_thread());
    }
    for thread_ref in threads::live_threads() {
        if ID_OF_A_THREAD.long(thread_ref)? == id {
            return Ok(Some(thread_ref));
        }
    }
    Ok(None)
}

/// The values of the `long[]` `array_ref`.
fn longs(array_ref: i32) -> Result<Vec<i64>> {
    let indexes = 0..HEAP.get_array_len(array_ref)?;
    let values = indexes.map(|index| Ok(vec_to_i64(&HEAP.get_array_value(array_ref, index)?)));
    values.collect()
}

/// `sun.management.VMManagementImpl.getTotalThreadCount()J`
pub(crate) fn get_total_thread_count(_this: i32) -> Result<i64> {
    Ok(threads::started_count() as i64)
}

/// `sun.management.VMManagementImpl.getLiveThreadCount()I`
pub(crate) fn get_live_thread_count(_this: i32) -> Result<i32> {
    Ok(threads::live_count() as i32)
}

/// `sun.management.VMManagementImpl.getPeakThreadCount()I`
pub(crate) fn get_peak_thread_count(_this: i32) -> Result<i32> {
    Ok(threads::peak_count() as i32)
}

/// `sun.management.VMManagementImpl.getDaemonThreadCount()I`
pub(crate) fn get_daemon_thread_count(_this: i32) -> Result<i32> {
    let mut count = 0;
    for thread_ref in threads::live_threads() {
        count += i32::from(threads::is_daemon(thread_ref)?);
    }
    Ok(count)
}

/// `sun.management.VMManagementImpl.isThreadContentionMonitoringEnabled()Z`
pub(crate) fn is_thread_contention_monitoring_enabled(_this: i32) -> Result<bool> {
    Ok(contention::is_timed())
}

/// `sun.management.VMManagementImpl.isThreadCpuTimeEnabled()Z`
pub(crate) fn is_thread_cpu_time_enabled(_this: i32) -> Result<bool> {
    Ok(CPU_TIME_ENABLED.load(Ordering::Relaxed))
}

/// `sun.management.ThreadImpl.getThreads()[Ljava/lang/Thread;` and
/// `java.lang.Thread.getThreads()[Ljava/lang/Thread;`
pub(crate) fn get_threads() -> Result<i32> {
    let (live, _held) = live_threads()?;
    Ok(HEAP.create_array_with_values(THREADS, &live))
}

/// `sun.management.ThreadImpl.resetPeakThreadCount0()V`
pub(crate) fn reset_peak_thread_count0() -> Result<()> {
    threads::reset_peak_count();
    Ok(())
}

/// `sun.management.ThreadImpl.setThreadContentionMonitoringEnabled0(Z)V`
pub(crate) fn set_thread_contention_monitoring_enabled0(enabled: bool) -> Result<()> {
    contention::set_timed(enabled);
    Ok(())
}

/// `sun.management.ThreadImpl.resetContentionTimes0(J)V`
///
/// Of the thread of the id `id`, or of all threads for 0.
pub(crate) fn reset_contention_times0(id: i64) -> Result<()> {
    let of = match id {
        0 => threads::live_threads(),
        id => thread_of_id(id)?.into_iter().collect(),
    };
    of.into_iter().for_each(threads::reset_contention_times);
    Ok(())
}

/// `sun.management.ThreadImpl.setThreadCpuTimeEnabled0(Z)V`
pub(crate) fn set_thread_cpu_time_enabled0(enabled: bool) -> Result<()> {
    CPU_TIME_ENABLED.store(enabled, Ordering::Relaxed);
    Ok(())
}

/// What `which` takes of the CPU time of the thread of the id `id`, in nanoseconds: -1 for one
/// that is not alive.
fn cpu_time(id: i64, which: fn(CpuTime) -> Duration) -> Result<i64> {
    let os_thread = thread_of_id(id)?.and_then(threads::os_thread_of);
    let time = os_thread.and_then(|os_thread| os_thread.cpu_time());
    Ok(time.map_or(-1, |time| which(time).as_nanos() as i64))
}

/// [`cpu_time`] of each thread of `ids_ref`, a `long[]`, into the `long[]` `times_ref`.
fn cpu_times(ids_ref: i32, times_ref: i32, which: fn(CpuTime) -> Duration) -> Result<()> {
    for (index, id) in longs(ids_ref)?.into_iter().enumerate() {
        let time = i64_to_vec(cpu_time(id, which)?);
        HEAP.set_array_value(times_ref, index as i32, time)?;
    }
    Ok(())
}

/// `sun.management.ThreadImpl.getThreadTotalCpuTime0(J)J`
pub(crate) fn get_thread_total_cpu_time0(id: i64) -> Result<i64> {
    cpu_time(id, |time| time.total)
}

/// `sun.management.ThreadImpl.getThreadTotalCpuTime1([J[J)V`
pub(crate) fn get_thread_total_cpu_time1(ids_ref: i32, times_ref: i32) -> Result<()> {
    cpu_times(ids_ref, times_ref, |time| time.total)
}

/// `sun.management.ThreadImpl.getThreadUserCpuTime0(J)J`
pub(crate) fn get_thread_user_cpu_time0(id: i64) -> Result<i64> {
    cpu_time(id, |time| time.user)
}

/// `sun.management.ThreadImpl.getThreadUserCpuTime1([J[J)V`
pub(crate) fn get_thread_user_cpu_time1(ids_ref: i32, times_ref: i32) -> Result<()> {
    cpu_times(ids_ref, times_ref, |time| time.user)
}

/// The lock a thread waits for, and the thread that owns it, both by reference and 0 for none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Lock {
    pub(crate) object_ref: i32,
    pub(crate) owner_ref: i32,
}

/// Whether the object `reference` refers to is a lock of `java.util.concurrent` that has one
/// owner.
fn is_synchronizer(reference: i32) -> bool {
    HEAP.inspect(reference, |object| match object {
        HeapValue::Object(instance) => instance.is_instance_of(SYNCHRONIZER),
        HeapValue::Arr(_) => false,
    })
    .unwrap_or(false)
}

/// The state of the thread `thread_ref`, and the lock it waits for, as `ThreadInfo` tells them: a
/// monitor, or what the thread gave to `LockSupport.park`.
pub(crate) fn state_and_lock(thread_ref: i32) -> Result<(i32, Lock)> {
    let status = threads::status_of(thread_ref)?;
    if let Some(awaited) = monitor::awaited_by(thread_ref) {
        let owner = monitor::owner_of(awaited.object_ref);
        if owner.is_none() && awaited.to_enter {
            // the monitor is free: the thread goes on
            return Ok((thread_status::RUNNABLE, Lock::default()));
        }
        let lock = Lock {
            object_ref: awaited.object_ref,
            owner_ref: owner.unwrap_or(0),
        };
        return Ok((status, lock));
    }
    if !matches!(
        status,
        thread_status::WAITING | thread_status::TIMED_WAITING
    ) {
        return Ok((status, Lock::default()));
    }
    let object_ref = BLOCKER_OF_A_THREAD.reference(thread_ref)?;
    let owner_ref = match is_synchronizer(object_ref) {
        true => OWNER_OF_A_SYNCHRONIZER.reference(object_ref)?,
        false => 0,
    };
    let lock = Lock {
        object_ref,
        owner_ref,
    };
    Ok((status, lock))
}

/// The locks of `java.util.concurrent` that have an owner, by the thread that owns them. It looks
/// at every object of the heap, as HotSpot does.
fn owned_synchronizers() -> Result<HashMap<i32, Vec<i32>>> {
    let mut owned: HashMap<i32, Vec<i32>> = HashMap::new();
    for reference in 1..HEAP.next_reference() {
        if is_synchronizer(reference) {
            let owner_ref = OWNER_OF_A_SYNCHRONIZER.reference(reference)?;
            if owner_ref != 0 {
                owned.entry(owner_ref).or_default().push(reference);
            }
        }
    }
    Ok(owned)
}

/// What a `ThreadInfo` has beside the state of the thread.
#[derive(Debug, Clone, Copy)]
struct Asked {
    /// How many frames of the stack: all of them for -1.
    max_depth: i32,
    /// The monitors the thread holds.
    monitors: bool,
}

/// The `ThreadInfo` of the thread `thread_ref`, which the caller holds, with the locks of
/// `synchronizers` as those it owns. 0 if the thread has ended.
fn thread_info(thread_ref: i32, asked: Asked, synchronizers: &[i32]) -> Result<i32> {
    let (state, lock) = state_and_lock(thread_ref)?;
    let _lock = hold(&[lock.object_ref, lock.owner_ref]);
    let Some(contention) = threads::contention_of(thread_ref) else {
        return Ok(0);
    };
    let millis = |time: Duration| match contention::is_timed() {
        true => time.as_millis() as i64,
        false => -1,
    };

    let (mut trace_ref, mut monitors_ref, mut depths_ref) = (0, 0, 0);
    if asked.max_depth != 0 {
        let max_depth = usize::try_from(asked.max_depth).unwrap_or(usize::MAX);
        let dumped = safepoint::dump_stack_with_monitors(thread_ref, max_depth);
        let Some((frames, monitors)) = dumped else {
            return Ok(0);
        };
        if asked.monitors {
            let held = held_monitors(&monitors, lock.object_ref);
            let (depths, monitors): (Vec<i32>, Vec<i32>) = held.into_iter().unzip();
            monitors_ref = HEAP.create_array_with_values(OBJECTS, &monitors);
            depths_ref = HEAP.create_array_with_values("[I", &depths);
        }
        trace_ref = stack_trace_of(&frames)?;
    }
    let synchronizers_ref = HEAP.create_array_with_values(OBJECTS, synchronizers);

    Executor::invoke_args_constructor(
        "java/lang/management/ThreadInfo",
        "<init>:(Ljava/lang/Thread;ILjava/lang/Object;Ljava/lang/Thread;JJJJ[Ljava/lang/StackTraceElement;[Ljava/lang/Object;[I[Ljava/lang/Object;)V",
        &[
            thread_ref.into(),
            state.into(),
            lock.object_ref.into(),
            lock.owner_ref.into(),
            (contention.blocked.count as i64).into(),
            millis(contention.blocked.time).into(),
            (contention.waited.count as i64).into(),
            millis(contention.waited.time).into(),
            trace_ref.into(),
            monitors_ref.into(),
            depths_ref.into(),
            synchronizers_ref.into(),
        ],
        None,
    )
}

/// The monitors of `monitors`, each with the depth of its frame, that a thread holds which waits
/// for `awaited_ref`. A frame that waits for a monitor has it noted already, or still, as the last
/// one: that is not among them.
fn held_monitors(monitors: &[(usize, i32)], awaited_ref: i32) -> Vec<(i32, i32)> {
    let mut held: Vec<(i32, i32)> = Vec::new();
    for &(depth, monitor) in monitors {
        let depth = depth as i32;
        let is_first_of_the_frame = held.last().is_none_or(|(last, _)| *last != depth);
        if !(is_first_of_the_frame && monitor == awaited_ref) {
            held.push((depth, monitor));
        }
    }
    held
}

/// `sun.management.ThreadImpl.getThreadInfo1([JI[Ljava/lang/management/ThreadInfo;)V`
///
/// Puts the `ThreadInfo` of each thread of `ids_ref` in `infos_ref`, and leaves it alone for a
/// thread that is not alive.
pub(crate) fn get_thread_info1(ids_ref: i32, max_depth: i32, infos_ref: i32) -> Result<()> {
    if ids_ref == 0 || infos_ref == 0 {
        return set_pending_null_pointer_exception();
    }
    if max_depth < -1 {
        return set_pending_illegal_argument_exception("Invalid maxDepth");
    }
    let asked = Asked {
        max_depth,
        monitors: false,
    };
    for (index, id) in longs(ids_ref)?.into_iter().enumerate() {
        if let Some(thread_ref) = thread_of_id(id)? {
            let _held = hold(&[thread_ref]);
            let info = thread_info(thread_ref, asked, &[])?;
            HEAP.set_array_value(infos_ref, index as i32, vec![info])?;
        }
    }
    Ok(())
}

/// `sun.management.ThreadImpl.dumpThreads0([JZZI)[Ljava/lang/management/ThreadInfo;`
///
/// The `ThreadInfo` of each thread of `ids_ref`, or of all threads for null.
pub(crate) fn dump_threads0(
    ids_ref: i32,
    monitors: bool,
    synchronizers: bool,
    max_depth: i32,
) -> Result<i32> {
    let (live, _held) = live_threads()?;
    let of: Vec<Option<i32>> = match ids_ref {
        0 => live.into_iter().map(Some).collect(),
        ids_ref => {
            let mut by_id = HashMap::new();
            for thread_ref in live {
                by_id.insert(ID_OF_A_THREAD.long(thread_ref)?, thread_ref);
            }
            let ids = longs(ids_ref)?.into_iter();
            ids.map(|id| by_id.get(&id).copied()).collect()
        }
    };
    let owned = match synchronizers {
        true => owned_synchronizers()?,
        false => HashMap::new(),
    };
    let all_owned: Vec<i32> = owned.values().flatten().copied().collect();
    let _owned = hold(&all_owned);

    let infos_ref = HEAP.create_array(THREAD_INFOS, of.len() as i32);
    let asked = Asked {
        max_depth,
        monitors,
    };
    for (index, thread_ref) in of.into_iter().enumerate() {
        if let Some(thread_ref) = thread_ref {
            let owned = owned.get(&thread_ref).map_or(&[][..], Vec::as_slice);
            let info = thread_info(thread_ref, asked, owned)?;
            HEAP.set_array_value(infos_ref, index as i32, vec![info])?;
        }
    }
    Ok(infos_ref)
}

/// The threads that wait for one another in a circle, where `waits_for` tells which thread owns
/// what a thread waits for. In the order of `threads`.
pub(crate) fn in_circles(threads: &[i32], waits_for: &HashMap<i32, i32>) -> Vec<i32> {
    let is_in_a_circle = |start: i32| {
        let mut seen = HashSet::new();
        let mut thread = start;
        while let Some(owner) = waits_for.get(&thread) {
            if *owner == start {
                return true;
            }
            // a circle that `start` waits for, and is not in
            if !seen.insert(*owner) {
                return false;
            }
            thread = *owner;
        }
        false
    };
    let threads = threads.iter().copied();
    threads.filter(|thread| is_in_a_circle(*thread)).collect()
}

/// The `Thread[]` of the threads that are in a deadlock, null for none. It goes by the monitors
/// that the threads are to enter, and with `synchronizers` by the locks of `java.util.concurrent`
/// too.
fn find_deadlocked(synchronizers: bool) -> Result<i32> {
    let (live, _held) = live_threads()?;
    let mut waits_for = HashMap::new();
    for &thread_ref in &live {
        let (state, lock) = state_and_lock(thread_ref)?;
        let counts =
            state == thread_status::BLOCKED || synchronizers && is_synchronizer(lock.object_ref);
        if counts && lock.owner_ref != 0 {
            waits_for.insert(thread_ref, lock.owner_ref);
        }
    }
    let deadlocked = in_circles(&live, &waits_for);
    Ok(match deadlocked.is_empty() {
        true => 0,
        false => HEAP.create_array_with_values(THREADS, &deadlocked),
    })
}

/// `sun.management.ThreadImpl.findMonitorDeadlockedThreads0()[Ljava/lang/Thread;`
pub(crate) fn find_monitor_deadlocked_threads0() -> Result<i32> {
    find_deadlocked(false)
}

/// `sun.management.ThreadImpl.findDeadlockedThreads0()[Ljava/lang/Thread;`
pub(crate) fn find_deadlocked_threads0() -> Result<i32> {
    find_deadlocked(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_find_the_threads_that_wait_for_one_another() {
        let threads = [1, 2, 3, 4, 5, 6];
        // 1 and 2 wait for each other, 3 for one of them, 4 for a thread that goes on
        let waits_for = HashMap::from([(1, 2), (2, 1), (3, 1), (4, 5)]);
        assert_eq!(in_circles(&threads, &waits_for), [1, 2]);
        // two circles
        let waits_for = HashMap::from([(1, 2), (2, 3), (3, 1), (5, 6), (6, 5), (4, 5)]);
        assert_eq!(in_circles(&threads, &waits_for), [1, 2, 3, 5, 6]);
        assert!(in_circles(&threads, &HashMap::new()).is_empty());
    }

    #[test]
    fn should_leave_out_the_monitor_that_a_thread_waits_for() {
        // the newest frame holds 7 and waits for 9, and its caller holds 9 twice
        let monitors = [(0, 9), (0, 7), (2, 9), (2, 9)];
        assert_eq!(held_monitors(&monitors, 9), [(0, 7)]);
        assert_eq!(
            held_monitors(&monitors, 0),
            [(0, 9), (0, 7), (2, 9), (2, 9)]
        );
        // the monitor is entered again below another one
        assert_eq!(held_monitors(&[(0, 7), (0, 9)], 9), [(0, 7), (0, 9)]);
    }
}
