use crate::vm::error::{Error, Result};
use crate::vm::exception::pending_helpers::{
    set_pending_interrupted_exception, set_pending_null_pointer_exception,
};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::thread_stack;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::vec_to_i64;
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::method_area::method_area::with_method_area;
use crate::vm::stack::stack_frames_util::{StackElement, StackFramesUtil};
use crate::vm::system_native::string::get_utf8_string_by_ref;
use crate::vm::system_native::{stack_trace_element, throwable};
use crate::vm::{monitor, safepoint, threads};
use std::time::{Duration, Instant};
use tracing::error;

/// The most frames that `getStackTrace0` gives: HotSpot's `MaxJavaStackTraceDepth`.
const MAX_STACK_DEPTH: usize = 1024;

/// `java/lang/Thread.registerNatives()V`
pub(crate) fn register_natives() -> Result<()> {
    Ok(())
}

/// `java/lang/Thread.currentThread()Ljava/lang/Thread;`
pub(crate) fn current_thread() -> Result<i32> {
    JavaThread::current_thread().ok_or_else(|| {
        Error::new_execution("Thread.currentThread() called before the thread was attached")
    })
}

/// `java/lang/Thread.currentCarrierThread()Ljava/lang/Thread;`
pub(crate) fn current_carrier_thread() -> Result<i32> {
    current_thread() //todo: use current carrier thread here (no matter what it is)
}

/// `java/lang/Thread.scopedValueCache()[Ljava/lang/Object;`
pub(crate) fn scoped_value_cache() -> Result<i32> {
    Ok(JavaThread::scoped_value_cache())
}

/// `java/lang/Thread.setScopedValueCache([Ljava/lang/Object;)V`
pub(crate) fn set_scoped_value_cache(cache_ref: i32) -> Result<()> {
    JavaThread::set_scoped_value_cache(cache_ref);
    Ok(())
}

/// `java/lang/Thread.findScopedValueBindings()Ljava/lang/Object;`
///
/// HotSpot recovers the bindings from the `bindings` local of the innermost `Thread.runWith` frame
/// on the stack. That is only needed when the thread's `scopedValueBindings` field has been reset,
/// which this VM never does: `runWith` keeps the field current, so there is nothing to recover and
/// null ("no bindings") is the answer.
pub(crate) fn find_scoped_value_bindings() -> Result<i32> {
    Ok(0)
}

/// `java/lang/Thread.holdsLock(Ljava/lang/Object;)Z`
pub(crate) fn holds_lock(object_ref: i32) -> Result<bool> {
    if object_ref == 0 {
        set_pending_null_pointer_exception()?;
        return Ok(false);
    }

    Ok(crate::vm::monitor::holds_lock(object_ref))
}

/// The id of the next thread. The main thread has the one below the first of them, which is
/// `Thread.PRIMORDIAL_TID`, by itself.
static mut NEXT_TID_OFFSET: i64 = 4; // todo: should have volatile semantics
/// `java/lang/Thread.getNextThreadIdOffset()J`
pub(crate) fn get_next_threadid_offset() -> Result<i64> {
    Ok(&raw const NEXT_TID_OFFSET as i64) // todo: `NEXT_TID_OFFSET` should have volatile semantics
}

/// `java/lang/Thread.setNativeName(Ljava/lang/String;)V`
///
/// Gives the thread of the system the name, for whoever looks at the process from outside. The
/// JDK calls it on the thread itself.
pub(crate) fn set_native_name(_this: i32, name_ref: i32) -> Result<()> {
    let name = get_utf8_string_by_ref(name_ref)?;
    crate::vm::os_thread::name_current(&name);
    Ok(())
}

/// `java/lang/Thread.setPriority0(I)V`
pub(crate) fn set_priority0(_this: i32, _new_priority: i32) -> Result<()> {
    Ok(()) // priorities are advisory; the OS scheduler decides. No-op.
}

/// `java/lang/Thread.sleepNanos0(J)V`
///
/// Sleeps the current thread for `nanos`, interruptibly: `Thread.interrupt` wakes it, and on wake
/// it observes the interrupt flag and throws `InterruptedException`. An interrupt that arrives
/// just before a stretch of the sleep ends it at once ([`threads::Parker::sleep`]). The sleep
/// leaves the permit of `LockSupport` as it is.
pub(crate) fn sleep_nanos0(nanos: i64) -> Result<()> {
    if nanos <= 0 {
        return Ok(());
    }
    // Track elapsed against a start instant rather than computing `now + duration`: the latter can
    // panic on `Instant` overflow for the very large `nanos` a Java `long` permits (~292 years).
    let total = Duration::from_nanos(nanos as u64);
    let start = Instant::now();
    threads::set_current_thread_status(threads::thread_status::TIMED_WAITING);
    let result = loop {
        if monitor::take_current_interrupt() {
            break set_pending_interrupted_exception();
        }
        let remaining = total.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            break Ok(());
        }
        threads::sleep(remaining);
    };
    threads::set_current_thread_status(threads::thread_status::RUNNABLE);
    result
}

/// `java/lang/Thread.yield0()V`
pub(crate) fn yield0() -> Result<()> {
    std::thread::yield_now();
    Ok(())
}

/// `java/lang/Thread.interrupt0()V`
///
/// `Thread.interrupt()` has already set the target's `interrupted` field; this only wakes the target
/// from a blocking operation so it observes the flag: [`threads::interrupt`] covers
/// `LockSupport.park` and `Thread.sleep`, and [`monitor::interrupt_waiter`] covers `Object.wait`.
pub(crate) fn interrupt0(this: i32) -> Result<()> {
    threads::interrupt(this);
    monitor::interrupt_waiter(this);
    Ok(())
}

/// `java/lang/Thread.getStackTrace0()Ljava/lang/Object;` (JDK 25-26) and
/// `java/lang/Thread.getStackTrace0()[Ljava/lang/StackTraceElement;` (JDK 27+)
///
/// Returns this thread's stack as a `StackTraceElement[]` (or null → the caller reports an empty
/// trace). For another thread, the stack is read with the world stopped ([`safepoint`]), so it
/// makes no difference whether that thread runs or is blocked; null if it has ended. The
/// frames are turned into `StackTraceElement`s via the same backtrace path as `fillInStackTrace`.
pub(crate) fn get_stack_trace0(this: i32) -> Result<i32> {
    let frames = if JavaThread::current_thread() == Some(this) {
        StackFramesUtil::collect_current_stack(MAX_STACK_DEPTH)?
    } else {
        match safepoint::dump_stack(this, MAX_STACK_DEPTH)? {
            Some(frames) => frames,
            None => return Ok(0),
        }
    };

    stack_trace_of(&frames)
}

/// `java/lang/Thread.dumpThreads([Ljava/lang/Thread;)[[Ljava/lang/StackTraceElement;`
///
/// The stack of each thread of `threads_ref`, which `Thread.getAllStackTraces` asks for, with every
/// frame: those of lambdas too, which [`get_stack_trace0`] leaves out as HotSpot does. Null for a
/// thread that has ended.
pub(crate) fn dump_threads(threads_ref: i32) -> Result<i32> {
    if threads_ref == 0 {
        set_pending_null_pointer_exception()?;
        return Ok(0);
    }
    let count = HEAP.get_array_len(threads_ref)?;
    let stacks_ref = HEAP.create_array("[[Ljava/lang/StackTraceElement;", count);
    for index in 0..count {
        let thread_ref = HEAP.get_array_value(threads_ref, index)?[0];
        if thread_ref == 0 {
            set_pending_null_pointer_exception()?;
            return Ok(0);
        }
        if let Some((frames, _)) = safepoint::dump_stack_with_monitors(thread_ref, usize::MAX) {
            HEAP.set_array_value(stacks_ref, index, vec![stack_trace_of(&frames)?])?;
        }
    }
    Ok(stacks_ref)
}

/// The `StackTraceElement[]` of a stack trace of `frames`.
pub(super) fn stack_trace_of(frames: &[StackElement]) -> Result<i32> {
    let depth = frames.len() as i32;
    let backtrace_ref = throwable::build_backtrace(frames)?;

    let elements_ref = HEAP.create_array("[Ljava/lang/StackTraceElement;", depth);
    for index in 0..depth {
        let element = with_method_area(|method_area| {
            method_area.create_instance_with_default_fields("java/lang/StackTraceElement")
        })?;
        let element_ref = HEAP.create_instance(element);
        HEAP.set_array_value(elements_ref, index, vec![element_ref])?;
    }
    stack_trace_element::init_stack_trace_elements(elements_ref, backtrace_ref, depth)?;

    Ok(elements_ref)
}

/// `java/lang/Thread.clearInterruptEvent()V`
///
/// Clears any VM-level pending interrupt event. We keep no such event (the `interrupted` field is
/// the sole source of truth), so this is a no-op.
pub(crate) fn clear_interrupt_event() -> Result<()> {
    Ok(())
}

/// `java/lang/Thread.ensureMaterializedForStackWalk(Ljava/lang/Object;)V`
///
/// A reachability/materialization barrier the VM treats as a no-op; called at the top of every
/// `Thread.run()` to keep the task object live for stack walks.
pub(crate) fn ensure_materialized_for_stack_walk(_o: i32) -> Result<()> {
    Ok(())
}

/// `java/lang/Thread.start0()V`
///
/// Spawns a real OS thread for `this` and returns to the Java `Thread.start()` caller immediately.
/// The thread is marked alive (`eetop != 0`) *before* spawning so `isAlive()` is true as soon as
/// `start()` returns, mirroring HotSpot.
pub(crate) fn start0(this: i32) -> Result<()> {
    // Daemon status is fixed once a thread is started; read it now, on the starting thread.
    let is_daemon =
        Executor::invoke_non_static_method("java/lang/Thread", "isDaemon:()Z", this, &[])?
            .first()
            .is_some_and(|&v| v != 0);
    let stack_size = thread_stack::thread_stack_size(requested_stack_size(this)?);

    threads::set_eetop(this, threads::next_eetop())?;
    // Mark RUNNABLE synchronously, before spawning, so getState() is correct the moment start()
    // returns and a second start() is rejected (Thread.start checks threadStatus != 0).
    threads::set_thread_status(this, threads::thread_status::RUNNABLE);

    // Known to the world before it exists, so that the world keeps its `Thread` object for it: the
    // code that started it may well drop its own reference before the thread gets to run.
    let announced = safepoint::announce(this);
    // And with what it parks by, so that an unpark finds it from its first instruction on.
    threads::register_parker(this);
    let thread_ref = this;
    let spawned = thread_stack::spawn(stack_size, move || run_thread(thread_ref, announced));
    let handle = spawned.map_err(|e| {
        safepoint::forget(announced);
        threads::unregister_parker(this);
        // Roll back the "started" markers so a thread that never launched is left back in NEW:
        // eetop cleared so isAlive() is false, and threadStatus reset so getState() reads NEW and
        // Thread.start() can be retried (it rejects threadStatus != 0).
        let _ = threads::set_eetop(this, 0);
        threads::set_thread_status(this, threads::thread_status::NEW);
        Error::new_execution(&format!("failed to spawn OS thread: {e}"))
    })?;

    if !is_daemon {
        threads::register_non_daemon(handle);
    }
    Ok(())
}

/// Body executed on the freshly-spawned OS thread: bind its identity, run `Thread.run()`
/// (virtually), dispatch any uncaught exception, then mark the thread terminated.
fn run_thread(this: i32, announced: u64) {
    let _attached = safepoint::attach(Some(announced));
    JavaThread::set_current_thread(this);
    threads::introduce_current_thread(this);

    let ended = invoke_run(this).map(|_| ());
    match &ended {
        Err(e) if !e.is_uncaught_exception() => {
            error!("thread terminated with internal error: {e}")
        }
        _ => {}
    }
    end_current_thread(this, &ended);
}

/// What a thread does when its code is over, whether that is `Thread.run` or `main`: it
/// dispatches the exception that ended it, if one did, and is no longer alive. `this` is the
/// `java.lang.Thread` of the calling thread.
pub(crate) fn end_current_thread(this: i32, ended: &Result<()>) {
    if let Err(e) = ended {
        crate::vm::dispatch_if_uncaught(e);
    }

    // Java-level cleanup while the thread is still nominally alive, then clear `eetop` so that
    // `isAlive()`/`join()` observe termination.
    if let Err(e) = Executor::invoke_non_static_method("java/lang/Thread", "exit:()V", this, &[]) {
        error!("Thread.exit() failed: {e}");
    }
    // Whoever sees that the thread is not alive finds it among the live ones no more: a thread that
    // joined it goes on at once.
    threads::unregister_parker(this);
    if let Err(e) = threads::set_eetop(this, 0) {
        error!("failed to clear eetop on thread exit: {e}");
    }
    threads::set_thread_status(this, threads::thread_status::TERMINATED);
    // Wake any joiners: Thread.join sits in `synchronized(thread) { while (isAlive()) wait(); }`,
    // and isAlive() is now false (eetop cleared above), so a notify lets them observe termination.
    crate::vm::monitor::wake_all_on_exit(this);
}

/// Resolves `run:()V` on the thread object's actual class (virtual dispatch, honoring subclass
/// overrides) and invokes it.
fn invoke_run(this: i32) -> Result<Vec<i32>> {
    Executor::invoke_virtual_method("run:()V", this, &[])
}

/// The stack size the `Thread` constructor was given, `Thread$FieldHolder.stackSize`: zero, or
/// less, when it was given none.
fn requested_stack_size(this: i32) -> Result<i64> {
    let holder_ref = HEAP.get_object_field_value(this, "java/lang/Thread", "holder")?[0];
    let stack_size =
        HEAP.get_object_field_value(holder_ref, "java/lang/Thread$FieldHolder", "stackSize")?;
    Ok(vec_to_i64(&stack_size))
}
