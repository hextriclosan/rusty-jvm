//! Cooperative safepoints: how a thread gets another one, or all of them, to hold still.
//!
//! Two things need that: a garbage collection, for which the whole heap has to keep still, and
//! reading another thread's call stack, which must not happen while that thread is
//! mid-instruction, changing its frames. For both, every thread that runs Java stops: the world,
//! as it is called, is stopped.
//!
//! No thread is ever stopped from outside. Each one stops itself, at a point where its state is
//! consistent, a safepoint, and puts on file what the one that asked needs to know: the
//! references it holds, its roots, and where each of its frames is. Only data a thread collected
//! of itself ever crosses threads, never a pointer into another thread's frames. The one thing
//! the world reads of a thread by itself is the table of the local references its native code holds, which thread and world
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
//! | safe    | is blocked, is in native code that is none  | stays away from it; its roots and |
//! |         | of the VM's, or waits for the world to start | frames are on file                |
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
//! what the safe state is for: it has put its roots and its frames on file before blocking and
//! touches nothing until it is back, so the world counts as stopped with it still blocked. If it
//! comes back while the world is stopped, it waits for the world to start before it runs again.
//!
//! # Stopping the world
//!
//! [`stop_the_world`] asks every mutator to stop and returns once none is running, with the roots
//! they all put on file. The world starts again when what it returned is dropped. One stop happens
//! at a time; a thread that asks for a second one is safe while it waits for its turn, like any
//! other thread that waits. The stops take their turns in the order in which they were asked
//! for: a thread that stops the world again and again does not go before one that waits.
//!
//! A thread that wants to run again while the world is stopped is *held back* until it starts.
//! The next stop waits for every such thread to have gone on: a thread that stops the world
//! again and again, as one that collects in a loop does, would otherwise be back before a thread
//! that it held back has woken up, each time, and that thread would never run. A thread that
//! is held back needs nothing but the lock of the world to go on, so the wait for it is short.
//! One that came back with a lock ([`wait`], [`lock`]) gives the lock up while it is held back,
//! and takes it again when it runs.
//!
//! # What VM code has to do
//!
//! - **Whatever may block goes in [`blocking`]**: a read from a pipe, a sleep, a join. Whatever
//!   waits on a condition variable uses [`wait`] or [`wait_for`]. A thread that blocks while
//!   running keeps the world from ever stopping.
//! - **A lock whose holder may run Java while holding it is taken with [`lock`]**: its
//!   holder can be stopped at a poll with the lock still held, and a thread that waited for the
//!   lock while running would then wait forever, with the world never stopped and so never
//!   started again.
//! - **A safe thread stays away from the heap and runs no Java.** What goes in [`blocking`] is
//!   host work only: copy what it needs out of the heap before, and put its results in after.
//! - **Native code that is none of the VM's own runs [`in_native`]**, and every function it can
//!   call of the VM starts with [`in_vm`]. Such code may block, or just take its time, without
//!   the VM knowing; and all it knows of the heap is the references it was handed, which the
//!   frame of its call and the local references of the thread hold.
//! - **No lock that whoever stops the world may need is held across any of the above**: not a
//!   lock on a part of the heap, above all.

use crate::vm::error::Result;
use crate::vm::jni::handles;
use crate::vm::jni::java_thread::{FramesOnFile, InFlight, JavaThread};
use crate::vm::jni::local_frames::LocalFrames;
use crate::vm::stack::stack_frames_util::{FramePlace, StackElement, StackFramesUtil};
use crate::vm::threads;
use parking_lot::{
    Condvar, Mutex, MutexGuard, ReentrantMutex, ReentrantMutexGuard, WaitTimeoutResult,
};
use std::cell::Cell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

/// Per-thread safepoint state. Held both in the thread's `JavaThread`, for polling, and by the
/// [`World`], for whoever asks the thread to stop.
///
/// Its layout is fixed, for compiled code that reads it (`docs/jit.md` §4.6).
#[repr(C)]
pub(crate) struct Safepoint {
    /// Whether the thread is asked to stop at its next poll.
    requested: AtomicBool,
    /// How far up its stacks the thread may go by a call that compiled code makes, in the numbers of
    /// `thread_stack::limit_of_calls_by_code`. It is [`NO_CALLS`] while the VM has to see the calls of
    /// the thread, because it is asked to stop or has to look at the heap: one look at this number
    /// tells a call everything that can be in its way.
    limit_of_calls: AtomicI64,
    /// What the limit is while the VM has to see no call.
    usual_limit: AtomicI64,
}

/// The limit that every call is past.
const NO_CALLS: i64 = i64::MIN;

impl Safepoint {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            requested: AtomicBool::new(false),
            limit_of_calls: AtomicI64::new(NO_CALLS),
            usual_limit: AtomicI64::new(NO_CALLS),
        })
    }

    /// Where the limit of the calls by compiled code is, in bytes from the flag that
    /// [`Self::requested_flag`] gives.
    pub(crate) const USUAL_LIMIT_AT: usize =
        std::mem::offset_of!(Safepoint, usual_limit) - std::mem::offset_of!(Safepoint, requested);
    pub(crate) const LIMIT_OF_CALLS_AT: usize = std::mem::offset_of!(Safepoint, limit_of_calls)
        - std::mem::offset_of!(Safepoint, requested);

    /// Tells how far up its stacks this thread may go by the calls of compiled code.
    pub(crate) fn set_limit_of_calls(&self, limit: i64) {
        self.usual_limit.store(limit, Ordering::SeqCst);
        self.let_code_call();
    }

    /// Has the VM make the next calls of this thread: the thread has to look at the heap at its
    /// next poll.
    pub(crate) fn let_no_code_call(&self) {
        self.limit_of_calls.store(NO_CALLS, Ordering::SeqCst);
    }

    /// Lets compiled code make the calls of the thread by itself again, unless it is asked to stop.
    pub(crate) fn let_code_call(&self) {
        let usual = self.usual_limit.load(Ordering::SeqCst);
        self.limit_of_calls.store(usual, Ordering::SeqCst);
        // whoever asked the thread to stop meanwhile wrote the flag before the limit
        if self.requested.load(Ordering::SeqCst) {
            self.let_no_code_call();
        }
    }

    /// Where the flag is that says that the thread was asked to stop: a byte that is zero for
    /// as long as it was not. Compiled code reads it there at a branch backward, where
    /// [`Self::poll`] reads it for the interpreter. It is there for as long as the thread
    /// holds its safepoint.
    pub(crate) fn requested_flag(&self) -> *const u8 {
        self.requested.as_ptr().cast()
    }

    /// Whether the thread was asked to stop, as its flag says now. Compiled code that found a
    /// reason to call the VM at a poll asks for it: a thread that was asked to stop does so
    /// at once.
    pub(crate) fn asked_to_stop(&self) -> bool {
        self.requested.load(Ordering::Relaxed)
    }

    /// Sets the flag of a safepoint that is nobody's, for a unit test of the poll of compiled
    /// code: the code then takes its thread for one that was asked to stop.
    #[cfg(test)]
    pub(crate) fn ask_to_stop_for_a_test(&self) {
        self.request();
    }

    /// Cheap check run by the interpreter; no-op unless the thread was asked to stop. `Relaxed` is
    /// enough: the flag is only a wake-up hint, and what follows is synchronized by mutexes — a
    /// slightly delayed observation just means whoever asked waits a touch longer.
    #[inline]
    pub(crate) fn poll(&self) {
        if self.requested.load(Ordering::Relaxed) {
            self.reach();
        }
    }

    /// Slow path: stay safe for as long as the world is stopped. Leaving the state, when it is
    /// dropped, is what waits for the world to start.
    #[cold]
    fn reach(&self) {
        drop(Safe::enter());
    }

    fn request(&self) {
        self.requested.store(true, Ordering::SeqCst);
        self.let_no_code_call();
    }

    fn withdraw(&self) {
        self.requested.store(false, Ordering::SeqCst);
        self.let_code_call();
    }
}

/// What a thread puts on file when it becomes safe, for whoever stops the world to read.
#[derive(Default)]
struct OnFile {
    /// The references the thread holds, but for the local ones of its native code. Those of its
    /// frames come first.
    roots: Vec<i32>,
    /// How many of the roots are those of its frames.
    of_frames: usize,
    /// Where each of its frames is, oldest first.
    places: Vec<FramePlace>,
    /// The objects whose monitors its frames hold, each with the index of its frame.
    monitors: Vec<(usize, i32)>,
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
    /// What the thread put on file when it became safe; `None` says that it is running.
    on_file: Option<OnFile>,
    /// Whether the thread waits for the world to start, to run again: it found the world
    /// stopped when what made it safe was over. The next stop of the world waits for it to
    /// have gone on.
    held_back: bool,
}

/// Every thread that runs Java, and whether they may.
#[derive(Default)]
struct World {
    mutators: HashMap<u64, Mutator>,
    next_id: u64,
    /// Whether the world is stopped or about to be: no thread may start to run Java, or go back
    /// to it.
    stopped: bool,
    /// The turn that the next thread gets that asks to stop the world, and the turn that is
    /// served: the stops happen in the order in which they were asked for.
    next_turn: u64,
    turn: u64,
}

static WORLD: LazyLock<Mutex<World>> = LazyLock::new(Mutex::default);
/// Signalled whenever a mutator becomes safe or goes, and when the world starts again.
static WORLD_CHANGED: Condvar = Condvar::new();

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
            locals: None,
            on_file: Some(OnFile::default()),
            held_back: false,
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
    /// Puts the roots and the frames of the current thread on file and makes it safe.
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

    /// Ends the stretch with the lock behind `guard` held: the lock of a condition, which its
    /// holders keep for a moment and never across a stop of the world, so that a thread that
    /// runs takes it with a plain `lock()`.
    ///
    /// The lock is given up for as long as the thread is held back: whoever stopped the world
    /// may need it, and a thread that kept it would be holding it without being back. When
    /// the world starts, the thread runs, and takes the lock again as any thread that runs.
    fn leave_holding<T>(mut self, guard: &mut MutexGuard<'_, T>) {
        if let Some(id) = self.id.take() {
            if try_leave(id).is_none() {
                MutexGuard::unlocked(guard, || {
                    leave(id);
                });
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

/// Puts the roots and the frames of the current thread, `id`, which is running, on file and makes
/// it safe.
fn make_safe(id: u64) {
    make_safe_with(id, JavaThread::frames_for_file());
}

/// [`make_safe`] for a thread whose frames are as `frames` has them, as the caller knows without
/// looking.
fn make_safe_with(id: u64, frames: FramesOnFile) {
    let on_file = OnFile {
        of_frames: frames.roots.len(),
        roots: JavaThread::roots(frames.roots),
        places: frames.places,
        monitors: frames.monitors,
    };
    mutator_of(&mut WORLD.lock(), id).on_file = Some(on_file);
    IS_SAFE.set(true);
    WORLD_CHANGED.notify_all();
}

/// Makes the thread `id` running, unless the world is stopped. If it did, returns what the
/// thread had on file.
fn try_leave(id: u64) -> Option<OnFile> {
    let mut world = WORLD.lock();
    if world.stopped {
        return None;
    }
    Some(run_again(&mut world, id))
}

/// Makes the thread `id` running, once the world is not stopped. Returns what the thread
/// had on file.
///
/// A thread that finds the world stopped is held back, and the world knows it as such until it
/// runs: it goes on as soon as the world starts, under the lock it woke up with, and no stop
/// gets in before it ([`stop_the_world`]).
fn leave(id: u64) -> OnFile {
    let mut world = WORLD.lock();
    if world.stopped {
        mutator_of(&mut world, id).held_back = true;
        while world.stopped {
            WORLD_CHANGED.wait(&mut world);
        }
        mutator_of(&mut world, id).held_back = false;
        // for whoever waits to stop the world next
        WORLD_CHANGED.notify_all();
    }
    run_again(&mut world, id)
}

/// The thread `id` as `world` knows it.
fn mutator_of(world: &mut World, id: u64) -> &mut Mutator {
    world
        .mutators
        .get_mut(&id)
        .expect("an attached thread is known to the world")
}

/// Makes the current thread, `id`, running in `world`, which is not stopped. Returns what
/// the thread had on file.
fn run_again(world: &mut World, id: u64) -> OnFile {
    let on_file = mutator_of(world, id).on_file.take();
    IS_SAFE.set(false);
    on_file.unwrap_or_default()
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
/// can. The frames are not gone through again: the frames of a thread do not change
/// while it is in native code, whatever that code calls, since the Java it has the VM run
/// meanwhile runs in frames of its own, which are gone by the time it is back. And what the VM
/// noted as in flight during the stretch is forgotten, as an interpreter loop forgets it between
/// two instructions: what native code keeps of a call, it keeps by a local reference, which the
/// world reads for itself.
///
/// For a thread that was running anyway it is nothing at all.
pub(crate) struct InVm {
    /// For a thread this made running: the thread, its frames as it had them on file, and the
    /// objects in flight on it from here on.
    resume: Option<(u64, FramesOnFile, InFlight)>,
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
        let mut on_file = leave(id);
        on_file.roots.truncate(on_file.of_frames);
        let frames = FramesOnFile {
            roots: on_file.roots,
            places: on_file.places,
            monitors: on_file.monitors,
        };
        (id, frames, JavaThread::in_flight())
    });
    InVm {
        resume,
        _not_send: PhantomData,
    }
}

impl Drop for InVm {
    fn drop(&mut self) {
        if let Some((id, frames, in_flight)) = self.resume.take() {
            in_flight.release();
            make_safe_with(id, frames);
        }
    }
}

/// `cv.wait(guard)`, with the current thread safe for as long as it waits. As with any wait on a
/// condition variable, what was waited for may not hold when this returns.
///
/// The lock of `guard` is one that no thread keeps across a stop of the world, across Java or
/// while it is safe: a thread that comes back from the wait while the world is stopped gives
/// the lock up, and takes it again with a plain `lock()` when it runs.
pub(crate) fn wait<T>(cv: &Condvar, guard: &mut MutexGuard<'_, T>) {
    let safe = Safe::enter();
    cv.wait(guard);
    safe.leave_holding(guard);
}

/// `cv.wait_for(guard, timeout)`, with the current thread safe for as long as it waits. The lock
/// of `guard` is as that of [`wait`].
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
///
/// A thread that gets the lock while the world is stopped gives it up again: whoever stopped
/// the world may need it. It is held back until the world starts, runs, and takes the lock if
/// it is free then. If another thread has it by then, the thread waits for it anew, safe: it
/// never waits for the lock while it runs.
pub(crate) fn lock<T>(mutex: &ReentrantMutex<T>) -> ReentrantMutexGuard<'_, T> {
    // taken at once by the thread that holds it already
    if let Some(guard) = mutex.try_lock() {
        return guard;
    }
    let Some(id) = MUTATOR.get().filter(|_| !IS_SAFE.get()) else {
        return mutex.lock();
    };
    loop {
        make_safe(id);
        let guard = mutex.lock();
        if try_leave(id).is_some() {
            return guard;
        }
        drop(guard);
        leave(id);
        if let Some(guard) = mutex.try_lock() {
            return guard;
        }
    }
}

/// The world, stopped: every thread that runs Java is safe, and stays safe until this is dropped.
pub(crate) struct StoppedWorld {
    /// Every reference the threads of the world hold, the `java.lang.Thread` of each included.
    roots: Vec<i32>,
    /// What keeps the thread that stopped the world safe with the others. Its roots are on file
    /// like theirs, and it runs again once the world has started.
    _safe: Safe,
}

/// What a thread of a stopped world holds by itself, and where it is.
pub(crate) struct StoppedThread {
    /// The `java.lang.Thread`, zero for a thread that has none yet.
    pub(crate) thread_ref: i32,
    /// The references it holds, those of its native code among them.
    pub(crate) roots: Vec<i32>,
    /// Where each of its frames is, the oldest first.
    pub(crate) frames: Vec<FramePlace>,
}

impl StoppedWorld {
    /// The threads of the world, in no order.
    pub(crate) fn threads(&self) -> Vec<StoppedThread> {
        let world = WORLD.lock();
        let threads = world.mutators.values().map(|mutator| {
            let on_file = mutator.on_file.as_ref();
            let mut roots = on_file.map_or_else(Vec::new, |on_file| on_file.roots.clone());
            if let Some(locals) = &mutator.locals {
                roots.extend(locals.lock().targets());
            }
            StoppedThread {
                thread_ref: mutator.thread_ref,
                roots,
                frames: on_file.map_or_else(Vec::new, |on_file| on_file.places.clone()),
            }
        });
        threads.collect()
    }

    /// Every object the threads of the world keep alive.
    pub(crate) fn roots(&self) -> &[i32] {
        &self.roots
    }

    /// Where each frame of the thread `thread_ref` is the `java.lang.Thread` of is, oldest first:
    /// none for a thread that is not up yet. `None` if the world has no such thread.
    fn frames_of(&self, thread_ref: i32) -> Option<Vec<FramePlace>> {
        let world = WORLD.lock();
        let mut mutators = world.mutators.values();
        let mutator = mutators.find(|mutator| mutator.thread_ref == thread_ref)?;
        mutator
            .on_file
            .as_ref()
            .map(|on_file| on_file.places.clone())
    }

    /// The objects whose monitors the frames of the thread hold, in the order they got them, each
    /// with the index of its frame among [`frames_of`](Self::frames_of) it.
    fn monitors_of(&self, thread_ref: i32) -> Vec<(usize, i32)> {
        let world = WORLD.lock();
        let mut mutators = world.mutators.values();
        let mutator = mutators.find(|mutator| mutator.thread_ref == thread_ref);
        let on_file = mutator.and_then(|mutator| mutator.on_file.as_ref());
        on_file.map_or_else(Vec::new, |on_file| on_file.monitors.clone())
    }
}

impl Drop for StoppedWorld {
    fn drop(&mut self) {
        let mut world = WORLD.lock();
        world.stopped = false;
        world.turn += 1;
        for safepoint in world.mutators.values().filter_map(|m| m.safepoint.as_ref()) {
            safepoint.withdraw();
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
    // One stop at a time, each in its turn, and none before the threads that the last one held
    // back have gone on. They need nothing but the lock of the world for that, so the wait
    // for them is a short one.
    let turn = world.next_turn;
    world.next_turn += 1;
    while world.stopped
        || world.turn != turn
        || world.mutators.values().any(|mutator| mutator.held_back)
    {
        WORLD_CHANGED.wait(&mut world);
    }
    world.stopped = true;
    for safepoint in world.mutators.values().filter_map(|m| m.safepoint.as_ref()) {
        safepoint.request();
    }
    while world.mutators.values().any(|m| m.on_file.is_none()) {
        WORLD_CHANGED.wait(&mut world);
    }
    let mut roots = Vec::new();
    for mutator in world.mutators.values() {
        roots.push(mutator.thread_ref);
        roots.extend(mutator.on_file.iter().flat_map(|on_file| &on_file.roots));
        if let Some(locals) = &mutator.locals {
            roots.extend(locals.lock().targets());
        }
    }
    roots.retain(|reference| *reference != 0);
    drop(world);
    StoppedWorld { roots, _safe: safe }
}

/// Has `look` look at each live thread while the world is stopped, and returns what it gives: all of
/// them as they are at one moment. It gets the `java.lang.Thread`, where the frames of the thread
/// are, the oldest first, and the objects whose monitors they hold, each with the index of its frame.
///
/// `look` may read the heap, as the collector does. It runs no Java, makes no object and waits for
/// nothing. A reference that it keeps is a number and no more: nothing holds the object.
pub(crate) fn look_at_the_threads<R>(
    mut look: impl FnMut(i32, Vec<FramePlace>, Vec<(usize, i32)>) -> R,
) -> Vec<R> {
    let world = stop_the_world();
    let threads = threads::live_threads().into_iter();
    let threads = threads.map(|thread_ref| {
        let frames = world.frames_of(thread_ref).unwrap_or_default();
        look(thread_ref, frames, world.monitors_of(thread_ref))
    });
    threads.collect()
}

/// The stack of the thread `thread_ref` is the `java.lang.Thread` of, newest frame first and
/// `max_depth` frames at most, whatever the thread does: it runs, or is blocked. `None` if no such
/// thread runs Java.
///
/// The world is stopped only for as long as it takes to copy the places of the frames. What they
/// are places of is there for as long as the VM runs, and is looked at when the world runs again.
pub(crate) fn dump_stack(thread_ref: i32, max_depth: usize) -> Result<Option<Vec<StackElement>>> {
    let places = stop_the_world().frames_of(thread_ref);
    places
        .map(|places| StackFramesUtil::elements_at(places.into_iter().rev(), max_depth))
        .transpose()
}

/// [`dump_stack`] with every frame, those too that other stack traces leave out, and with the
/// objects whose monitors the frames hold, each with the index of the frame in the stack trace,
/// from the newest frame and the last monitor of it on.
///
/// The calling thread is in a native method of the VM, and gets a local reference to each of these
/// objects: from the moment the world runs again, the thread that holds the monitor may let go of
/// the object.
pub(crate) fn dump_stack_with_monitors(
    thread_ref: i32,
    max_depth: usize,
) -> Option<(Vec<StackElement>, Vec<(usize, i32)>)> {
    let world = stop_the_world();
    let places = world.frames_of(thread_ref)?;
    let monitors = world.monitors_of(thread_ref);
    for (_, monitor) in &monitors {
        handles::new_local(*monitor);
    }
    drop(world);

    let newest = places.len().saturating_sub(1);
    let monitors = monitors.into_iter().rev();
    let monitors = monitors.map(|(frame, monitor)| (newest - frame, monitor));
    let monitors = monitors.filter(|(depth, _)| *depth < max_depth).collect();
    let places = places.into_iter().rev().take(max_depth);
    let elements = places.map(StackElement::at);
    Some((elements.collect(), monitors))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::jni::handles;
    use crate::vm::stack::slot::Slot;
    use crate::vm::stack::stack_frame::{ExceptionTable, FrameMethod, StackFrame, StackFrames};
    use std::collections::BTreeMap;
    use std::sync::atomic::AtomicUsize;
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
        assert!(!safepoint.asked_to_stop());
        safepoint.ask_to_stop_for_a_test();
        // SAFETY: as above.
        assert_ne!(unsafe { flag.read() }, 0);
        assert!(safepoint.asked_to_stop());
    }

    /// Compiled code compares how far up its stacks the thread is with one number: every call is past
    /// it while the thread is asked to stop, or has to look at the heap.
    #[test]
    fn should_have_every_call_past_the_limit_while_the_vm_has_to_see_the_calls() {
        let safepoint = Safepoint::new();
        let flag = safepoint.requested_flag();
        let limit = || {
            let at = flag.wrapping_add(Safepoint::LIMIT_OF_CALLS_AT);
            // SAFETY: a field of the safepoint, which lives to the end of the test.
            unsafe { at.cast::<i64>().read() }
        };
        assert_eq!(limit(), NO_CALLS);
        safepoint.set_limit_of_calls(100);
        assert_eq!(limit(), 100);
        safepoint.request();
        assert_eq!(limit(), NO_CALLS);
        // what the thread does for itself meanwhile does not take the request back
        safepoint.let_code_call();
        safepoint.set_limit_of_calls(200);
        assert_eq!(limit(), NO_CALLS);
        safepoint.withdraw();
        assert_eq!(limit(), 200);

        safepoint.let_no_code_call();
        assert_eq!(limit(), NO_CALLS);
        assert!(!safepoint.asked_to_stop());
        safepoint.let_code_call();
        assert_eq!(limit(), 200);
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

    fn frame_of(method_name: &str) -> StackFrame {
        let method = FrameMethod::new(
            Arc::new(method_name.to_string()),
            Arc::new("Test".to_string()),
            0,
            0,
            Arc::new(Vec::new()),
            Arc::new(BTreeMap::new()),
            Arc::new(ExceptionTable::new(Vec::new())),
        );
        StackFrame::new(method.kept())
    }

    /// Whoever wants the stack of a thread gets it from what the thread put on file, however long
    /// the thread stays blocked: there is nothing it waits for.
    #[test]
    fn should_give_the_stack_of_a_blocked_thread() {
        let _one = ONE_AT_A_TIME.lock();
        // no object of the heap has it, and the world only tells its threads apart by it
        const THREAD: i32 = 4711;
        let (release, released) = mpsc::channel::<()>();
        let (blocked, is_blocked) = mpsc::channel();
        let announced = announce(THREAD);
        // a thread that is not up yet has a stack, with nothing on it
        assert_eq!(dump_stack(THREAD, 10).unwrap().map(|s| s.len()), Some(0));

        let worker = thread::spawn(move || {
            let _attached = attach(Some(announced));
            let mut frames = StackFrames::new(["outer:()V", "inner:()V"].map(frame_of).into());
            let _segment = JavaThread::register_stack_frames(&mut frames);
            blocking(|| {
                blocked.send(()).unwrap();
                released.recv().unwrap();
            });
        });
        is_blocked.recv().unwrap();

        let world = stop_the_world();
        let names = |places: Vec<FramePlace>| {
            let names = places.iter().map(FramePlace::method_name);
            names.map(ToString::to_string).collect::<Vec<_>>()
        };
        assert_eq!(
            world.frames_of(THREAD).map(names),
            Some(vec!["outer:()V".to_string(), "inner:()V".to_string()])
        );
        assert!(world.frames_of(THREAD + 1).is_none());
        drop(world);

        release.send(()).unwrap();
        worker.join().unwrap();
        // it is gone, and its stack with it
        assert!(dump_stack(THREAD, 10).unwrap().is_none());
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
            let roots = JavaThread::roots(Vec::new());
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
    fn should_stop_the_world_in_the_order_in_which_it_was_asked_for() {
        let _one = ONE_AT_A_TIME.lock();
        let order = Arc::new(Mutex::new(Vec::new()));
        let (stopped, is_stopped) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let worker = {
            let order = Arc::clone(&order);
            mutator(move || {
                let world = stop_the_world();
                stopped.send(()).unwrap();
                released.recv().unwrap();
                // the world starts, and the thread asks for the next stop at once, before
                // the one that waits has woken up
                drop(world);
                let _world = stop_the_world();
                order.lock().push("the thread that stops again and again");
            })
        };
        is_stopped.recv().unwrap();
        let asked_before = WORLD.lock().next_turn;
        let releaser = thread::spawn(move || {
            // once this thread has asked for its stop, and waits for the one under way
            while WORLD.lock().next_turn == asked_before {
                thread::yield_now();
            }
            release.send(()).unwrap();
        });

        // it asked first, and goes first
        let world = stop_the_world();
        order.lock().push("the thread that waited");
        drop(world);
        worker.join().unwrap();
        releaser.join().unwrap();
        assert_eq!(
            *order.lock(),
            [
                "the thread that waited",
                "the thread that stops again and again"
            ]
        );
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

    /// Whether the world holds back the thread `id`: it waits for the world to start, to run.
    fn is_held_back(id: u64) -> bool {
        WORLD
            .lock()
            .mutators
            .get(&id)
            .is_some_and(|mutator| mutator.held_back)
    }

    #[test]
    fn should_let_a_thread_that_it_held_back_run_before_the_world_stops_again() {
        let _one = ONE_AT_A_TIME.lock();
        let rounds = Arc::new(AtomicUsize::new(0));
        let done = Arc::new(AtomicBool::new(false));
        let (known_as, is_known_as) = mpsc::channel();
        let worker = {
            let (rounds, done) = (Arc::clone(&rounds), Arc::clone(&done));
            mutator(move || {
                known_as.send(MUTATOR.get().unwrap()).unwrap();
                // safe and running in turn, as a thread that sleeps a little or calls the VM
                // from native code again and again
                while !done.load(Ordering::SeqCst) {
                    drop(Safe::enter());
                    rounds.fetch_add(1, Ordering::SeqCst);
                }
            })
        };
        let worker_id = is_known_as.recv().unwrap();

        let mut world = stop_the_world();
        for _ in 0..200 {
            // the thread got to the end of a safe stretch, and waits for the world to start
            while !is_held_back(worker_id) {
                thread::yield_now();
            }
            let before = rounds.load(Ordering::SeqCst);
            // The world starts and is stopped again at once, before the thread has woken up.
            // The new stop waits for the thread to have gone on: it did a round at the least.
            drop(world);
            world = stop_the_world();
            assert!(rounds.load(Ordering::SeqCst) > before);
        }
        done.store(true, Ordering::SeqCst);
        drop(world);
        worker.join().unwrap();
        assert!(!is_held_back(worker_id));
    }

    #[test]
    fn should_let_a_thread_that_waited_on_a_condition_run_before_the_world_stops_again() {
        let _one = ONE_AT_A_TIME.lock();
        let rounds = Arc::new(AtomicUsize::new(0));
        let done = Arc::new(AtomicBool::new(false));
        let (known_as, is_known_as) = mpsc::channel();
        let worker = {
            let (rounds, done) = (Arc::clone(&rounds), Arc::clone(&done));
            mutator(move || {
                known_as.send(MUTATOR.get().unwrap()).unwrap();
                // a wait of a millisecond with a lock of its own, again and again, as a thread
                // that sleeps a little has
                let (mutex, cv) = (Mutex::new(()), Condvar::new());
                let mut guard = mutex.lock();
                while !done.load(Ordering::SeqCst) {
                    wait_for(&cv, &mut guard, Duration::from_millis(1));
                    rounds.fetch_add(1, Ordering::SeqCst);
                }
            })
        };
        let worker_id = is_known_as.recv().unwrap();

        let mut world = stop_the_world();
        for _ in 0..100 {
            // its wait is over with the world stopped: it gave its lock up, and is held back
            while !is_held_back(worker_id) {
                thread::yield_now();
            }
            let before = rounds.load(Ordering::SeqCst);
            // the world starts and is stopped again at once: the thread went on meanwhile,
            // with its lock taken again
            drop(world);
            world = stop_the_world();
            assert!(rounds.load(Ordering::SeqCst) > before);
        }
        done.store(true, Ordering::SeqCst);
        drop(world);
        worker.join().unwrap();
    }

    #[test]
    fn should_wait_for_a_lock_anew_when_another_thread_took_it_while_the_world_was_stopped() {
        let _one = ONE_AT_A_TIME.lock();
        let mutex = Arc::new(ReentrantMutex::new(()));
        let held = mutex.lock();
        let (known_as, is_known_as) = mpsc::channel();
        let (taken, was_taken) = mpsc::channel();
        let worker = {
            let mutex = Arc::clone(&mutex);
            mutator(move || {
                known_as.send(MUTATOR.get().unwrap()).unwrap();
                let _guard = lock(&mutex);
                assert!(!is_safe());
                taken.send(()).unwrap();
            })
        };
        let worker_id = is_known_as.recv().unwrap();

        // The thread gets the lock while the world is stopped. It gives the lock up, as
        // whoever stopped the world may need it, and is held back.
        let world = stop_the_world();
        drop(held);
        while !is_held_back(worker_id) {
            thread::yield_now();
        }
        let held = mutex
            .try_lock_for(Duration::from_secs(5))
            .expect("the lock is given up while the thread is held back");
        // The world starts, and the thread runs: the lock is not free, and it waits for it
        // safe again. So the one that holds the lock can stop the world once more, and the
        // thread has the lock only when it is given up.
        drop(world);
        drop(stop_the_world());
        assert!(was_taken.try_recv().is_err());
        drop(held);
        was_taken.recv().unwrap();
        worker.join().unwrap();
    }

    #[test]
    fn should_wait_safe_for_a_lock_that_is_held() {
        let _one = ONE_AT_A_TIME.lock();
        let mutex = Arc::new(ReentrantMutex::new(()));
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
