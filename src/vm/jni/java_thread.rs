use crate::vm::error::ErrorKind::JniExceptionAlreadyPending;
use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::thread_stack;
use crate::vm::jni::jni_env::jni_native_interface;
use crate::vm::jni::local_frames::LocalFrames;
use crate::vm::safepoint::{self, Safepoint};
use crate::vm::stack::frame_stack::{FrameStack, Frames};
use crate::vm::stack::slot::Slot;
use crate::vm::stack::slot_stack::{Room, SlotStack};
use crate::vm::stack::stack_frame::{StackFrame, StackFrames};
use crate::vm::stack::stack_frames_util::FramePlace;
use jni_sys::{JNIEnv, JNINativeInterface_};
use parking_lot::Mutex;
use std::cell::{Cell, OnceCell, RefCell};
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

/// The frames of a thread, as it puts them on file at a safepoint.
pub(crate) struct FramesOnFile {
    /// The references they hold.
    pub(crate) roots: Vec<i32>,
    /// Where each of them is, oldest first.
    pub(crate) places: Vec<FramePlace>,
    /// The objects whose monitors they hold, oldest first, each with the index of its frame.
    pub(crate) monitors: Vec<(usize, i32)>,
}

/// Represents a JVM thread for JNI purposes.
///
/// The `env` field **must** be first because the JNI specification requires that `*mut JNIEnv`
/// points at the function-table pointer, which is the first word of the per-thread state.
/// Native code can therefore cast a `*mut JNIEnv` back to `*mut JavaThread` to reach
/// thread-local data.
#[repr(C)]
pub(crate) struct JavaThread {
    /// Pointer to the JNI function table.  The address of this field is what `*mut JNIEnv`
    /// ultimately points *at*; see [`crate::vm::jni::jni_env::get_jni_env`].
    env: *const JNINativeInterface_,
    /// Heap reference to the currently-pending exception, or `None` if no exception is pending.
    exception_pending: Cell<Option<i32>>,
    /// Heap reference to this OS thread's `java.lang.Thread`, or `None` before it is attached.
    ///
    /// This is what `Thread.currentThread()` returns, making thread identity a per-OS-thread fact
    /// rather than a single VM-wide global — the precondition for spawning real threads.
    current_thread: Cell<Option<i32>>,
    /// Heap reference to this thread's `ScopedValue` lookup cache (an `Object[]`), or `0` when there
    /// is none; read and written by `Thread.scopedValueCache`/`setScopedValueCache`.
    scoped_value_cache: Cell<i32>,
    /// Chain of live [`StackFrames`] *segments* for the calling thread, ordered oldest → newest.
    ///
    /// Each `Engine::execute` invocation owns one `StackFrames` and registers a pointer to it here
    /// via [`JavaThread::register_stack_frames`] for its whole duration. Because a native method
    /// can re-enter the interpreter (`native → Executor → Engine::execute`), a single logical
    /// thread stack is physically split into several segments interleaved on the real call stack;
    /// this chain lets stack-walking natives (e.g. `Reflection.getCallerClass`) traverse *all* of
    /// them, newest first — the reified analogue of HotSpot's `last_Java_frame` anchor chain.
    ///
    /// Only the newest (top) segment is being mutated by the running interpreter; every older
    /// segment is suspended in a native call and therefore safe to read.
    stack_frames: RefCell<Vec<*mut StackFrames>>,
    /// The memory for all frames of the thread, made when it first runs Java.
    frames: OnceCell<FrameStack>,
    /// The slots of all frames of the thread, made when it first runs Java.
    slots: OnceCell<SlotStack>,
    /// This thread's cooperative safepoint, polled by the interpreter loop. Shared (by `Arc`) with
    /// the global registry once the thread is attached, so another thread can drive it to a
    /// safepoint to snapshot its stack. See [`crate::vm::safepoint`].
    safepoint: Arc<Safepoint>,
    /// References held alive across a VM operation that has no frame to put them in.
    ///
    /// Almost every reference the VM touches lives in some frame's locals or operand stack, which
    /// is what a root scan walks. A few do not: values popped off the caller before a callee's
    /// frame exists, or allocated by VM-side code that then calls into Java. While that code runs
    /// they exist only in Rust locals, where no scan can see them — and the code in question can
    /// run class initializers or re-enter the interpreter, so a collection really can happen in the
    /// middle of it.
    ///
    /// Scopes nest and unwind in LIFO order via [`TempRootsGuard`], so this is a stack, not a set.
    temp_roots: RefCell<Vec<Slot>>,
    /// The size of this thread's Java stack, or zero for `-Xss`'s. See
    /// `execution_engine::thread_stack`.
    stack_size: Cell<usize>,
    /// Where the Java stack of this thread ends, in the numbers of `thread_stack::end_of_stack`, or
    /// zero until the thread runs Java.
    stack_end: Cell<usize>,
    /// How far down this thread's OS stack an interpreter run may start, or zero where that stack
    /// is not known. See `execution_engine::thread_stack`.
    native_stack_limit: Cell<usize>,
    /// Whether a `StackOverflowError` is being raised on this thread: the frames and runs that
    /// takes are let past the limits, or raising it would overflow in turn, forever.
    raising_stack_overflow: Cell<bool>,
    /// Whether an `OutOfMemoryError` is being raised on this thread: the objects that takes are
    /// let on the heap whatever room it has, or raising it would run out of memory in turn.
    raising_out_of_memory: Cell<bool>,
    /// The local references native code holds on this thread. See [`LocalFrames`].
    ///
    /// The thread shares them with the world, which reads what they refer to when it stops
    /// ([`safepoint`]). A thread in native code makes and deletes them at every call it makes
    /// into the VM, far too often to put them on file anew with its other roots each time.
    jni_locals: Arc<Mutex<LocalFrames>>,
    /// The objects the VM made on this thread, or got back from Java, for the instruction it is
    /// working on: roots until the instruction is done.
    ///
    /// VM code keeps what it makes in locals of its own, where no root scan looks, and often runs
    /// Java before it hands the object on: the strings of an array it is filling, the parts of a
    /// `Method` it is assembling, a lookup it needs for the next call. A collection in that run
    /// of Java must not take the object. So every object a thread allocates is noted here, and so
    /// is every reference a run of Java returns to VM code. The interpreter loop that handles the
    /// instruction forgets them all when it gets to the next one, by which time whatever is still
    /// needed is in a frame; nested loops only forget what was noted since they started. What VM
    /// code makes outside any instruction, as the VM starts up, stays noted for good.
    ///
    /// What this does not cover is a reference that was neither made nor returned here: one popped
    /// off an operand stack still needs a temporary root scope if Java runs while it is held.
    in_flight: Rc<InFlightObjects>,
}

thread_local! {
    static JAVA_THREAD: JavaThread = JavaThread {
        env: jni_native_interface(),
        exception_pending: Cell::new(None),
        current_thread: Cell::new(None),
        scoped_value_cache: Cell::new(0),
        stack_frames: RefCell::new(Vec::new()),
        frames: OnceCell::new(),
        slots: OnceCell::new(),
        safepoint: Safepoint::new(),
        temp_roots: RefCell::new(Vec::new()),
        stack_size: Cell::new(0),
        stack_end: Cell::new(0),
        native_stack_limit: Cell::new(0),
        raising_stack_overflow: Cell::new(false),
        raising_out_of_memory: Cell::new(false),
        jni_locals: Arc::new(Mutex::new(LocalFrames::new())),
        in_flight: Rc::default(),
    };
}

/// Suspends the stack limits of the current thread for as long as it lives: returned by
/// [`JavaThread::raise_stack_overflow`] to whoever raises the `StackOverflowError`.
pub(crate) struct RaisingStackOverflow {
    was_raising: bool,
    _not_send: PhantomData<Rc<()>>,
}

impl Drop for RaisingStackOverflow {
    fn drop(&mut self) {
        JAVA_THREAD.with(|t| t.raising_stack_overflow.set(self.was_raising));
    }
}

/// Suspends the limit of the heap for the current thread for as long as it lives: returned by
/// [`JavaThread::raise_out_of_memory`] to whoever raises the `OutOfMemoryError`.
pub(crate) struct RaisingOutOfMemory {
    was_raising: bool,
    _not_send: PhantomData<Rc<()>>,
}

impl Drop for RaisingOutOfMemory {
    fn drop(&mut self) {
        JAVA_THREAD.with(|t| t.raising_out_of_memory.set(self.was_raising));
    }
}

/// RAII guard returned by [`JavaThread::hold_temp_roots`]; drops its scope's references on drop,
/// restoring the stack to the depth it had on entry.
///
/// Deliberately `!Send`. The guard names a depth in *the creating thread's* `temp_roots`, but `Drop`
/// resolves `JAVA_THREAD` on whichever thread runs it. Were the guard to cross a thread boundary it
/// would truncate a stack it never pushed to — discarding live roots on the destination thread while
/// the origin's scope leaked, and neither failure would be visible where it was caused.
///
/// [`StackFramesGuard`] has the same requirement and gets it for free, since a raw pointer is
/// already `!Send`; a bare `usize` is not, hence the marker.
pub(crate) struct TempRootsGuard {
    restore_to: usize,
    /// Depth of this scope's top, kept so [`Self::add_root`] can check it is still the innermost.
    scope_end: usize,
    _not_send: PhantomData<Rc<()>>,
}

impl TempRootsGuard {
    /// Adds `slot` to this scope, for references acquired one at a time with Java calls in between.
    ///
    /// Only the innermost live scope may grow: a slot pushed above a nested scope is discarded when
    /// *that* scope unwinds, while this guard goes on assuming it is rooted.
    pub(crate) fn add_root(&mut self, slot: Slot) {
        JAVA_THREAD.with(|t| {
            let mut temp_roots = t.temp_roots.borrow_mut();
            debug_assert_eq!(temp_roots.len(), self.scope_end, "not the innermost scope");
            temp_roots.push(slot);
            self.scope_end = temp_roots.len();
        });
    }
}

impl Drop for TempRootsGuard {
    fn drop(&mut self) {
        JAVA_THREAD.with(|t| t.temp_roots.borrow_mut().truncate(self.restore_to));
    }
}

/// The objects noted as in flight on a thread since this was taken, with
/// [`JavaThread::in_flight`]. Taken once by an interpreter loop and kept, so that forgetting them
/// at every instruction does not have to find the thread's state again.
pub(crate) struct InFlight {
    held: Rc<InFlightObjects>,
    mark: usize,
}

impl InFlight {
    /// Forgets the objects noted since this was taken.
    ///
    /// The interpreter does this at every instruction, and nearly every time there is nothing
    /// to forget: that case is one look at a number.
    #[inline(always)]
    pub(crate) fn release(&self) {
        if self.held.count.get() > self.mark {
            self.held.truncate(self.mark);
        }
    }
}

/// The objects a thread holds in flight ([`JavaThread::hold_in_flight`]).
#[derive(Default)]
struct InFlightObjects {
    objects: RefCell<Vec<i32>>,
    /// How many there are: the length of `objects`, kept beside it for [`InFlight::release`]
    /// to read without borrowing them.
    count: Cell<usize>,
}

impl InFlightObjects {
    fn push(&self, reference: i32) {
        let mut objects = self.objects.borrow_mut();
        objects.push(reference);
        self.count.set(objects.len());
    }

    #[cold]
    fn truncate(&self, count: usize) {
        self.objects.borrow_mut().truncate(count);
        self.count.set(count);
    }
}

/// RAII guard returned by [`JavaThread::register_stack_frames`]; pops its segment off the
/// thread-local chain on drop.
///
/// Guards are held as locals by nested `Engine::execute` calls, so they drop in strict LIFO
/// order (matching push order) and are exception-safe on unwind.
pub(crate) struct StackFramesGuard {
    segment: *mut StackFrames,
}

impl Drop for StackFramesGuard {
    fn drop(&mut self) {
        JAVA_THREAD.with(|t| {
            let popped = t.stack_frames.borrow_mut().pop();
            debug_assert_eq!(
                popped,
                Some(self.segment),
                "StackFrames chain popped out of LIFO order"
            );
        });
    }
}

impl JavaThread {
    /// Returns a `*mut JNIEnv` pointing at the `env` field of the current thread's
    /// [`JavaThread`].  This is what every JNI call receives as its first argument.
    pub(super) fn get_env_ptr() -> *mut JNIEnv {
        // Thread-local statics have a stable address for the lifetime of the thread, so the
        // pointer we return remains valid for as long as any JNI code on this thread can use it.
        JAVA_THREAD.with(|t| (&raw const t.env) as *mut JNIEnv)
    }

    /// Gives the current thread a Java stack of `size` bytes, on an OS stack that interpreter runs
    /// may start on down to `native_stack_limit`.
    pub(crate) fn set_stack(size: usize, native_stack_limit: usize) {
        JAVA_THREAD.with(|t| {
            t.stack_size.set(size);
            t.native_stack_limit.set(native_stack_limit);
            t.tell_the_ends_of_the_stacks();
        });
    }

    /// Notes where the stacks of this thread end, once it has memory for its frames: for the runs
    /// of the interpreter, and for the calls of compiled code.
    fn tell_the_ends_of_the_stacks(&self) {
        let (Some(frames), Some(slots)) = (self.frames.get(), self.slots.get()) else {
            return;
        };
        let start = thread_stack::place_on_stack(frames.start(), slots.room().start());
        let java_stack = self.java_stack();
        self.stack_end
            .set(thread_stack::end_of_stack(start, java_stack));
        let for_code = java_stack.min(frames.bytes()).min(slots.bytes());
        let limit =
            thread_stack::limit_of_calls_by_code(start, for_code, self.native_stack_limit.get());
        self.safepoint.set_limit_of_calls(limit);
    }

    /// The size of the Java stack of this thread.
    fn java_stack(&self) -> usize {
        match self.stack_size.get() {
            0 => thread_stack::stack_size(),
            size => size,
        }
    }

    /// Where the current thread's Java stack ends, in the numbers of `thread_stack::end_of_stack`.
    /// The thread has run Java.
    pub(crate) fn stack_end() -> usize {
        JAVA_THREAD.with(|t| t.stack_end.get())
    }

    /// Has the VM make the next calls of the current thread ([`Safepoint::let_no_code_call`]).
    pub(crate) fn let_no_code_call() {
        JAVA_THREAD.with(|t| t.safepoint.let_no_code_call());
    }

    /// The size of the current thread's Java stack, or zero for `-Xss`'s.
    #[cfg(test)]
    pub(crate) fn stack_size() -> usize {
        JAVA_THREAD.with(|t| t.stack_size.get())
    }

    /// How far down the current thread's OS stack an interpreter run may start, or zero.
    pub(crate) fn native_stack_limit() -> usize {
        JAVA_THREAD.with(|t| t.native_stack_limit.get())
    }

    /// What a run of the interpreter that starts asks of its thread, in one look at it: where its
    /// frames go, and where their slots go. The newest run tells both.
    pub(crate) fn what_a_run_starts_with() -> (Frames, Room) {
        JAVA_THREAD.with(|t| {
            if let Some(&segment) = t.stack_frames.borrow().last() {
                // SAFETY: as for `with_frames`: the segment is only read, while its interpreter is
                // paused in the call that starts a new one.
                let segment = unsafe { &*segment };
                return (segment.frames_above(), segment.room_above());
            }
            if let (Some(frames), Some(slots)) = (t.frames.get(), t.slots.get()) {
                return (frames.all(), slots.room());
            }
            let java_stack = t.java_stack();
            let frames = t
                .frames
                .get_or_init(|| FrameStack::for_java_stack(java_stack));
            let slots = t
                .slots
                .get_or_init(|| SlotStack::for_java_stack(java_stack));
            t.tell_the_ends_of_the_stacks();
            (frames.all(), slots.room())
        })
    }

    /// Whether a `StackOverflowError` is being raised on the current thread.
    pub(crate) fn raising_stack_overflow() -> bool {
        JAVA_THREAD.with(|t| t.raising_stack_overflow.get())
    }

    /// Marks a `StackOverflowError` as being raised on the current thread, for as long as the
    /// returned guard lives.
    pub(crate) fn raise_stack_overflow() -> RaisingStackOverflow {
        RaisingStackOverflow {
            was_raising: JAVA_THREAD.with(|t| t.raising_stack_overflow.replace(true)),
            _not_send: PhantomData,
        }
    }

    /// Whether an `OutOfMemoryError` is being raised on the current thread.
    pub(crate) fn raising_out_of_memory() -> bool {
        JAVA_THREAD.with(|t| t.raising_out_of_memory.get())
    }

    /// Marks an `OutOfMemoryError` as being raised on the current thread, for as long as the
    /// returned guard lives.
    pub(crate) fn raise_out_of_memory() -> RaisingOutOfMemory {
        RaisingOutOfMemory {
            was_raising: JAVA_THREAD.with(|t| t.raising_out_of_memory.replace(true)),
            _not_send: PhantomData,
        }
    }

    /// Takes the currently-pending exception (if any) for the calling thread, leaving `None` in its place.
    pub(crate) fn take_pending_exception() -> Option<i32> {
        JAVA_THREAD.with(|t| t.exception_pending.take())
    }

    pub(crate) fn get_pending_exception() -> Option<i32> {
        JAVA_THREAD.with(|t| t.exception_pending.get())
    }

    /// Stores `throwable_ref` as the pending exception for the calling thread.
    ///
    /// Returns `Err(JniAlreadyPendingException(existing))` without modifying state
    /// when another exception is already pending; the first exception is preserved,
    /// per JNI semantics. Used by VM-internal paths that surface a Rust `Err` as a
    /// Java throwable (`GetFieldID`, `NewObject`, `CallXxxMethod`, ...). The dedicated
    /// `Throw` / `ThrowNew` JNI entry points bypass this and overwrite directly,
    /// which the spec explicitly permits.
    pub(crate) fn try_set_pending_exception(throwable_ref: i32) -> Result<()> {
        JAVA_THREAD.with(|t| {
            if let Some(pending_ref) = t.exception_pending.get() {
                Err(Error::new(JniExceptionAlreadyPending(pending_ref)))
            } else {
                t.exception_pending.set(Some(throwable_ref));
                Ok(())
            }
        })
    }

    /// Used by JNI `Throw`/`ThrowNew`: always installs `throwable_ref`,
    /// replacing any previously-pending exception. This is spec-compliant.
    pub(super) fn force_set_pending_exception(throwable_ref: i32) {
        JAVA_THREAD.with(|t| t.exception_pending.set(Some(throwable_ref)));
    }

    /// Returns the `java.lang.Thread` heap reference for the calling OS thread, or `None` if it has
    /// not been attached yet (i.e. `Thread.currentThread()` has no answer for this thread).
    pub(crate) fn current_thread() -> Option<i32> {
        JAVA_THREAD.with(|t| t.current_thread.get())
    }

    /// Binds `thread_ref` as the `java.lang.Thread` of the calling OS thread. Must be set before any
    /// code on this thread observes `Thread.currentThread()` — for the main thread this is done at
    /// VM bootstrap, before `Thread.<init>` (which itself calls `currentThread()`) runs.
    pub(crate) fn set_current_thread(thread_ref: i32) {
        JAVA_THREAD.with(|t| {
            t.current_thread.set(Some(thread_ref));
        });
        // The world knows the thread by its identity from here on: as the target of a stack dump,
        // and as the holder of its `Thread` object.
        safepoint::bind(thread_ref);
    }

    /// Returns the calling thread's `ScopedValue` cache, or `0` (null) if it has none.
    pub(crate) fn scoped_value_cache() -> i32 {
        JAVA_THREAD.with(|t| t.scoped_value_cache.get())
    }

    /// Replaces the calling thread's `ScopedValue` cache; `0` (null) clears it.
    pub(crate) fn set_scoped_value_cache(cache_ref: i32) {
        JAVA_THREAD.with(|t| t.scoped_value_cache.set(cache_ref));
    }

    /// Keeps `slots` reachable for a root scan until the returned guard drops.
    ///
    /// For VM operations that hold references with no frame to put them in; see the `temp_roots`
    /// field. Guards must be dropped in LIFO order, which holding them as locals gives naturally.
    ///
    /// The slots go straight to where the thread holds them: whoever has them one by one need
    /// not put them together first.
    pub(crate) fn hold_temp_roots(slots: impl IntoIterator<Item = Slot>) -> TempRootsGuard {
        JAVA_THREAD.with(|t| {
            let mut temp_roots = t.temp_roots.borrow_mut();
            let restore_to = temp_roots.len();
            temp_roots.extend(slots);
            TempRootsGuard {
                restore_to,
                scope_end: temp_roots.len(),
                _not_send: PhantomData,
            }
        })
    }

    /// Every reference currently held in this thread's temporary root scopes.
    ///
    /// Read by the calling thread about itself, the same way a thread collects its own stack at a
    /// safepoint rather than having another thread reach into it.
    pub(crate) fn temp_root_refs() -> Vec<i32> {
        JAVA_THREAD.with(|t| {
            t.temp_roots
                .borrow()
                .iter()
                .filter(|slot| slot.is_ref())
                .map(|slot| slot.value())
                .collect()
        })
    }

    /// Notes that the VM made the object `reference` refers to, or got it back from Java, for the
    /// instruction it is working on. See the `in_flight` field.
    pub(crate) fn hold_in_flight(reference: i32) {
        if reference != 0 {
            JAVA_THREAD.with(|t| t.in_flight.push(reference));
        }
    }

    /// The objects in flight on the calling thread from here on: what an interpreter loop takes
    /// when it starts, to forget at every instruction what was noted since.
    pub(crate) fn in_flight() -> InFlight {
        JAVA_THREAD.with(|t| InFlight {
            held: Rc::clone(&t.in_flight),
            mark: t.in_flight.count.get(),
        })
    }

    /// Every object the calling thread keeps alive by itself, its roots: what its frames hold, in
    /// every segment of its stack, what its temporary root scopes hold, what the VM made for the
    /// instruction in progress, its pending exception, its `java.lang.Thread` and its
    /// `ScopedValue` cache.
    ///
    /// A thread puts these on file when it stops at a safepoint, for whoever stopped it to start
    /// from. Like its stack, it collects them of itself: nothing reaches into another thread. The
    /// local references of its native code are not among them: those the world reads by itself,
    /// off the table the thread shares with it ([`jni_locals`](Self::jni_locals)).
    ///
    /// What its frames hold is `of_frames`, which the caller has from [`frames_for_file`] and
    /// which comes first in what is returned. A caller that has it from earlier, and knows the
    /// frames not to have changed since, saves the thread going through its stack again.
    ///
    /// [`frames_for_file`]: Self::frames_for_file
    pub(crate) fn roots(of_frames: Vec<i32>) -> Vec<i32> {
        let mut roots = of_frames;
        let not_null = |reference: &i32| *reference != 0;
        roots.extend(Self::temp_root_refs().into_iter().filter(not_null));
        JAVA_THREAD.with(|t| {
            roots.extend(t.in_flight.objects.borrow().iter().filter(|r| **r != 0));
            roots.extend(t.exception_pending.get());
            roots.extend(t.current_thread.get());
            roots.extend(Some(t.scoped_value_cache.get()).filter(not_null));
        });
        roots
    }

    /// What the frames of the calling thread give for whoever stops it, in every segment of its
    /// stack: what they keep alive, the first part of its [`roots`](Self::roots), and where each
    /// of them is.
    pub(crate) fn frames_for_file() -> FramesOnFile {
        let mut roots = Vec::new();
        let mut places = Vec::new();
        let mut monitors = Vec::new();
        JAVA_THREAD.with(|t| {
            for &segment in t.stack_frames.borrow().iter() {
                // SAFETY: as in `with_frames`: every pointer is to a live `StackFrames` that an
                // `Engine::execute` on the call stack owns, and nothing changes any of them while
                // the thread is here, collecting.
                let frames = unsafe { &*segment };
                places.reserve(frames.len());
                for frame in frames.iter() {
                    roots.extend(frame.roots());
                    monitors.extend(frame.monitors().map(|monitor| (places.len(), monitor)));
                    places.push(FramePlace::of(frame));
                }
            }
        });
        roots.retain(|reference| *reference != 0);
        FramesOnFile {
            roots,
            places,
            monitors,
        }
    }

    /// Runs `f` on the local references of the calling thread. `f` must not come back here, and so
    /// must not run Java code, which may call a native method; nor may it block, with the lock on
    /// them held that whoever stops the world needs.
    pub(crate) fn with_jni_locals<R>(f: impl FnOnce(&mut LocalFrames) -> R) -> R {
        JAVA_THREAD.with(|t| f(&mut t.jni_locals.lock()))
    }

    /// The local references of the calling thread, for the world to read when it is stopped.
    pub(crate) fn jni_locals() -> Arc<Mutex<LocalFrames>> {
        JAVA_THREAD.with(|t| Arc::clone(&t.jni_locals))
    }

    /// Returns a clone of the calling thread's safepoint. `Engine::execute` grabs it once and polls
    /// it every iteration (a cheap flag check).
    pub(crate) fn safepoint() -> Arc<Safepoint> {
        JAVA_THREAD.with(|t| Arc::clone(&t.safepoint))
    }

    /// Registers `stack_frames` as the newest segment of the calling thread's stack chain for
    /// the lifetime of the returned guard, so stack-walking natives can traverse it via
    /// [`JavaThread::with_frames`] without receiving it as a parameter.
    ///
    /// Call this once per `Engine::execute` invocation (each owns one `StackFrames`). The guard
    /// pops the segment on drop, keeping the chain correct across native re-entries and unwinding.
    pub(crate) fn register_stack_frames(stack_frames: &mut StackFrames) -> StackFramesGuard {
        let segment = stack_frames as *mut StackFrames;
        JAVA_THREAD.with(|t| t.stack_frames.borrow_mut().push(segment));
        StackFramesGuard { segment }
    }

    /// Invokes `f` with a mutable reference to the **newest** (top) `StackFrames` segment of the
    /// calling thread — the one owned by the interpreter loop currently paused in this native call.
    ///
    /// This is the mutable, top-only counterpart of [`JavaThread::with_frames`]: polymorphic
    /// intrinsics (`MethodHandle.invoke*`) reach the caller's operand stack through it without
    /// receiving `&mut StackFrames` as a parameter, which keeps native dispatch free of interpreter
    /// stack plumbing.
    ///
    /// Returns an execution error when no segment is registered (i.e. outside any interpreter
    /// invocation), which should never happen for a native dispatched through the interpreter.
    ///
    /// The borrow handed to `f` **must not** be held across code that re-enters native dispatch on
    /// the same segment (keep `f` a minimal, non-nesting leaf), otherwise two `&mut` to the same
    /// `StackFrames` would alias.
    pub(crate) fn with_top_frames_mut<R>(f: impl FnOnce(&mut StackFrames) -> R) -> Result<R> {
        let segment = JAVA_THREAD.with(|t| {
            // Copy the pointer out and drop the chain borrow before calling `f`, so `f` may consult
            // the chain again (e.g. via `with_frames`) without a `RefCell` double-borrow.
            t.stack_frames.borrow().last().copied().ok_or_else(|| {
                Error::new_execution("no stack frames registered for the current thread")
            })
        })?;
        // SAFETY: `segment` is the newest pointer installed by `register_stack_frames` from a live
        // `StackFrames` owned by the `Engine::execute` frame currently on the call stack, removed by
        // that frame's guard before the `StackFrames` is dropped. The interpreter that owns it is
        // paused in this native call, so no other `&mut` to it is active for the duration of `f`.
        Ok(f(unsafe { &mut *segment }))
    }

    /// Invokes `f` with an iterator over **all** live Java frames of the calling thread, newest
    /// first, walking across every registered `StackFrames` segment (i.e. across interpreter
    /// re-entries through native code).
    ///
    /// Returns an execution error when no segment is registered (i.e. outside any interpreter
    /// invocation), which should never happen for a native dispatched through the interpreter.
    /// How many runs of Java code the calling thread is in, one inside another.
    pub(crate) fn runs_on_the_stack() -> usize {
        JAVA_THREAD.with(|t| t.stack_frames.borrow().len())
    }

    pub(crate) fn with_frames<R>(
        f: impl FnOnce(&mut dyn Iterator<Item = &StackFrame>) -> R,
    ) -> Result<R> {
        JAVA_THREAD.with(|t| {
            let segments = t.stack_frames.borrow();
            if segments.is_empty() {
                return Err(Error::new_execution(
                    "no stack frames registered for the current thread",
                ));
            }
            // SAFETY: every pointer was installed by `register_stack_frames` from a live
            // `StackFrames` owned by an `Engine::execute` frame currently on the call stack, and
            // is removed by that frame's guard before the `StackFrames` is dropped. All segments
            // except the newest are suspended in a native call, so shared reads are sound; the
            // newest is only read here while the interpreter is paused in the calling native.
            let mut iter = segments
                .iter()
                .rev()
                .flat_map(|&segment| unsafe { (*segment).iter().rev() });
            Ok(f(&mut iter))
        })
    }
}

#[cfg(test)]
#[test]
fn try_set_preserves_first() {
    let _ = JavaThread::take_pending_exception();
    assert!(JavaThread::try_set_pending_exception(11).is_ok());
    let err = JavaThread::try_set_pending_exception(22).unwrap_err();
    assert!(matches!(err.kind(), JniExceptionAlreadyPending(11)));
    assert_eq!(JavaThread::take_pending_exception(), Some(11));
}

#[cfg(test)]
mod temp_roots_tests {
    use super::*;

    #[test]
    fn should_hold_references_for_the_life_of_the_scope() {
        assert!(JavaThread::temp_root_refs().is_empty());

        let held = JavaThread::hold_temp_roots(vec![Slot::Ref(5), Slot::Value(6), Slot::Ref(7)]);
        // The untagged 6 is an ordinary value that merely looks like a reference.
        assert_eq!(JavaThread::temp_root_refs(), vec![5, 7]);

        drop(held);
        assert!(JavaThread::temp_root_refs().is_empty());
    }

    /// The guard must not cross threads: `Drop` truncates whichever thread's `temp_roots` it runs
    /// on, so a guard dropped elsewhere would discard that thread's live roots and leak its own.
    /// The `PhantomData<Rc<()>>` in the struct is what prevents it; this fails if that is removed.
    #[test]
    fn should_keep_the_temp_roots_guard_thread_bound() {
        struct Probe<T>(PhantomData<T>);

        trait MaybeSend {
            const IS_SEND: bool = false;
        }
        impl<T> MaybeSend for Probe<T> {}

        // An inherent const wins over the trait's, but only when its `Send` bound is satisfied.
        impl<T: Send> Probe<T> {
            const IS_SEND: bool = true;
        }

        const { assert!(!<Probe<TempRootsGuard>>::IS_SEND) };
        const { assert!(<Probe<usize>>::IS_SEND, "probe does not discriminate") };
    }

    /// A scope grows as references appear, and drops everything it accumulated.
    #[test]
    fn should_hold_references_added_after_the_scope_opened() {
        let mut held = JavaThread::hold_temp_roots(vec![Slot::Ref(5)]);
        held.add_root(Slot::Ref(6));
        // A nested scope opened and closed in between leaves the outer one appendable.
        drop(JavaThread::hold_temp_roots(vec![Slot::Ref(7)]));
        held.add_root(Slot::Ref(8));
        assert_eq!(JavaThread::temp_root_refs(), vec![5, 6, 8]);

        drop(held);
        assert!(JavaThread::temp_root_refs().is_empty());
    }

    /// Scopes nest: a polymorphic call can re-enter Java and reach another one.
    #[test]
    fn should_unwind_nested_scopes_in_order() {
        let outer = JavaThread::hold_temp_roots(vec![Slot::Ref(1)]);
        let inner = JavaThread::hold_temp_roots(vec![Slot::Ref(2)]);
        assert_eq!(JavaThread::temp_root_refs(), vec![1, 2]);

        drop(inner);
        assert_eq!(JavaThread::temp_root_refs(), vec![1]);

        drop(outer);
        assert!(JavaThread::temp_root_refs().is_empty());
    }
}

#[cfg(test)]
mod in_flight_tests {
    use super::*;

    #[test]
    fn should_hold_what_is_in_flight_until_it_is_released() {
        let outer = JavaThread::in_flight();
        JavaThread::hold_in_flight(5);
        JavaThread::hold_in_flight(0); // null refers to no object
        assert_eq!(JavaThread::roots(Vec::new()), vec![5]);

        // a nested interpreter loop forgets what was noted since it started, and no more
        let inner = JavaThread::in_flight();
        JavaThread::hold_in_flight(6);
        assert_eq!(JavaThread::roots(Vec::new()), vec![5, 6]);
        inner.release();
        assert_eq!(JavaThread::roots(Vec::new()), vec![5]);
        inner.release();
        assert_eq!(JavaThread::roots(Vec::new()), vec![5]);

        outer.release();
        assert!(JavaThread::roots(Vec::new()).is_empty());
    }

    #[test]
    fn should_forget_what_is_noted_between_one_release_and_the_next() {
        // what the interpreter does at every instruction: a release with nothing noted since the
        // last one, and one after some was
        let in_flight = JavaThread::in_flight();
        in_flight.release();
        assert!(JavaThread::roots(Vec::new()).is_empty());

        for instruction in 1..=3 {
            JavaThread::hold_in_flight(instruction);
            JavaThread::hold_in_flight(instruction + 10);
            assert_eq!(
                JavaThread::roots(Vec::new()),
                vec![instruction, instruction + 10]
            );
            in_flight.release();
            assert!(JavaThread::roots(Vec::new()).is_empty());
            in_flight.release();
            assert!(JavaThread::roots(Vec::new()).is_empty());
        }
    }
}
