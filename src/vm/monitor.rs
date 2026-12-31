//! Per-object monitors: the runtime behind `synchronized`, `Object.wait/notify/notifyAll`, and
//! `Thread.holdsLock`.
//!
//! Every Java object can act as a monitor. We inflate one lazily on first use and key it by the
//! object's heap reference in [`MONITORS`] (objects never move, so the `i32` key is stable, and
//! the monitor of an object that is collected goes with it). A monitor is a **reentrant** lock
//! (owner OS-thread + recursion count) plus a condition queue for `wait`/`notify`. One OS thread
//! == one Java platform thread, so the OS `ThreadId` identifies the owning Java thread.
//!
//! `wait`/`notify` use a single `Condvar` shared by the entry set (threads blocked acquiring) and
//! the wait set (threads in `Object.wait`): notifications are counted in `to_wake`, and every waiter
//! re-checks its condition on wake, so a broadcast that also disturbs the entry set is merely
//! inefficient, never incorrect. Spurious wakeups are permitted by the `Object.wait` contract.
//!
//! A thread that waits here, to enter a monitor or in `Object.wait`, waits with [`safepoint::wait`]:
//! it may wait for as long as another thread runs Java, which must not keep the world from
//! stopping. The lock on a monitor's state itself is only ever held for a moment, and never across
//! such a wait, so it is taken as it is.

use crate::vm::commons::tables::DashMap;
use crate::vm::error::Result;
use crate::vm::exception::pending_helpers::{
    set_pending_illegal_monitor_state_exception, set_pending_interrupted_exception,
};
use crate::vm::heap::heap::HEAP;
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::safepoint;
use crate::vm::threads::{self, thread_status};
use parking_lot::{Condvar, Mutex};
use std::sync::{Arc, LazyLock};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

struct MonitorState {
    /// Owning OS thread, or `None` when the monitor is free.
    owner: Option<ThreadId>,
    /// Reentrant acquisition count for `owner`.
    count: u32,
    /// Number of threads currently in `Object.wait` on this monitor.
    waiters: u32,
    /// Outstanding wake tokens produced by `notify`/`notifyAll` and consumed by waiters.
    to_wake: u32,
}

struct ObjectMonitor {
    state: Mutex<MonitorState>,
    cv: Condvar,
}

static MONITORS: LazyLock<DashMap<i32, Arc<ObjectMonitor>>> = LazyLock::new(DashMap::default);

/// The monitor each currently-waiting thread (by `java.lang.Thread` ref) is blocked on, so
/// [`interrupt_waiter`] can wake exactly that thread's `Object.wait`.
static WAIT_TARGETS: LazyLock<DashMap<i32, Arc<ObjectMonitor>>> = LazyLock::new(DashMap::default);

/// The object whose monitor a thread cannot go on without.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Awaited {
    pub(crate) object_ref: i32,
    /// Whether the thread is to enter the monitor, for the first time or after a notification. If
    /// not, it waits for the notification.
    pub(crate) to_enter: bool,
}

/// What each thread that is blocked or in `Object.wait` waits for, by its `java.lang.Thread`. It
/// is only for whoever asks what the threads do: `ThreadInfo`, and the search for a deadlock. The
/// frames of the thread hold the object.
static AWAITED: LazyLock<DashMap<i32, Awaited>> = LazyLock::new(DashMap::default);

/// Notes that the calling thread goes on without `object_ref` no more.
fn await_object(object_ref: i32, to_enter: bool) {
    if let Some(thread_ref) = JavaThread::current_thread() {
        let awaited = Awaited {
            object_ref,
            to_enter,
        };
        AWAITED.insert(thread_ref, awaited);
    }
}

/// Notes that the calling thread waits for no object anymore.
fn await_nothing() {
    if let Some(thread_ref) = JavaThread::current_thread() {
        AWAITED.remove(&thread_ref);
    }
}

/// What the thread `thread_ref` is the `java.lang.Thread` of waits for, if it does.
pub(crate) fn awaited_by(thread_ref: i32) -> Option<Awaited> {
    AWAITED.get(&thread_ref).map(|awaited| *awaited)
}

/// The `java.lang.Thread` of the thread that owns the monitor of `object_ref`, if one does.
pub(crate) fn owner_of(object_ref: i32) -> Option<i32> {
    // the lock on the table is let go of before that on the monitor is taken
    let monitor = MONITORS.get(&object_ref).map(|entry| Arc::clone(&entry))?;
    let owner = monitor.state.lock().owner?;
    threads::thread_of(owner)
}

/// Atomically reads and clears the calling thread's `Thread.interrupted` flag, returning its prior
/// value (a real `getAndClearInterrupt`). `Thread.interrupt()` sets this Java field before asking the
/// VM to wake the thread, so a blocked `wait`/`sleep` observes it here and throws
/// `InterruptedException`.
///
/// The test-and-clear is a single compare-and-exchange under the field's entry lock — the same lock
/// `interrupt()`'s `PUTFIELD` takes — so an interrupt racing the clear cannot be lost (a separate
/// get-then-set could clear a flag that a concurrent `interrupt()` had just re-raised).
pub(crate) fn take_current_interrupt() -> bool {
    let Some(thread_ref) = JavaThread::current_thread() else {
        return false;
    };
    HEAP.compare_and_exchange_object_field(
        thread_ref,
        "java/lang/Thread",
        "interrupted",
        &[1],
        &[0],
    )
    .map(|(_old, swapped)| swapped)
    .unwrap_or(false)
}

/// Forgets the monitor of every object `is_live` does not vouch for. Nobody is in such a
/// monitor or waits for it: whoever was would hold the object, and it would be live.
pub(crate) fn forget_monitors(mut is_live: impl FnMut(i32) -> bool) {
    MONITORS.retain(|obj_ref, _| is_live(*obj_ref));
}

fn monitor_for(obj_ref: i32) -> Arc<ObjectMonitor> {
    MONITORS
        .entry(obj_ref)
        .or_insert_with(|| {
            Arc::new(ObjectMonitor {
                state: Mutex::new(MonitorState {
                    owner: None,
                    count: 0,
                    waiters: 0,
                    to_wake: 0,
                }),
                cv: Condvar::new(),
            })
        })
        .clone()
}

/// `monitorenter`: acquire the object's monitor, blocking until it is free; reentrant for the
/// current owner.
pub(crate) fn enter(obj_ref: i32) {
    let m = monitor_for(obj_ref);
    let tid = std::thread::current().id();
    let mut s = m.state.lock();
    let contended = s.owner.is_some() && s.owner != Some(tid);
    if contended {
        await_object(obj_ref, true);
        threads::set_current_thread_status(thread_status::BLOCKED);
    }
    while s.owner.is_some() && s.owner != Some(tid) {
        safepoint::wait(&m.cv, &mut s);
    }
    if s.owner == Some(tid) {
        s.count += 1;
    } else {
        s.owner = Some(tid);
        s.count = 1;
    }
    if contended {
        threads::set_current_thread_status(thread_status::RUNNABLE);
        await_nothing();
    }
}

/// The implicit `monitorexit` of a `synchronized` method's frame: releases one level of the
/// current thread's ownership if it holds the monitor, and reports whether it did. Not holding it
/// means the method body gave the monitor up itself, through JNI `MonitorExit` say; HotSpot's
/// method exit then has nothing to release and raises nothing, and neither does this one.
pub(crate) fn exit_if_owned(obj_ref: i32) -> bool {
    let m = monitor_for(obj_ref);
    let tid = std::thread::current().id();
    let mut s = m.state.lock();
    if s.owner != Some(tid) {
        return false;
    }
    s.count -= 1;
    if s.count == 0 {
        s.owner = None;
        m.cv.notify_all();
    }
    true
}

/// `monitorexit`: release one level of the current thread's ownership. A mismatch (not the owner)
/// is a broken-bytecode situation; we surface it as `IllegalMonitorStateException` like the spec.
pub(crate) fn exit(obj_ref: i32) -> Result<()> {
    let m = monitor_for(obj_ref);
    let tid = std::thread::current().id();
    let mut s = m.state.lock();
    if s.owner != Some(tid) {
        drop(s);
        return set_pending_illegal_monitor_state_exception(
            "current thread is not the owner of the monitor",
        );
    }
    s.count -= 1;
    if s.count == 0 {
        s.owner = None;
        m.cv.notify_all();
    }
    Ok(())
}

/// `Object.wait(timeout)`: atomically releases the monitor (all reentrant levels), blocks until
/// notified/timed-out, then re-acquires with the same recursion depth. `timeout_millis == 0` waits
/// indefinitely. Must be called by the monitor's owner.
pub(crate) fn wait(obj_ref: i32, timeout_millis: i64) -> Result<()> {
    let m = monitor_for(obj_ref);
    let tid = std::thread::current().id();
    let mut s = m.state.lock();
    if s.owner != Some(tid) {
        drop(s);
        return set_pending_illegal_monitor_state_exception(
            "current thread is not the owner of the monitor",
        );
    }
    // Already interrupted on entry: throw without ever releasing the monitor (per spec).
    if take_current_interrupt() {
        drop(s);
        return set_pending_interrupted_exception();
    }

    // Fully release the monitor, remembering the recursion depth to restore on re-acquire.
    let saved_count = s.count;
    s.owner = None;
    s.count = 0;
    s.waiters += 1;
    m.cv.notify_all(); // hand the monitor to the entry set

    // Publish which monitor we wait on so interrupt0 can target it. Registered/unregistered under
    // the state lock so it pairs with `interrupt_waiter`'s locked notify (no lost interrupt).
    if let Some(thread_ref) = JavaThread::current_thread() {
        WAIT_TARGETS.insert(thread_ref, Arc::clone(&m));
    }

    await_object(obj_ref, false);
    threads::set_current_thread_status(if timeout_millis > 0 {
        thread_status::TIMED_WAITING
    } else {
        thread_status::WAITING
    });

    let deadline = (timeout_millis > 0)
        .then(|| Instant::now() + Duration::from_millis(timeout_millis as u64));
    let mut interrupted = false;
    loop {
        if s.to_wake > 0 {
            s.to_wake -= 1;
            break;
        }
        if take_current_interrupt() {
            interrupted = true;
            break;
        }
        match deadline {
            None => {
                safepoint::wait(&m.cv, &mut s);
            }
            Some(dl) => {
                let now = Instant::now();
                if now >= dl {
                    break;
                }
                if safepoint::wait_for(&m.cv, &mut s, dl - now).timed_out() && s.to_wake == 0 {
                    break;
                }
            }
        }
    }
    s.waiters -= 1;
    if let Some(thread_ref) = JavaThread::current_thread() {
        WAIT_TARGETS.remove(&thread_ref);
    }

    // Re-acquire ownership before returning to (or throwing back into) the synchronized region.
    // While contending to re-enter, the thread is BLOCKED, not WAITING (Thread.State semantics) —
    // and since notify() is usually issued while still holding the lock, this window is common.
    if s.owner.is_some() && s.owner != Some(tid) {
        await_object(obj_ref, true);
        threads::set_current_thread_status(thread_status::BLOCKED);
    }
    while s.owner.is_some() && s.owner != Some(tid) {
        safepoint::wait(&m.cv, &mut s);
    }
    s.owner = Some(tid);
    s.count = saved_count;
    threads::set_current_thread_status(thread_status::RUNNABLE);
    await_nothing();

    if interrupted {
        drop(s);
        return set_pending_interrupted_exception();
    }
    Ok(())
}

/// Wakes the given thread if it is currently in `Object.wait`, so it re-checks its interrupt status.
/// Locking the monitor's state around the notify pairs with the waiter's under-lock interrupt check,
/// preventing a lost wakeup when the interrupt lands between the waiter's check and its `wait`.
pub(crate) fn interrupt_waiter(thread_ref: i32) {
    // Clone the Arc out and release the DashMap shard lock *before* locking the monitor state:
    // `wait()` holds the state lock while it insert/removes into WAIT_TARGETS (state -> shard), so
    // acquiring them here in the opposite order (shard -> state) could deadlock.
    let monitor = WAIT_TARGETS
        .get(&thread_ref)
        .map(|entry| entry.value().clone());
    if let Some(m) = monitor {
        let _guard = m.state.lock();
        m.cv.notify_all();
    }
}

/// `Object.notify`: release at most one waiter. Must be called by the monitor's owner.
pub(crate) fn notify(obj_ref: i32) -> Result<()> {
    let m = monitor_for(obj_ref);
    let tid = std::thread::current().id();
    let mut s = m.state.lock();
    if s.owner != Some(tid) {
        drop(s);
        return set_pending_illegal_monitor_state_exception(
            "current thread is not the owner of the monitor",
        );
    }
    if s.to_wake < s.waiters {
        s.to_wake += 1;
        m.cv.notify_all();
    }
    Ok(())
}

/// `Object.notifyAll`: release every current waiter. Must be called by the monitor's owner.
pub(crate) fn notify_all(obj_ref: i32) -> Result<()> {
    let m = monitor_for(obj_ref);
    let tid = std::thread::current().id();
    let mut s = m.state.lock();
    if s.owner != Some(tid) {
        drop(s);
        return set_pending_illegal_monitor_state_exception(
            "current thread is not the owner of the monitor",
        );
    }
    s.to_wake = s.waiters;
    m.cv.notify_all();
    Ok(())
}

/// `Thread.holdsLock`: whether the calling thread owns the object's monitor.
pub(crate) fn holds_lock(obj_ref: i32) -> bool {
    let m = monitor_for(obj_ref);
    let tid = std::thread::current().id();
    let s = m.state.lock();
    s.owner == Some(tid)
}

/// VM-internal wake used when a thread terminates: acquires the object's monitor, wakes every
/// waiter, and releases. This is how a dying thread satisfies `Thread.join`, whose waiters sit in
/// `synchronized(thread) { while (isAlive()) wait(); }` — mirroring HotSpot's `lock.notify_all` in
/// `JavaThread::exit`. Call *after* the liveness flag (`eetop`) has been cleared.
pub(crate) fn wake_all_on_exit(obj_ref: i32) {
    let m = monitor_for(obj_ref);
    let tid = std::thread::current().id();
    let mut s = m.state.lock();
    while s.owner.is_some() && s.owner != Some(tid) {
        safepoint::wait(&m.cv, &mut s);
    }
    s.owner = Some(tid);
    s.count = 1;
    s.to_wake = s.waiters;
    m.cv.notify_all();
    // release
    s.count = 0;
    s.owner = None;
    m.cv.notify_all();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_forget_the_monitors_of_dead_objects() {
        // far from any object another test may use
        let (dead, live) = (2_000_001, 2_000_002);
        enter(dead);
        exit(dead).unwrap();
        enter(live);

        forget_monitors(|obj_ref| obj_ref != dead);

        assert!(!MONITORS.contains_key(&dead));
        assert!(holds_lock(live));
        exit(live).unwrap();
    }
}
