//! Cooperative safepoints: how a thread gets another one, or all of them, to hold still.
//!
//! Two things need that. Reading another thread's call stack, which must not happen while that
//! thread is mid-instruction, changing its frames. And anything that needs the whole heap to keep
//! still, a garbage collection first of all, for which every thread that runs Java has to stop:
//! the world, as it is called, is stopped.
//!
//! No thread is ever stopped from outside. Each one stops itself, at a point where its state is
//! consistent, a safepoint, and tells what the one that asked needs to know: its stack, or the
//! references it holds, its roots. Only data a thread collected of itself ever crosses threads,
//! never a pointer into another thread's frames.
//!
//! # The two states of a thread
//!
//! A thread that runs Java, a *mutator*, is in one of two states, and only ever changes its own:
//!
//! | State   | The thread                                  | The heap                          |
//! |---------|---------------------------------------------|-----------------------------------|
//! | running | interprets bytecode or runs VM code         | may read and write it             |
//! | safe    | is blocked, or waits for the world to start | stays away from it, roots on file |
//!
//! | From    | To      | When                                                              |
//! |---------|---------|-------------------------------------------------------------------|
//! | (new)   | safe    | its parent [`announce`]s it, with its `Thread` object as its root |
//! | safe    | running | it [`attach`]es itself, or what it was blocked in is over; in     |
//! |         |         | both cases only once the world is not stopped                     |
//! | running | safe    | it starts a [`blocking`] operation, a [`wait`] or the wait for a  |
//! |         |         | [`lock`], or finds at a [`poll`](Safepoint::poll) that it was     |
//! |         |         | asked to stop                                                     |
//! | running | (gone)  | it ends, and what [`attach`] gave it is dropped                   |
//!
//! A running thread reaches a poll every few thousand bytecodes, so it is never long before it
//! notices that it was asked to stop. A thread that is blocked would not notice at all, and that is
//! what the safe state is for: it has put its roots on file before blocking and touches nothing
//! until it is back, so the world counts as stopped with it still blocked. If it comes back while
//! the world is stopped, it waits for the world to start before it runs again.
//!
//! # Stopping the world
//!
//! [`stop_the_world`] asks every mutator to stop and returns once none is running, with the roots
//! they all put on file. The world starts again when what it returned is dropped. One stop happens
//! at a time; a thread that asks for a second one is safe while it waits for its turn, like any
//! other thread that waits.
//!
//! # What VM code has to do
//!
//! - **Whatever may block goes in [`blocking`]**: a read from a pipe, a sleep, a join. Whatever
//!   waits on a condition variable uses [`wait`] or [`wait_for`]. A thread that blocks while
//!   running keeps the world from ever stopping.
//! - **A lock whose holder may run Java while holding it is taken with [`lock`]** or
//!   [`lock_reentrant`]: its holder can be stopped at a poll with the lock still held, and a
//!   thread that waited for the lock while running would then wait forever, with the world never
//!   stopped and so never started again.
//! - **A safe thread stays away from the heap and runs no Java.** What goes in [`blocking`] is
//!   host work only: copy what it needs out of the heap before, and put its results in after.
//! - **No lock that whoever stops the world may need is held across any of the above**: not a
//!   lock on a part of the heap, above all.

use crate::vm::jni::java_thread::JavaThread;
use crate::vm::stack::stack_frames_util::{StackElement, StackFramesUtil};
use parking_lot::{
    Condvar, Mutex, MutexGuard, ReentrantMutex, ReentrantMutexGuard, WaitTimeoutResult,
};
use std::cell::Cell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

/// Cap on frames captured per dump — a guard against a pathologically deep stack.
const MAX_DUMP_DEPTH: usize = 1024;
/// How long a dumper waits for the target to reach the poll before giving up (e.g. it is blocked in
/// a native and will not reach a safepoint).
const DUMP_TIMEOUT: Duration = Duration::from_millis(2000);

/// Why a thread is asked to stop at its next poll: for its stack to be dumped, for the world to
/// stop, or for both.
const DUMP: u8 = 1;
const STOP: u8 = 2;

/// Per-thread safepoint state. Held both in the thread's `JavaThread`, for polling, and by the
/// [`World`], for whoever asks the thread to stop.
pub(crate) struct Safepoint {
    /// What the thread is asked to stop for, of [`DUMP`] and [`STOP`]; zero for nothing.
    requested: AtomicU8,
    rendezvous: Mutex<Rendezvous>,
    cv: Condvar,
}

/// Where a thread hands its stack to the one that asked for it.
#[derive(Default)]
struct Rendezvous {
    /// Whether a dumper is waiting for the stack.
    wanted: bool,
    /// The stack, once the target has reached the poll and published it (empty on a collection
    /// error), until the dumper takes it.
    collected: Option<Vec<StackElement>>,
}

impl Safepoint {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            requested: AtomicU8::new(0),
            rendezvous: Mutex::new(Rendezvous::default()),
            cv: Condvar::new(),
        })
    }

    /// Cheap check run by the interpreter; no-op unless the thread was asked to stop. `Relaxed` is
    /// enough: the flag is only a wake-up hint, and what follows is synchronized by mutexes — a
    /// slightly delayed observation just means whoever asked waits a touch longer.
    #[inline]
    pub(crate) fn poll(&self) {
        if self.requested.load(Ordering::Relaxed) != 0 {
            self.reach();
        }
    }

    /// Slow path: hand our own stack to a dumper that wants it, and stay safe for as long as the
    /// world is stopped.
    #[cold]
    fn reach(&self) {
        let stack = (self.requested.load(Ordering::Relaxed) & DUMP != 0)
            .then(|| StackFramesUtil::collect_current_stack(MAX_DUMP_DEPTH).unwrap_or_default());
        // For the dumper as for a stop of the world, the thread holds still by being safe. Leaving
        // the state, when this is dropped, is what waits for the world to start.
        let _safe = Safe::enter();
        if let Some(stack) = stack {
            let mut r = self.rendezvous.lock();
            // not if the dumper gave up in the meantime
            if r.wanted {
                r.collected = Some(stack);
                self.cv.notify_all();
                while r.wanted {
                    self.cv.wait(&mut r);
                }
            }
        }
    }

    fn request(&self, reason: u8) {
        self.requested.fetch_or(reason, Ordering::Relaxed);
    }

    fn withdraw(&self, reason: u8) {
        self.requested.fetch_and(!reason, Ordering::Relaxed);
    }
}

/// A thread that runs Java, as the world knows it.
struct Mutator {
    /// The thread's `java.lang.Thread`, zero until it has one. A root: nothing else is sure to
    /// hold on to the object of a thread that was started.
    thread_ref: i32,
    /// The thread's safepoint, `None` until the thread itself is up.
    safepoint: Option<Arc<Safepoint>>,
    /// The references the thread held when it became safe; `None` says that it is running.
    roots: Option<Vec<i32>>,
}

/// Every thread that runs Java, and whether they may.
#[derive(Default)]
struct World {
    mutators: HashMap<u64, Mutator>,
    next_id: u64,
    /// Whether the world is stopped or about to be: no thread may start to run Java, or go back
    /// to it.
    stopped: bool,
}

static WORLD: LazyLock<Mutex<World>> = LazyLock::new(Mutex::default);
/// Signalled whenever a mutator becomes safe or goes, and when the world starts again.
static WORLD_CHANGED: Condvar = Condvar::new();
/// Serializes dumpers so at most one dump request is outstanding at a time.
static DUMP_GATE: Mutex<()> = Mutex::new(());

thread_local! {
    /// What the world knows the current thread by, once it is attached.
    static MUTATOR: Cell<Option<u64>> = const { Cell::new(None) };
    /// Whether the current thread is safe. Only the thread itself changes its state, so this
    /// always agrees with the world, and saves asking it.
    static IS_SAFE: Cell<bool> = const { Cell::new(false) };
}

/// Makes a thread that is about to be spawned known to the world, as the thread `thread_ref` is
/// the `java.lang.Thread` of: safe, and with that object as its only root, so that the object
/// outlives the time in which only the thread to come knows of it. Returns what the thread
/// [`attach`]es itself with, or what [`forget`] takes back if it never starts.
pub(crate) fn announce(thread_ref: i32) -> u64 {
    let mut world = WORLD.lock();
    world.next_id += 1;
    let id = world.next_id;
    world.mutators.insert(
        id,
        Mutator {
            thread_ref,
            safepoint: None,
            roots: Some(Vec::new()),
        },
    );
    id
}

/// Takes back the [`announce`]ment of a thread that failed to start.
pub(crate) fn forget(id: u64) {
    WORLD.lock().mutators.remove(&id);
    WORLD_CHANGED.notify_all();
}

/// The place of the current thread in the world: from [`attach`] until this is dropped, last
/// thing on the thread, however it ends. A thread that panicked and stayed in the world as
/// running would keep the world from ever stopping again.
pub(crate) struct Attached {
    _not_send: PhantomData<Rc<()>>,
}

impl Drop for Attached {
    fn drop(&mut self) {
        detach();
    }
}

/// Has the current thread join the world, first thing on it, as the one [`announce`]d as
/// `announced`, or as one nobody announced, which the main thread is. Waits for the world to
/// start if it is stopped: the thread runs Java from here on, until what this returns is dropped.
pub(crate) fn attach(announced: Option<u64>) -> Attached {
    let id = announced.unwrap_or_else(|| announce(0));
    WORLD
        .lock()
        .mutators
        .get_mut(&id)
        .expect("a thread attaches as it was announced")
        .safepoint = Some(JavaThread::safepoint());
    MUTATOR.set(Some(id));
    IS_SAFE.set(true);
    leave(id);
    Attached {
        _not_send: PhantomData,
    }
}

/// Tells the world which `java.lang.Thread` the current thread is, once it has one: the main
/// thread's is only made as the VM starts up.
pub(crate) fn bind(thread_ref: i32) {
    if let Some(id) = MUTATOR.get() {
        if let Some(mutator) = WORLD.lock().mutators.get_mut(&id) {
            mutator.thread_ref = thread_ref;
        }
    }
}

/// Has the current thread leave the world: it runs no Java anymore, and holds no reference.
fn detach() {
    if let Some(id) = MUTATOR.take() {
        WORLD.lock().mutators.remove(&id);
        IS_SAFE.set(false);
        WORLD_CHANGED.notify_all();
    }
}

/// Whether the current thread is safe, and so has no business with the heap.
pub(crate) fn is_safe() -> bool {
    IS_SAFE.get()
}

/// A stretch of time in which the current thread is safe: from [`enter`](Safe::enter) until this
/// is dropped, which waits for the world to start if it is stopped by then.
///
/// For a thread the world does not know, and for one that is safe already, it is nothing at all:
/// a stretch within another ends with the outer one.
pub(crate) struct Safe {
    /// The thread, if this is what made it safe.
    id: Option<u64>,
    _not_send: PhantomData<Rc<()>>,
}

impl Safe {
    /// Puts the roots of the current thread on file and makes it safe.
    pub(crate) fn enter() -> Self {
        let id = MUTATOR.get().filter(|_| !IS_SAFE.get());
        if let Some(id) = id {
            let roots = JavaThread::roots();
            WORLD
                .lock()
                .mutators
                .get_mut(&id)
                .expect("an attached thread is known to the world")
                .roots = Some(roots);
            IS_SAFE.set(true);
            WORLD_CHANGED.notify_all();
        }
        Self {
            id,
            _not_send: PhantomData,
        }
    }

    /// Ends the stretch with the lock behind `guard` held. The lock is given up for as long as the
    /// thread has to wait for the world to start: whoever stopped the world may need it, and a
    /// thread that kept it would be holding it without being back.
    fn leave_holding<T>(mut self, guard: &mut MutexGuard<'_, T>) {
        if let Some(id) = self.id.take() {
            while !try_leave(id) {
                MutexGuard::unlocked(guard, wait_for_the_world);
            }
        }
    }

    /// [`leave_holding`](Safe::leave_holding) for a reentrant lock, taken once.
    fn leave_holding_reentrant<T>(mut self, guard: &mut ReentrantMutexGuard<'_, T>) {
        if let Some(id) = self.id.take() {
            while !try_leave(id) {
                ReentrantMutexGuard::unlocked(guard, wait_for_the_world);
            }
        }
    }
}

impl Drop for Safe {
    fn drop(&mut self) {
        if let Some(id) = self.id {
            leave(id);
        }
    }
}

/// Makes the thread `id` running, unless the world is stopped: whether it did.
fn try_leave(id: u64) -> bool {
    let mut world = WORLD.lock();
    if world.stopped {
        return false;
    }
    world
        .mutators
        .get_mut(&id)
        .expect("an attached thread is known to the world")
        .roots = None;
    IS_SAFE.set(false);
    true
}

/// Makes the thread `id` running, once the world is not stopped.
fn leave(id: u64) {
    while !try_leave(id) {
        wait_for_the_world();
    }
}

/// Waits until the world is not stopped. It may be again by the time this returns.
fn wait_for_the_world() {
    let mut world = WORLD.lock();
    while world.stopped {
        WORLD_CHANGED.wait(&mut world);
    }
}

/// Runs `work`, which may block for as long as it likes, with the current thread safe.
///
/// `work` is host work only: it stays away from the heap and runs no Java. A lock it takes, it
/// gives up before it returns.
pub(crate) fn blocking<T>(work: impl FnOnce() -> T) -> T {
    let _safe = Safe::enter();
    work()
}

/// `cv.wait(guard)`, with the current thread safe for as long as it waits. As with any wait on a
/// condition variable, what was waited for may not hold when this returns.
pub(crate) fn wait<T>(cv: &Condvar, guard: &mut MutexGuard<'_, T>) {
    let safe = Safe::enter();
    cv.wait(guard);
    safe.leave_holding(guard);
}

/// `cv.wait_for(guard, timeout)`, with the current thread safe for as long as it waits.
pub(crate) fn wait_for<T>(
    cv: &Condvar,
    guard: &mut MutexGuard<'_, T>,
    timeout: Duration,
) -> WaitTimeoutResult {
    let safe = Safe::enter();
    let result = cv.wait_for(guard, timeout);
    safe.leave_holding(guard);
    result
}

/// `mutex.lock()` for a lock whose holder may be stopped while holding it, or may hold it for
/// long: the current thread is safe for as long as it waits for the lock.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    if let Some(guard) = mutex.try_lock() {
        return guard;
    }
    let safe = Safe::enter();
    let mut guard = mutex.lock();
    safe.leave_holding(&mut guard);
    guard
}

/// [`lock`] for a reentrant lock.
pub(crate) fn lock_reentrant<T>(mutex: &ReentrantMutex<T>) -> ReentrantMutexGuard<'_, T> {
    // taken at once by the thread that holds it already, which is what makes the lock taken
    // below taken only once, and so given up in full while waiting for the world
    if let Some(guard) = mutex.try_lock() {
        return guard;
    }
    let safe = Safe::enter();
    let mut guard = mutex.lock();
    safe.leave_holding_reentrant(&mut guard);
    guard
}

/// The world, stopped: every thread that runs Java is safe, and stays safe until this is dropped.
pub(crate) struct StoppedWorld {
    /// Every reference the threads of the world hold, the `java.lang.Thread` of each included.
    #[allow(dead_code)] // read by the collector added in a later step
    roots: Vec<i32>,
    /// What keeps the thread that stopped the world safe with the others. Its roots are on file
    /// like theirs, and it runs again once the world has started.
    _safe: Safe,
}

impl StoppedWorld {
    #[cfg(test)]
    fn roots(&self) -> &[i32] {
        &self.roots
    }
}

impl Drop for StoppedWorld {
    fn drop(&mut self) {
        let mut world = WORLD.lock();
        world.stopped = false;
        for safepoint in world.mutators.values().filter_map(|m| m.safepoint.as_ref()) {
            safepoint.withdraw(STOP);
        }
        drop(world);
        WORLD_CHANGED.notify_all();
    }
}

/// Stops the world: returns once no thread runs Java, with the roots they all put on file.
///
/// The current thread must not hold a lock that another thread takes while running, or that
/// thread never gets to its next poll.
pub(crate) fn stop_the_world() -> StoppedWorld {
    // Safe before anything else: this thread may have to wait for another one's stop to end, and
    // that one waits for every thread to be safe, this one included.
    let safe = Safe::enter();
    let mut world = WORLD.lock();
    while world.stopped {
        WORLD_CHANGED.wait(&mut world);
    }
    world.stopped = true;
    for safepoint in world.mutators.values().filter_map(|m| m.safepoint.as_ref()) {
        safepoint.request(STOP);
    }
    while world.mutators.values().any(|m| m.roots.is_none()) {
        WORLD_CHANGED.wait(&mut world);
    }
    let roots = world
        .mutators
        .values()
        .flat_map(|mutator| {
            std::iter::once(mutator.thread_ref).chain(mutator.roots.iter().flatten().copied())
        })
        .filter(|reference| *reference != 0)
        .collect();
    drop(world);
    StoppedWorld { roots, _safe: safe }
}

/// Drives `thread_ref` to a safepoint and returns its stack (newest frame first). Returns `None` if
/// the thread is not running Java, or does not reach a safepoint within [`DUMP_TIMEOUT`] (e.g. it
/// is blocked in a native and never polls).
pub(crate) fn dump_stack(thread_ref: i32) -> Option<Vec<StackElement>> {
    let safepoint = WORLD
        .lock()
        .mutators
        .values()
        .find(|mutator| mutator.thread_ref == thread_ref)
        .and_then(|mutator| mutator.safepoint.clone())?;
    // Whoever holds the gate waits for its target, so the gate is waited for safe, too.
    let _gate = lock(&DUMP_GATE);

    let mut r = safepoint.rendezvous.lock();
    r.wanted = true;
    r.collected = None;
    safepoint.request(DUMP);

    let start = Instant::now();
    while r.collected.is_none() {
        let elapsed = start.elapsed();
        if elapsed >= DUMP_TIMEOUT {
            break;
        }
        wait_for(&safepoint.cv, &mut r, DUMP_TIMEOUT - elapsed);
    }
    let result = r.collected.take();

    // Let the target go if it stopped, and withdraw the request so that a target that never
    // arrived (timeout) does not stop for it later.
    r.wanted = false;
    safepoint.withdraw(DUMP);
    safepoint.cv.notify_all();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::sync::mpsc;
    use std::thread;

    /// Runs `body` on a thread of its own that is part of the world, like a Java thread.
    fn mutator<T: Send + 'static>(
        body: impl FnOnce() -> T + Send + 'static,
    ) -> thread::JoinHandle<T> {
        let announced = announce(0);
        thread::spawn(move || {
            let _attached = attach(Some(announced));
            body()
        })
    }

    /// The tests share one world, so only one of them stops it at a time.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    #[test]
    fn should_stop_a_thread_at_its_next_poll() {
        let _one = ONE_AT_A_TIME.lock();
        let polls = Arc::new(AtomicUsize::new(0));
        let done = Arc::new(AtomicBool::new(false));
        let (started, has_started) = mpsc::channel();
        let worker = {
            let (polls, done) = (Arc::clone(&polls), Arc::clone(&done));
            mutator(move || {
                let safepoint = JavaThread::safepoint();
                started.send(()).unwrap();
                while !done.load(Ordering::SeqCst) {
                    safepoint.poll();
                    polls.fetch_add(1, Ordering::SeqCst);
                }
            })
        };
        has_started.recv().unwrap();

        let world = stop_the_world();
        // stopped: it counts no further for as long as the world is
        let at_the_stop = polls.load(Ordering::SeqCst);
        thread::sleep(Duration::from_millis(50));
        assert_eq!(polls.load(Ordering::SeqCst), at_the_stop);
        drop(world);

        // and goes on once the world has started
        while polls.load(Ordering::SeqCst) == at_the_stop {
            thread::yield_now();
        }
        done.store(true, Ordering::SeqCst);
        worker.join().unwrap();
    }

    #[test]
    fn should_stop_the_world_with_a_thread_blocked() {
        let _one = ONE_AT_A_TIME.lock();
        let (release, released) = mpsc::channel::<()>();
        let (blocked, is_blocked) = mpsc::channel();
        let (returned, has_returned) = mpsc::channel();
        let worker = mutator(move || {
            blocking(|| {
                blocked.send(()).unwrap();
                released.recv().unwrap();
            });
            returned.send(()).unwrap();
        });
        is_blocked.recv().unwrap();

        // the thread never polls, and the world stops all the same
        let world = stop_the_world();

        // back from what it was blocked in, it does not run before the world has started
        release.send(()).unwrap();
        assert!(has_returned
            .recv_timeout(Duration::from_millis(50))
            .is_err());
        drop(world);
        has_returned.recv().unwrap();
        worker.join().unwrap();
    }

    #[test]
    fn should_report_the_thread_object_of_every_thread_as_a_root() {
        let _one = ONE_AT_A_TIME.lock();
        // announced by its parent and not up yet, with only the world to hold its object
        let announced = announce(41);
        let (release, released) = mpsc::channel::<()>();
        let (blocked, is_blocked) = mpsc::channel();
        let worker = mutator(move || {
            bind(42);
            blocking(|| {
                blocked.send(()).unwrap();
                released.recv().unwrap();
            });
        });
        is_blocked.recv().unwrap();

        let world = stop_the_world();
        assert!(world.roots().contains(&41));
        assert!(world.roots().contains(&42));
        assert!(!world.roots().contains(&0));
        drop(world);

        release.send(()).unwrap();
        worker.join().unwrap();
        forget(announced);
        assert!(!stop_the_world().roots().contains(&41));
    }

    #[test]
    fn should_leave_the_world_when_a_thread_panics() {
        let _one = ONE_AT_A_TIME.lock();
        let worker = mutator(|| panic!("a thread of the world dies"));
        assert!(worker.join().is_err());
        // gone, not running: the world does not wait for it
        drop(stop_the_world());
    }

    #[test]
    fn should_stop_the_world_for_one_thread_at_a_time() {
        let _one = ONE_AT_A_TIME.lock();
        let stopped = Arc::new(AtomicUsize::new(0));
        let workers: Vec<_> = (0..4)
            .map(|_| {
                let stopped = Arc::clone(&stopped);
                mutator(move || {
                    for _ in 0..50 {
                        let _world = stop_the_world();
                        assert_eq!(stopped.fetch_add(1, Ordering::SeqCst), 0);
                        thread::yield_now();
                        stopped.fetch_sub(1, Ordering::SeqCst);
                    }
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
    }

    #[test]
    fn should_give_up_a_lock_while_waiting_for_the_world() {
        let _one = ONE_AT_A_TIME.lock();
        let shared = Arc::new((Mutex::new(false), Condvar::new()));
        let (waiting, is_waiting) = mpsc::channel();
        let worker = {
            let shared = Arc::clone(&shared);
            mutator(move || {
                let (mutex, cv) = &*shared;
                let mut ready = mutex.lock();
                waiting.send(()).unwrap();
                while !*ready {
                    wait(cv, &mut ready);
                }
            })
        };
        is_waiting.recv().unwrap();

        let world = stop_the_world();
        let (mutex, cv) = &*shared;
        *mutex.lock() = true;
        cv.notify_all();
        // woken with the world stopped, the thread waits for it without the lock, which whoever
        // stopped the world can still take
        let taken = mutex.try_lock_for(Duration::from_secs(5));
        assert!(taken.is_some_and(|ready| *ready));
        drop(world);
        worker.join().unwrap();
    }

    #[test]
    fn should_wait_safe_for_a_lock_that_is_held() {
        let _one = ONE_AT_A_TIME.lock();
        let mutex = Arc::new(Mutex::new(()));
        let held = mutex.lock();
        let (taken, was_taken) = mpsc::channel();
        let worker = {
            let mutex = Arc::clone(&mutex);
            mutator(move || {
                let _guard = lock(&mutex);
                taken.send(()).unwrap();
            })
        };

        // the thread waits for the lock, which does not keep the world from stopping
        thread::sleep(Duration::from_millis(50));
        drop(stop_the_world());
        drop(held);
        was_taken.recv().unwrap();
        worker.join().unwrap();
    }

    #[test]
    fn should_be_nothing_for_a_thread_the_world_does_not_know() {
        assert!(!is_safe());
        let safe = Safe::enter();
        assert!(!is_safe());
        drop(safe);
        assert_eq!(blocking(|| 7), 7);
    }

    #[test]
    fn should_end_a_safe_stretch_with_the_outer_one() {
        let _one = ONE_AT_A_TIME.lock();
        mutator(|| {
            assert!(!is_safe());
            let outer = Safe::enter();
            assert!(is_safe());
            drop(Safe::enter());
            assert!(is_safe());
            drop(outer);
            assert!(!is_safe());
        })
        .join()
        .unwrap();
    }
}
