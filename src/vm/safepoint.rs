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
//! never a pointer into another thread's frames. The one thing the world reads of a thread by
//! itself is the table of the local references its native code holds, which thread and world
//! share for that: native code changes it at every call it makes into the VM, far too often to
//! hand it over each time.
//!
//! # The two states of a thread
//!
//! A thread that runs Java, a *mutator*, is in one of two states, and only ever changes its own:
//!
//! | State   | The thread                                  | The heap                          |
//! |---------|---------------------------------------------|-----------------------------------|
//! | running | interprets bytecode or runs VM code         | may read and write it             |
//! | safe    | is blocked, is in native code that is none  | stays away from it, roots on file |
//! |         | of the VM's, or waits for the world to start |                                   |
//!
//! | From    | To      | When                                                              |
//! |---------|---------|-------------------------------------------------------------------|
//! | (new)   | safe    | its parent [`announce`]s it, with its `Thread` object as its root |
//! | safe    | running | it [`attach`]es itself, what it was blocked in is over, or native |
//! |         |         | code returns or calls a function of the VM ([`in_vm`]); in every  |
//! |         |         | case only once the world is not stopped                           |
//! | running | safe    | it starts a [`blocking`] operation, a [`wait`] or the wait for a  |
//! |         |         | [`lock`], calls native code that is none of the VM's              |
//! |         |         | ([`in_native`]), or finds at a [`poll`](Safepoint::poll) that it  |
//! |         |         | was asked to stop                                                 |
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
//! - **Native code that is none of the VM's own runs [`in_native`]**, and every function it can
//!   call of the VM starts with [`in_vm`]. Such code may block, or just take its time, without
//!   the VM knowing; and all it knows of the heap is the references it was handed, which the
//!   frame of its call and the local references of the thread hold.
//! - **No lock that whoever stops the world may need is held across any of the above**: not a
//!   lock on a part of the heap, above all.

use crate::vm::jni::java_thread::{InFlight, JavaThread};
use crate::vm::jni::local_frames::LocalFrames;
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

    /// Where the flag is that says that the thread was asked to stop: a byte that is zero for
    /// as long as it was not. Compiled code reads it there at a branch backward, where
    /// [`Self::poll`] reads it for the interpreter. It is there for as long as the thread
    /// holds its safepoint.
    pub(crate) fn requested_flag(&self) -> *const u8 {
        self.requested.as_ptr()
    }

    /// Sets the flag of a safepoint that is nobody's, for a unit test of the poll of compiled
    /// code: the code then takes its thread for one that was asked to stop.
    #[cfg(test)]
    pub(crate) fn ask_to_stop_for_a_test(&self) {
        self.requested.store(STOP, Ordering::Relaxed);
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
    /// The local references of the thread's native code, `None` until the thread itself is up.
    /// What they refer to is read off them when the world is stopped: the thread changes them
    /// only while it is running.
    locals: Option<Arc<Mutex<LocalFrames>>>,
    /// The other references the thread held when it became safe; `None` says that it is
    /// running.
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
    /// How many of the roots the current thread has on file are those of its frames, which come
    /// first.
    static FRAME_ROOTS: Cell<usize> = const { Cell::new(0) };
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
            locals: None,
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
    {
        let mut world = WORLD.lock();
        let mutator = world
            .mutators
            .get_mut(&id)
            .expect("a thread attaches as it was announced");
        mutator.safepoint = Some(JavaThread::safepoint());
        mutator.locals = Some(JavaThread::jni_locals());
    }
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
            make_safe(id);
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
            while try_leave(id).is_none() {
                MutexGuard::unlocked(guard, wait_for_the_world);
            }
        }
    }

    /// [`leave_holding`](Safe::leave_holding) for a reentrant lock, taken once.
    fn leave_holding_reentrant<T>(mut self, guard: &mut ReentrantMutexGuard<'_, T>) {
        if let Some(id) = self.id.take() {
            while try_leave(id).is_none() {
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

/// Puts the roots of the current thread, `id`, which is running, on file and makes it safe.
fn make_safe(id: u64) {
    make_safe_with(id, JavaThread::frame_roots());
}

/// [`make_safe`] for a thread whose frames hold `of_frames`, as the caller knows without looking.
fn make_safe_with(id: u64, of_frames: Vec<i32>) {
    FRAME_ROOTS.set(of_frames.len());
    let roots = JavaThread::roots(of_frames);
    WORLD
        .lock()
        .mutators
        .get_mut(&id)
        .expect("an attached thread is known to the world")
        .roots = Some(roots);
    IS_SAFE.set(true);
    WORLD_CHANGED.notify_all();
}

/// Makes the thread `id` running, unless the world is stopped. If it did, returns the roots the
/// thread had on file.
fn try_leave(id: u64) -> Option<Vec<i32>> {
    let mut world = WORLD.lock();
    if world.stopped {
        return None;
    }
    let roots = world
        .mutators
        .get_mut(&id)
        .expect("an attached thread is known to the world")
        .roots
        .take();
    IS_SAFE.set(false);
    Some(roots.unwrap_or_default())
}

/// Makes the thread `id` running, once the world is not stopped. Returns the roots the thread
/// had on file.
fn leave(id: u64) -> Vec<i32> {
    loop {
        match try_leave(id) {
            Some(roots) => return roots,
            None => wait_for_the_world(),
        }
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

/// Runs `code`, native code that is none of the VM's own, with the current thread safe.
///
/// Such code may block, or take as long as it likes, and tells the VM nothing of it: the world
/// stops without it. It has no way to the heap but the functions the VM gives it, each of which
/// gets the thread running again for as long as it takes ([`in_vm`]), and no reference but those
/// it was handed, which the frame of its call and the local references of the thread hold.
pub(crate) fn in_native<T>(code: impl FnOnce() -> T) -> T {
    let _safe = Safe::enter();
    code()
}

/// A stretch of time in which a thread that native code made safe is running again: from
/// [`in_vm`] until this is dropped, which makes it safe as it was, with its roots on file anew.
///
/// Native code calls into the VM all the time, so the end of the stretch does as little as it
/// can. The roots of the frames are not looked up again: the frames of a thread do not change
/// while it is in native code, whatever that code calls, since the Java it has the VM run
/// meanwhile runs in frames of its own, which are gone by the time it is back. And what the VM
/// noted as in flight during the stretch is forgotten, as an interpreter loop forgets it between
/// two instructions: what native code keeps of a call, it keeps by a local reference, which the
/// world reads for itself.
///
/// For a thread that was running anyway it is nothing at all.
pub(crate) struct InVm {
    /// For a thread this made running: the thread, the roots of its frames, and the objects in
    /// flight on it from here on.
    resume: Option<(u64, Vec<i32>, InFlight)>,
    _not_send: PhantomData<Rc<()>>,
}

impl InVm {
    /// Whether this is what made the thread running: it was safe, as a thread in native code is.
    pub(crate) fn came_from_native(&self) -> bool {
        self.resume.is_some()
    }
}

/// Gets the current thread running for as long as what it returns lives, if it is safe: what a
/// function of the VM does first when native code may be what calls it ([`in_native`]). It waits
/// for the world to start, if it is stopped.
pub(crate) fn in_vm() -> InVm {
    let resume = MUTATOR.get().filter(|_| IS_SAFE.get()).map(|id| {
        let mut of_frames = leave(id);
        of_frames.truncate(FRAME_ROOTS.get());
        (id, of_frames, JavaThread::in_flight())
    });
    InVm {
        resume,
        _not_send: PhantomData,
    }
}

impl Drop for InVm {
    fn drop(&mut self) {
        if let Some((id, of_frames, in_flight)) = self.resume.take() {
            in_flight.release();
            make_safe_with(id, of_frames);
        }
    }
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
    roots: Vec<i32>,
    /// What keeps the thread that stopped the world safe with the others. Its roots are on file
    /// like theirs, and it runs again once the world has started.
    _safe: Safe,
}

impl StoppedWorld {
    /// Every object the threads of the world keep alive.
    pub(crate) fn roots(&self) -> &[i32] {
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
    let mut roots = Vec::new();
    for mutator in world.mutators.values() {
        roots.push(mutator.thread_ref);
        roots.extend(mutator.roots.iter().flatten());
        if let Some(locals) = &mutator.locals {
            roots.extend(locals.lock().targets());
        }
    }
    roots.retain(|reference| *reference != 0);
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
    use crate::vm::jni::handles;
    use crate::vm::stack::slot::Slot;
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::sync::mpsc;
    use std::thread;

    /// Compiled code reads the flag of a safepoint where it is: a byte that is zero until the
    /// thread is asked to stop.
    #[test]
    fn should_tell_where_the_flag_is_that_asks_the_thread_to_stop() {
        let safepoint = Safepoint::new();
        let flag = safepoint.requested_flag();
        // SAFETY: the flag is a byte of the safepoint, which lives to the end of the test.
        assert_eq!(unsafe { flag.read() }, 0);
        safepoint.ask_to_stop_for_a_test();
        // SAFETY: as above.
        assert_ne!(unsafe { flag.read() }, 0);
    }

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
    fn should_stop_the_world_with_a_thread_in_native_code() {
        let _one = ONE_AT_A_TIME.lock();
        let (release, released) = mpsc::channel::<()>();
        let (entered, has_entered) = mpsc::channel();
        let (called, has_called) = mpsc::channel();
        let worker = mutator(move || {
            in_native(|| {
                assert!(is_safe());
                entered.send(()).unwrap();
                released.recv().unwrap();
                // what native code calls of the VM runs with the thread running
                let in_vm = in_vm();
                assert!(!is_safe());
                called.send(()).unwrap();
                drop(in_vm);
                assert!(is_safe());
            });
            assert!(!is_safe());
        });
        has_entered.recv().unwrap();

        // the thread tells nobody what it does, and the world stops all the same
        let world = stop_the_world();

        // a call into the VM waits for the world to start
        release.send(()).unwrap();
        thread::sleep(Duration::from_millis(50));
        assert!(has_called.try_recv().is_err());
        drop(world);
        has_called.recv().unwrap();
        worker.join().unwrap();
    }

    #[test]
    fn should_keep_the_roots_of_a_thread_in_native_code_up_to_date() {
        let _one = ONE_AT_A_TIME.lock();
        let (proceed, may_proceed) = mpsc::channel::<()>();
        let (waiting, is_waiting) = mpsc::channel();
        let worker = mutator(move || {
            let _roots = JavaThread::hold_temp_roots(vec![Slot::Ref(51)]);
            in_native(|| {
                waiting.send(()).unwrap();
                may_proceed.recv().unwrap();
                {
                    let _in_vm = in_vm();
                    // what the VM makes for the call is in flight for as long as the call takes
                    JavaThread::hold_in_flight(52);
                    // and what native code keeps of it, it keeps by a reference of its own
                    handles::new_local(53);
                }
                waiting.send(()).unwrap();
                may_proceed.recv().unwrap();
            });
        });

        is_waiting.recv().unwrap();
        let world = stop_the_world();
        assert!(world.roots().contains(&51));
        assert!(!world.roots().contains(&53));
        drop(world);

        proceed.send(()).unwrap();
        is_waiting.recv().unwrap();
        let world = stop_the_world();
        assert!(world.roots().contains(&51));
        assert!(world.roots().contains(&53));
        assert!(!world.roots().contains(&52));
        drop(world);

        proceed.send(()).unwrap();
        worker.join().unwrap();
    }

    #[test]
    fn should_leave_a_running_thread_as_it_is_for_a_call_into_the_vm() {
        let _one = ONE_AT_A_TIME.lock();
        mutator(|| {
            JavaThread::hold_in_flight(61);
            {
                let _in_vm = in_vm();
                assert!(!is_safe());
                JavaThread::hold_in_flight(62);
            }
            // the VM called itself: what it noted for the call is its own business still
            assert!(!is_safe());
            let roots = JavaThread::roots(JavaThread::frame_roots());
            assert!(roots.contains(&61) && roots.contains(&62));
        })
        .join()
        .unwrap();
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
