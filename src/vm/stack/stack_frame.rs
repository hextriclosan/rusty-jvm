use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::thread_stack;
use crate::vm::heap::by_class::ByClass;
use crate::vm::heap::java_instance::ClassKey;
use crate::vm::jit;
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::method_area::call_site_refs::CallSiteRefs;
use crate::vm::method_area::class_refs::ClassRefs;
use crate::vm::method_area::constant_refs::ConstantRefs;
use crate::vm::method_area::field_refs::FieldRefs;
use crate::vm::method_area::java_class::Refs;
use crate::vm::method_area::method_refs::MethodRefs;
use crate::vm::method_area::reference_locals::ReferenceLocals;
use crate::vm::monitor;
use crate::vm::stack::frame_stack::Frames;
use crate::vm::stack::slot::Slot;
use crate::vm::stack::slot_stack::Room;
use crate::vm::stack::stack_frames_util::SeenByACallerWalk;
use crate::vm::stack::stack_value::StackValue;
use jclassmodel::exception_table::ExceptionTableRecord;
use jclassmodel::CatchType;
use once_cell::race::OnceBox;
use once_cell::sync::OnceCell;
use std::collections::BTreeMap;
use std::fmt::Display;
use std::num::NonZeroI32;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use tracing::trace;

/// What every frame of a method has of it. It is made once, for a method that is called, and is
/// there for as long as the VM runs, as the method is: a frame refers to it, and neither copies
/// it nor counts itself among those that hold it.
#[derive(Debug)]
pub(crate) struct FrameMethod {
    method_name: Arc<String>,
    class_name: Arc<String>,
    /// How many locals a frame of the method has, and how many slots of operand stack.
    locals: usize,
    operand_stack: usize,
    bytecode: Arc<Vec<u8>>,
    line_numbers: Arc<BTreeMap<u16, u16>>,
    exception_table: Arc<ExceptionTable>,
    /// Which of the locals the method still holds a reference in at each of its instructions,
    /// for [`StackFrame::ref_slots`]. `None` for a method with no code to tell by, whose frames go
    /// by what their slots say alone.
    reference_locals: Option<ReferenceLocals>,
    /// Whether the method is the constructor of `java.lang.Object`. See
    /// [`StackFrame::constructed_object`].
    object_constructor: bool,
    /// Whether the method is called on an object, which is in its first local.
    on_an_object: bool,
    /// The fields the instructions of the method's class were found to mean, and the methods
    /// they were found to call. `None` for a method that has no instructions, or whose class is
    /// not to be had.
    refs: Option<&'static Refs>,
    /// What a walk of the stack for the caller of a method goes by, of this method: found the
    /// first time such a walk comes by a frame of it.
    seen_by_a_caller_walk: OnceCell<SeenByACallerWalk>,
    /// Whether the method is a native one, which has no code.
    native: bool,
    /// Whether a stack trace leaves the frames of the method out: [`NOT_ASKED`] until the
    /// first stack trace comes by one of them, then [`SHOWN`] or [`LEFT_OUT`].
    in_stack_traces: AtomicU8,
    /// What the just-in-time compiler keeps for the method.
    jit: jit::OfMethod,
    /// The start of a frame of the method, as it is when the method is called: compiled code makes
    /// a frame by a copy of it. Written once, by [`Self::kept`].
    frame_at_its_start: [AtomicU64; WORDS_THAT_ARE_COPIED],
}

/// How many words of a frame compiled code copies to make one: up to where its slots are.
const WORDS_THAT_ARE_COPIED: usize = 8;

/// No stack trace came by a frame of the method yet.
const NOT_ASKED: u8 = 0;
/// A stack trace has the frames of the method.
const SHOWN: u8 = 1;
/// A stack trace leaves the frames of the method out.
const LEFT_OUT: u8 = 2;

impl FrameMethod {
    pub fn new(
        method_name: Arc<String>,
        class_name: Arc<String>,
        locals: usize,
        operand_stack: usize,
        bytecode: Arc<Vec<u8>>,
        line_numbers: Arc<BTreeMap<u16, u16>>,
        exception_table: Arc<ExceptionTable>,
    ) -> Self {
        FrameMethod {
            method_name,
            class_name,
            locals,
            operand_stack,
            bytecode,
            line_numbers,
            exception_table,
            reference_locals: None,
            object_constructor: false,
            on_an_object: false,
            refs: None,
            seen_by_a_caller_walk: OnceCell::new(),
            native: false,
            in_stack_traces: AtomicU8::new(NOT_ASKED),
            jit: jit::OfMethod::new(),
            frame_at_its_start: [const { AtomicU64::new(0) }; WORDS_THAT_ARE_COPIED],
        }
    }

    /// Of a native method, which has no bytecode, line numbers or exception handlers: those are
    /// left empty. Its frames have its arguments for locals, and run no instructions.
    pub fn native(method_name: Arc<String>, class_name: Arc<String>) -> Self {
        let mut method = Self::new(
            method_name,
            class_name,
            0,
            0,
            Arc::new(Vec::new()),
            Arc::new(BTreeMap::new()),
            Arc::new(ExceptionTable::new(Vec::new())),
        );
        method.native = true;
        method.jit = jit::OfMethod::never();
        method
    }

    /// The same, with its frames looking the fields their instructions mean and the methods
    /// they call up in `refs`: those of the method's class.
    pub(crate) fn with_refs(mut self, refs: Option<&'static Refs>) -> Self {
        self.refs = refs;
        self
    }

    /// What the instructions of the method's class were found to mean, if anything is kept of
    /// it: the just-in-time compiler makes code by it.
    pub(crate) fn refs(&self) -> Option<&'static Refs> {
        self.refs
    }

    /// The same, as the constructor of `java.lang.Object`.
    pub(crate) fn of_the_object_constructor(mut self) -> Self {
        self.object_constructor = true;
        self
    }

    /// The same, called on an object if `on_an_object` is set.
    pub(crate) fn called_on_an_object(mut self, on_an_object: bool) -> Self {
        self.on_an_object = on_an_object;
        self
    }

    /// Whether the method is called on an object, which is in its first local when it starts.
    pub(crate) fn is_on_an_object(&self) -> bool {
        self.on_an_object
    }

    /// Whether the method is the constructor of `java.lang.Object`, whose return notes an
    /// object of a class with a finalizer ([`StackFrame::constructed_object`]).
    pub(crate) fn is_the_object_constructor(&self) -> bool {
        self.object_constructor
    }

    /// The same, with its frames listing their locals by `reference_locals`.
    pub(crate) fn with_reference_locals(
        mut self,
        reference_locals: Option<ReferenceLocals>,
    ) -> Self {
        self.reference_locals = reference_locals;
        self
    }

    /// The same, for good: where a frame can refer to it.
    pub(crate) fn kept(self) -> &'static Self {
        let method: &'static Self = Box::leak(Box::new(self));
        let words = StackFrame::words_to_copy(method);
        for (place, word) in method.frame_at_its_start.iter().zip(words) {
            place.store(word, Ordering::Relaxed);
        }
        method
    }

    /// Where it is told where the newest compiled code of the method starts, in bytes from the start
    /// of this.
    pub(crate) const ENTRY_AT: usize =
        std::mem::offset_of!(FrameMethod, jit) + jit::OfMethod::ENTRY_AT;
    /// Where the method has how many locals a frame of it has, and how many slots of operand stack,
    /// in bytes from the start of this.
    pub(crate) const LOCALS_AT: usize = std::mem::offset_of!(FrameMethod, locals);
    pub(crate) const OPERAND_STACK_AT: usize = std::mem::offset_of!(FrameMethod, operand_stack);
    /// Where the words are that a frame of the method starts with, in bytes from the start of this.
    pub(crate) const FRAME_AT_ITS_START_AT: usize =
        std::mem::offset_of!(FrameMethod, frame_at_its_start);
    /// How many bytes of a frame they are.
    pub(crate) const BYTES_THAT_ARE_COPIED: usize = WORDS_THAT_ARE_COPIED * size_of::<u64>();

    /// What a walk of the stack for the caller of a method goes by, of this method. `found`
    /// finds it by the names of the class and of the method the first time, and it is kept for
    /// every walk after: a method is what it is for as long as the VM runs.
    pub(crate) fn seen_by_a_caller_walk(
        &self,
        found: impl FnOnce(&str, &str) -> Result<SeenByACallerWalk>,
    ) -> Result<SeenByACallerWalk> {
        self.seen_by_a_caller_walk
            .get_or_try_init(|| found(&self.class_name, &self.method_name))
            .copied()
    }

    /// What the just-in-time compiler keeps for the method.
    pub(crate) fn jit(&self) -> &jit::OfMethod {
        &self.jit
    }

    /// The name of the class of the method.
    pub(crate) fn class_name(&self) -> &str {
        &self.class_name
    }

    /// The code of the method, where a method has any: its instructions.
    pub(crate) fn code(&self) -> &[u8] {
        &self.bytecode
    }

    /// The handlers of the method.
    pub(crate) fn exception_table(&self) -> &ExceptionTable {
        &self.exception_table
    }

    /// How many locals a frame of the method has.
    pub(crate) fn locals(&self) -> usize {
        self.locals
    }

    /// How many slots of operand stack a frame of the method has.
    pub(crate) fn operand_stack_slots(&self) -> usize {
        self.operand_stack
    }

    /// The name of the method with its descriptor: `main:([Ljava/lang/String;)V`.
    pub(crate) fn method_name(&self) -> &str {
        &self.method_name
    }

    /// Whether the method is the one of the name `name`, whatever its descriptor.
    /// The line of the source that the instruction at `pc` is of, by the line table of the
    /// method: zero if the table has none for it.
    pub(crate) fn line_at(&self, pc: usize) -> u16 {
        crate::vm::stack::stack_frames_util::StackFramesUtil::extract_line_number(
            &self.line_numbers,
            pc,
        )
    }

    pub(crate) fn is_named(&self, name: &str) -> bool {
        self.method_name
            .strip_prefix(name)
            .is_some_and(|descriptor| descriptor.starts_with(':'))
    }

    /// Whether the method is a native one.
    pub(crate) fn is_native(&self) -> bool {
        self.native
    }

    /// Whether a stack trace leaves the frames of this method out. `left_out` tells it, by the
    /// names of the class and of the method, the first time a stack trace comes by a frame of
    /// the method. It is kept for every stack trace after: the answer is of the method, and
    /// nothing changes it. If `left_out` cannot tell, it is asked again the next time.
    pub(crate) fn is_out_of_stack_traces(
        &self,
        left_out: impl FnOnce(&str, &str) -> Result<bool>,
    ) -> Result<bool> {
        match self.in_stack_traces.load(Ordering::Relaxed) {
            SHOWN => Ok(false),
            LEFT_OUT => Ok(true),
            _ => {
                let out = left_out(&self.class_name, &self.method_name)?;
                // two threads that ask at once are told the same
                self.in_stack_traces
                    .store(if out { LEFT_OUT } else { SHOWN }, Ordering::Relaxed);
                Ok(out)
            }
        }
    }
}

///
/// Its layout is fixed, for code that the just-in-time compiler generates to make one and to take
/// it away (`docs/jit.md` §4.6).
#[derive(Debug)]
#[repr(C)]
pub(crate) struct StackFrame {
    /// What the frame has of its method, as every other frame of the method has it.
    method: &'static FrameMethod,
    /// The instructions of the method, at hand for every one of them that is read.
    bytecode: &'static [u8],
    /// Where the frame is in the instructions of its method.
    pc: usize,
    /// Start pc of the instruction currently being dispatched, stamped by the interpreter loop
    /// before the opcode's operands are decoded. Unlike `pc` (which the handler advances while
    /// reading operands) this stays put at the opcode boundary, so it is the reliable bytecode index
    /// of the faulting instruction for helpful `NullPointerException` messages (JEP 358). The code
    /// of a method has 65,535 bytes at the most, so the places in it that are read less often than
    /// `pc` take 32 bits, as do the numbers of the slots.
    bci: u32,
    /// The current program counter (pc) as it was before a method was invoked, for an exception
    /// that comes out of the call: it is then the `pc`. [`NO_PC`] while no call is made.
    ex_pc: u32,
    /// How many of the slots are locals.
    locals: u32,
    /// Where the next value pushed goes: one past the top of the operand stack.
    top: u32,
    /// How many slots there are.
    slot_count: u32,
    /// The object whose monitor this frame's `synchronized` method holds (JVMS §2.11.10): entered
    /// on invocation, and exited by [`StackFrames`] when the frame is popped, on a return as much
    /// as on an exception unwinding through the method. No object has the reference 0, and
    /// the field is the four bytes of a reference for it.
    held_monitor: Option<NonZeroI32>,
    /// Whether the frame is at a way in: an instruction where the interpreter loop can enter
    /// the compiled code of the method, if the method has any. A frame is at one when it
    /// starts, when a call returned to it, when it caught an exception, and when a branch of
    /// it went backward: that last one is noted only with the compiler on. Whoever looks for
    /// the code takes the note away, and nobody looks without the compiler.
    at_a_way_in: bool,
    /// Whether only the VM takes the frame away: the code of the method leaves the return to it.
    /// It is so for a frame that was not made for a call by the frame below, as the first one of
    /// a run, for one with slots of its own, and for one that got a monitor.
    left_to_the_vm: bool,
    /// How many frames below the one is whose compiled code made this one, for a method that the code
    /// has inside. Zero for any other frame.
    inside: u8,
    /// Nothing: a frame has no byte that is not written, as its start is copied by words.
    _nothing: [u8; 5],
    /// Where the slots of the frame are: its locals, and after them its operand stack, as far as
    /// it may grow. They are in the [`SlotStack`](crate::vm::stack::slot_stack::SlotStack) of
    /// the thread, or in `own_slots`, and do not move while the frame lives.
    slots: *mut Slot,
    /// The slots, if the frame has them in a piece of memory of its own: where the thread has no
    /// room for them, and for a frame of a test. Few frames have any, and each has room for this
    /// field: it is one pointer.
    own_slots: Option<Box<Vec<Slot>>>,
    /// The objects this frame's own `monitorenter`s acquired and its `monitorexit`s have not yet
    /// released, oldest first and with repeats for nested blocks on one object: HotSpot's monitor
    /// block. A `monitorexit` on anything else is JVMS §6.5's `IllegalMonitorStateException`.
    /// `None` for a frame that never entered one, as most do not.
    entered_monitors: Option<Box<Vec<i32>>>,
}

/// The place in the code of a method that is none.
const NO_PC: u32 = u32::MAX;

/// The handlers of a method: which instructions each is for, and which exceptions it catches.
pub struct ExceptionTable {
    table: Vec<ExceptionTableRecord>,
    /// For each entry, whether it catches an exception, by the class of the exception. The
    /// class tells, and tells the same every time, so the names of the classes are compared
    /// once for a class of exceptions and an entry. Made when the first exception comes by an
    /// entry that catches a class: to the tables of most methods no exception ever comes.
    caught: OnceBox<Box<[ByClass]>>,
}

/// Shows the entries, which are what the table is: not the answers that were found by them.
impl std::fmt::Debug for ExceptionTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExceptionTable")
            .field("table", &self.table)
            .finish()
    }
}

impl ExceptionTable {
    pub fn new(table: Vec<ExceptionTableRecord>) -> Self {
        Self {
            table,
            caught: OnceBox::new(),
        }
    }

    /// The entries of the table, in the order a handler is looked for.
    pub(crate) fn records(&self) -> &[ExceptionTableRecord] {
        &self.table
    }

    /// Where the method goes on when the instruction at `pc` throws an exception of the class
    /// `of_exception`: the handler of the first entry that is for the instruction and catches
    /// the exception (JVMS §2.10). `None` if no entry does, and the exception leaves the
    /// method.
    ///
    /// `is_one_of` tells whether the exception is one of a class, by the name of the class.
    /// It is asked the first time an exception of its class comes by an entry, and what it
    /// tells is kept.
    pub(crate) fn find_exception_handler(
        &self,
        of_exception: ClassKey,
        pc: u16,
        mut is_one_of: impl FnMut(&str) -> Result<bool>,
    ) -> Result<Option<u16>> {
        for (number, record) in self.table.iter().enumerate() {
            if pc < record.start_pc() || pc >= record.end_pc() {
                continue;
            }
            let catches = match record.catch_type() {
                CatchType::Any => true,
                CatchType::Class(catch_type) => {
                    let caught = &self.caught()[number];
                    match caught.get(of_exception) {
                        Some(catches) => catches,
                        None => {
                            let catches = is_one_of(catch_type)?;
                            caught.keep(of_exception, catches);
                            catches
                        }
                    }
                }
            };
            if catches {
                trace!("ATHROW -> found exception handler: {record:?} at pc={pc} for an exception of {of_exception:?}");
                return Ok(Some(record.handler_pc()));
            }
        }

        Ok(None)
    }

    /// What each entry was found to catch.
    fn caught(&self) -> &[ByClass] {
        self.caught
            .get_or_init(|| Box::new(self.table.iter().map(|_| ByClass::new()).collect()))
    }
}

/// One segment of a thread's Java stack: the frames an interpreter run pushes, on top of those of
/// the runs it was started from.
///
/// Its layout is fixed, for code that the just-in-time compiler generates (`docs/jit.md` §4.6).
#[derive(Debug)]
#[repr(C)]
pub struct StackFrames {
    frames: Frames,
    /// Where the slots of the frames go: what the segments below leave of the slots of the thread.
    room: Room,
    /// How far up the thread's Java stack they may go before a call raises `StackOverflowError`. See
    /// `execution_engine::thread_stack`.
    stack_end: usize,
}

/// Where compiled code finds what it needs of the frames of a run, and of a frame, in bytes from the
/// start of each.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PlacesOfFrames {
    /// In a [`StackFrames`]: where the next frame goes.
    pub(crate) next_at: i32,
    /// In a [`StackFrame`], its fields. The `ex_pc` is right after the `bci`, and the two are
    /// written as one word.
    pub(crate) pc_at: i32,
    pub(crate) bci_at: i32,
    pub(crate) top_at: i32,
    pub(crate) left_to_the_vm_at: i32,
    pub(crate) inside_at: i32,
    pub(crate) slots_at: i32,
    pub(crate) own_slots_at: i32,
    pub(crate) bytes_of_a_frame: i32,
}

impl StackFrames {
    /// The places, which `repr(C)` fixes.
    pub(crate) const PLACES: PlacesOfFrames = {
        use std::mem::offset_of;
        let frames = offset_of!(StackFrames, frames);
        assert!(offset_of!(StackFrame, ex_pc) == offset_of!(StackFrame, bci) + 4);
        assert!(offset_of!(StackFrame, slots) == FrameMethod::BYTES_THAT_ARE_COPIED);
        PlacesOfFrames {
            next_at: (frames + Frames::NEXT_AT) as i32,
            pc_at: offset_of!(StackFrame, pc) as i32,
            bci_at: offset_of!(StackFrame, bci) as i32,
            top_at: offset_of!(StackFrame, top) as i32,
            left_to_the_vm_at: offset_of!(StackFrame, left_to_the_vm) as i32,
            inside_at: offset_of!(StackFrame, inside) as i32,
            slots_at: offset_of!(StackFrame, slots) as i32,
            own_slots_at: offset_of!(StackFrame, own_slots) as i32,
            bytes_of_a_frame: size_of::<StackFrame>() as i32,
        }
    };

    /// An empty segment of the current thread's Java stack, for a run of the interpreter that
    /// starts. Its frames and their slots go right after those of the run that it is started
    /// from, and it takes no memory of its own.
    pub fn new_segment() -> Self {
        let (frames, room) = JavaThread::what_a_run_starts_with();
        StackFrames {
            frames,
            room,
            stack_end: thread_stack::stack_end(),
        }
    }

    /// Where the frames of a run inside the run of this segment go.
    pub(crate) fn frames_above(&self) -> Frames {
        self.frames.above()
    }

    /// What the frames of the segment leave of the slots of the thread, for a segment above it.
    pub(crate) fn room_above(&self) -> Room {
        match self.frames.newest().map(StackFrame::end_of_the_slots) {
            None => self.room,
            Some(end) if self.room.has(end, 0) => self.room.above(end),
            // the newest frame has slots of its own, and so have all above it
            Some(_) => Room::NONE,
        }
    }

    /// `frames`, a segment of no thread's stack and with no limit to it.
    #[cfg(test)]
    pub fn new(frames: Vec<StackFrame>) -> Self {
        StackFrames {
            stack_end: usize::MAX,
            frames: Frames::of_no_thread(frames),
            room: Room::NONE,
        }
    }

    /// Whether the Java stack has room for one more frame, whose slots end at `slots_end`.
    #[inline(always)]
    fn has_stack_for(&self, slots_end: *const Slot) -> bool {
        // slots that are not in the memory of the thread come after all of it
        let slots_end = match self.room.has(slots_end.cast_mut(), 0) {
            true => slots_end,
            false => self.room.end().cast_const(),
        };
        let after = self.frames.next().wrapping_add(1);
        thread_stack::place_on_stack(after, slots_end) <= self.stack_end && !self.frames.is_full()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, StackFrame> {
        self.frames.iter()
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.frames.has_none()
    }

    /// Where the next frame goes: right after the one on top.
    #[cfg_attr(not(feature = "jit"), allow(dead_code))]
    pub(crate) fn next(&self) -> *const StackFrame {
        self.frames.next()
    }

    /// How high the frames of the segment go ([`Frames::height`]): to tell whether the frame on top
    /// is the one that was.
    #[inline(always)]
    pub(crate) fn height(&self) -> usize {
        self.frames.height()
    }

    /// How many frames the segment has.
    pub(crate) fn len(&self) -> usize {
        self.frames.len()
    }

    #[inline(always)]
    pub fn last(&self) -> Option<&StackFrame> {
        self.frames.newest()
    }

    #[inline(always)]
    pub fn last_mut(&mut self) -> Option<&mut StackFrame> {
        self.frames.newest_mut()
    }

    /// Pushes a new stack frame onto the stack frames, charging it to the thread's Java stack.
    /// With no room left there for it (JVMS §2.5.2), it pushes nothing and fails with
    /// [`ErrorKind::StackOverflow`], for the call to raise `StackOverflowError` where the frame
    /// would have gone.
    ///
    /// [`ErrorKind::StackOverflow`]: crate::vm::error::ErrorKind::StackOverflow
    pub fn new_frame(&mut self, frame: StackFrame) -> Result<()> {
        if !self.has_stack_for(frame.end_of_the_slots()) {
            return Err(Error::stack_overflow());
        }
        jit::count_call(frame.method);
        self.frames.push(frame);
        Ok(())
    }

    /// Pushes a new frame of `method` for a call of it with `arguments`, as [`Self::new_frame`]
    /// pushes one, and returns it. The arguments are in its first locals, the receiver first:
    /// each as a reference if `references` says so of it, which is what tells, as the arguments
    /// come with no tags of their own.
    pub(crate) fn new_frame_of(
        &mut self,
        method: &'static FrameMethod,
        arguments: &[i32],
        references: &[bool],
    ) -> Result<&mut StackFrame> {
        self.new_frame_with(
            method,
            method.locals,
            method.operand_stack,
            arguments,
            references,
        )
    }

    /// Pushes a synthetic frame for a call of the native method `method` with `arguments`, and
    /// returns it.
    ///
    /// The frame is never run by the interpreter loop; it exists so that a native method
    /// appears on the thread's stack chain (e.g. as `(Native Method)` in stack traces) while it
    /// runs, including when it calls back into Java.
    ///
    /// It does carry the call's arguments as locals, as [`Self::new_frame_of`] puts them there.
    /// They were popped off the caller's operand stack before dispatch, so this frame is the only
    /// place a reference argument — the receiver included — can be seen as a root while the
    /// native runs. That window is not brief: resolving a native symbol re-enters Java, and any
    /// native may call back.
    pub(crate) fn new_native_frame_of(
        &mut self,
        method: &'static FrameMethod,
        arguments: &[i32],
        references: &[bool],
    ) -> Result<&mut StackFrame> {
        self.new_frame_with(method, arguments.len(), 0, arguments, references)
    }

    /// Pushes a new frame of `method` for a call of it by the frame on top, and returns it.
    /// The arguments of the call are the values on top of the operand stack of that frame,
    /// one for each of `references`, the receiver first. They are moved from there into the
    /// first locals of the new frame, with no stop on the way: each as a reference if
    /// `references` says so of it, as [`Self::new_frame_of`] has them.
    ///
    /// It fails as [`Self::new_frame`] does where the Java stack has no room, with the
    /// arguments still where they were.
    pub(crate) fn new_frame_of_a_call(
        &mut self,
        method: &'static FrameMethod,
        references: &[bool],
    ) -> Result<&mut StackFrame> {
        let (locals, operand_stack) = (method.locals, method.operand_stack);
        let no_frame = || Error::new_execution("No stack frame");
        let caller = self.frames.newest().ok_or_else(no_frame)?;
        let from = caller
            .top()
            .checked_sub(references.len())
            .filter(|from| *from >= caller.local_count() && references.len() <= locals)
            .ok_or_else(|| caller.has_not_the_arguments(method, references.len()))?;
        // SAFETY: `from` is not past the slots of the frame.
        let arguments = unsafe { caller.slots.add(from) };
        let count = locals + operand_stack;
        if !self.has_stack_for(arguments.wrapping_add(count)) {
            return Err(Error::stack_overflow());
        }
        let frame = if self.room.has(arguments, count) {
            // SAFETY: the slots from there on are in the memory of the thread. The caller is done
            // with them: its operand stack ends below the arguments from here on.
            unsafe {
                for (index, is_reference) in references.iter().enumerate() {
                    let argument = arguments.add(index);
                    let value = argument.read().value();
                    argument.write(match is_reference {
                        true => Slot::Ref(value),
                        false => Slot::Value(value),
                    });
                }
                for local in references.len()..locals {
                    arguments.add(local).write(Slot::Value(0));
                }
                let mut frame = StackFrame::at_its_start(method, arguments, count, None, locals);
                // what is returned gets where the arguments are: on the operand stack of the caller
                frame.left_to_the_vm = false;
                frame
            }
        } else {
            let mut frame = StackFrame::with_own_slots(method, locals, operand_stack);
            // SAFETY: the arguments are in slots of the caller, which are not those of the frame.
            let arguments = unsafe { std::slice::from_raw_parts(arguments, references.len()) };
            for (index, (argument, is_reference)) in arguments.iter().zip(references).enumerate() {
                frame.set_local_slot(
                    index,
                    match is_reference {
                        true => Slot::Ref(argument.value()),
                        false => Slot::Value(argument.value()),
                    },
                );
            }
            frame
        };
        let caller = self.frames.newest_mut().ok_or_else(no_frame)?;
        caller.top = from as u32;

        jit::count_call(method);
        self.frames.push(frame);
        self.frames.newest_mut().ok_or_else(no_frame)
    }

    fn new_frame_with(
        &mut self,
        method: &'static FrameMethod,
        locals: usize,
        operand_stack: usize,
        arguments: &[i32],
        references: &[bool],
    ) -> Result<&mut StackFrame> {
        let room = self.room_above();
        let count = locals + operand_stack;
        let mut frame = if room.has(room.start(), count) {
            // SAFETY: no frame has these slots: they are above those of the newest one, and a
            // segment is of the newest run of its thread while it gets frames.
            unsafe {
                for local in 0..locals {
                    room.start().add(local).write(Slot::Value(0));
                }
                StackFrame::at_its_start(method, room.start(), count, None, locals)
            }
        } else {
            StackFrame::with_own_slots(method, locals, operand_stack)
        };
        frame.set_arguments(arguments, references);
        self.new_frame(frame)?;
        self.frames
            .last_mut()
            .ok_or_else(|| Error::new_execution("No stack frame"))
    }

    /// Pops the top stack frame from the stack frames, and tells whether there was one.
    /// Resets the exception program counter (ex_pc) of the next frame if it exists since it is normal stack unwinding.
    pub fn exit_frame(&mut self) -> bool {
        let popped = self.pop();

        // Resetting the exception program counter (ex_pc) of the next frame is an intentional
        // part of the normal stack unwinding process.
        if let Some(next_frame) = self.frames.newest_mut() {
            next_frame.reset_ex_pc();
            // the call returned to it: a way in to its code, if its method has any
            next_frame.at_a_way_in = true;
        }

        popped
    }

    /// Pops the top stack frame from the stack frames, and tells whether there was one.
    /// Doesn't reset the exception program counter (ex_pc) of the next frame since it is not normal stack unwinding, and it will be used for correct exception handling.
    pub fn propagate_exception(&mut self) -> bool {
        self.pop()
    }

    /// Releases the monitors of every frame still on the stack, newest first, and empties it: for
    /// a segment that an error discards rather than unwinds. The frames are gone either way, and
    /// the monitors their `synchronized` methods held must not stay owned by a thread that will
    /// never exit them.
    pub fn release_held_monitors(&mut self) {
        while self.pop() {}
    }

    /// Pops the top stack frame from the stack frames, and tells whether there was one,
    /// releasing the monitor its `synchronized` method held: a method gives its monitor up on
    /// every exit, a return as much as an exception unwinding through it (JVMS §2.11.10). A
    /// monitor the method body already gave up itself (through JNI `MonitorExit`, say) is left
    /// alone, as HotSpot leaves it.
    #[inline(always)]
    fn pop(&mut self) -> bool {
        let Some(frame) = self.frames.newest() else {
            return false;
        };
        if let Some(obj_ref) = frame.held_monitor() {
            if !monitor::exit_if_owned(obj_ref) {
                trace!(
                    "the frame of {} gave up the monitor of {obj_ref} before its exit",
                    frame.method_name()
                );
            }
        }
        self.frames.pop();
        true
    }
}

impl StackFrame {
    /// A frame of `method`, at its first instruction, with nothing in its locals yet.
    #[cfg(test)]
    pub fn new(method: &'static FrameMethod) -> Self {
        Self::with_own_slots(method, method.locals, method.operand_stack)
    }

    /// A frame of `method` at its first instruction, with as many locals and slots of operand stack
    /// as told, in a piece of memory of its own.
    fn with_own_slots(method: &'static FrameMethod, locals: usize, operand_stack: usize) -> Self {
        let mut own = Box::new(vec![Slot::Value(0); locals + operand_stack]);
        let (slots, count) = (own.as_mut_ptr(), own.len());
        // SAFETY: the slots are where they are for as long as the frame has them: nothing is added.
        unsafe { Self::at_its_start(method, slots, count, Some(own), locals) }
    }

    /// A frame of `method` at its first instruction, with the `count` slots at `slots`, of which
    /// the first `locals` are its locals, and nothing on its operand stack.
    ///
    /// # Safety
    ///
    /// The slots are there for as long as the frame lives, each of them written before, and nobody
    /// else reads or writes one meanwhile.
    unsafe fn at_its_start(
        method: &'static FrameMethod,
        slots: *mut Slot,
        count: usize,
        own_slots: Option<Box<Vec<Slot>>>,
        locals: usize,
    ) -> Self {
        StackFrame {
            method,
            bytecode: &method.bytecode,
            pc: 0,
            bci: 0,
            ex_pc: NO_PC,
            held_monitor: None,
            entered_monitors: None,
            slots,
            slot_count: count as u32,
            own_slots,
            locals: locals as u32,
            top: locals as u32,
            at_a_way_in: true,
            left_to_the_vm: true,
            inside: 0,
            _nothing: [0; 5],
        }
    }

    /// The words that a frame of `method` starts with when compiled code calls the method, up to
    /// where its slots are. The code enters the method by itself, so the frame has no note of a
    /// way in.
    fn words_to_copy(method: &'static FrameMethod) -> [u64; WORDS_THAT_ARE_COPIED] {
        let (locals, count) = (method.locals, method.locals + method.operand_stack);
        // SAFETY: the frame has no slots, and nobody asks it for one.
        let mut frame =
            unsafe { Self::at_its_start(method, std::ptr::null_mut(), count, None, locals) };
        (frame.at_a_way_in, frame.left_to_the_vm) = (false, false);
        // SAFETY: a frame is longer than these words, is where a word can be, and has no byte
        // before its slots that is not written.
        unsafe {
            std::ptr::from_ref(&frame)
                .cast::<[u64; WORDS_THAT_ARE_COPIED]>()
                .read()
        }
    }

    /// Writes to `place`, where a frame was, that what comes there owns no slots and no monitors:
    /// compiled code makes a frame there and writes neither.
    ///
    /// # Safety
    ///
    /// `place` is a place for a frame, and the one that was there is dropped.
    #[inline(always)]
    pub(crate) unsafe fn leaves_nothing_at(place: *mut Self) {
        // SAFETY: two fields of the place, which hold nothing to drop any more.
        unsafe {
            (&raw mut (*place).own_slots).write(None);
            (&raw mut (*place).entered_monitors).write(None);
        }
    }

    // The numbers of its slots, as numbers of slots are everywhere else.

    /// How many locals the frame has.
    #[inline(always)]
    fn local_count(&self) -> usize {
        self.locals as usize
    }

    /// Where the next value pushed goes.
    #[inline(always)]
    fn top(&self) -> usize {
        self.top as usize
    }

    /// How many slots the frame has.
    #[inline(always)]
    fn slot_count(&self) -> usize {
        self.slot_count as usize
    }

    /// One past the last slot of the frame.
    fn end_of_the_slots(&self) -> *mut Slot {
        self.slots.wrapping_add(self.slot_count())
    }

    /// The slots from `from` up to `to`, which are slots of the frame.
    #[inline(always)]
    fn slots_of(&self, from: usize, to: usize) -> &[Slot] {
        debug_assert!(from <= to && to <= self.slot_count());
        // SAFETY: slots of the frame, which nothing writes while the frame is borrowed. A frame
        // that was called has some of those above the top of the operand stack, where nobody asks.
        unsafe { std::slice::from_raw_parts(self.slots.add(from), to - from) }
    }

    /// The error of a call of `method` with `chunks` chunks of arguments which this frame has
    /// not on its operand stack, or which the method has no locals for.
    #[cold]
    fn has_not_the_arguments(&self, method: &FrameMethod, chunks: usize) -> Error {
        Error::new_execution(&format!(
            "a call of {}.{} takes {chunks} chunks of arguments: the operand stack of {}.{} has \
             {}, and the method has {} locals",
            method.class_name,
            method.method_name,
            self.method.class_name,
            self.method.method_name,
            self.operand_stack_depth(),
            method.locals
        ))
    }

    /// The values of the `chunks` slots on top of the operand stack, the lowest first, or of
    /// as many as it has: for the log, which tells the arguments of a call before they are
    /// moved.
    pub(crate) fn values_on_top(&self, chunks: usize) -> Vec<i32> {
        let from = self.top().saturating_sub(chunks).max(self.local_count());
        self.slots_of(from, self.top())
            .iter()
            .map(Slot::value)
            .collect()
    }

    /// Where the slots of the frame are, its locals first and its operand stack after them:
    /// for compiled code, which reads and writes them there. They do not move while the frame
    /// lives.
    pub(crate) fn slots_for_compiled_code(&mut self) -> *mut Slot {
        self.slots
    }

    /// How many slots the operand stack has.
    pub(crate) fn operand_stack_depth(&self) -> usize {
        (self.top - self.locals) as usize
    }

    /// Makes the operand stack `depth` slots deep, with what is in its slots: compiled code
    /// puts values there by itself, and tells the depth when it calls the VM.
    pub(crate) fn set_operand_stack_depth(&mut self, depth: usize) {
        debug_assert!(self.local_count() + depth <= self.slot_count());
        self.top = self.locals + depth as u32;
    }

    /// The value of the slot of the operand stack that is `below` slots below its top: one for
    /// the slot on top. `None` if the operand stack is not so deep.
    ///
    /// A call on an object asks it for the object, each time: it is a part of who asks.
    #[cfg_attr(optimized, inline(always))]
    pub(crate) fn value_below_the_top(&self, below: usize) -> Option<i32> {
        let at = self.top().checked_sub(below)?;
        (below > 0 && at >= self.local_count()).then(|| self.slots_of(at, self.top())[0].value())
    }

    /// A call by the frame has returned, and left `slots` slots on top of the operand stack, which
    /// are written: the code of the method that was called does not tell the frame by itself.
    pub(crate) fn got_back_from_a_call(&mut self, slots: u32) {
        debug_assert!(self.top + slots <= self.slot_count);
        self.top += slots;
        self.reset_ex_pc();
        self.at_a_way_in = true;
    }

    /// How many frames below this one that of the compiled code is which made it
    /// (`jit::translate::inside`).
    pub(crate) fn is_inside(&self) -> usize {
        usize::from(self.inside)
    }

    /// The frame is run by itself from here on: by the interpreter, or by the code of its method.
    pub(crate) fn is_inside_no_more(&mut self) {
        self.inside = 0;
    }

    /// Whether the frame is at a way in, with the note of it taken away: it is at one once
    /// for each time it got there.
    pub(crate) fn take_way_in(&mut self) -> bool {
        std::mem::take(&mut self.at_a_way_in)
    }

    /// Whether the frame has the note that it is at a way in, which stays with it.
    pub(crate) fn is_at_a_way_in(&self) -> bool {
        self.at_a_way_in
    }

    /// Notes that the frame is at a way in: at the handler that caught an exception in it.
    pub(crate) fn note_way_in(&mut self) {
        self.at_a_way_in = true;
    }

    /// Where the fields the instructions of this frame mean are kept once found, if anywhere.
    pub(crate) fn field_refs(&self) -> Option<&'static FieldRefs> {
        self.method.refs.map(Refs::fields)
    }

    /// Where the methods the instructions of this frame call are kept once found, if anywhere.
    pub(crate) fn method_refs(&self) -> Option<&'static MethodRefs> {
        self.method.refs.map(Refs::methods)
    }

    /// Where the classes the instructions of this frame name are kept once found, if anywhere.
    pub(crate) fn class_refs(&self) -> Option<&'static ClassRefs> {
        self.method.refs.map(Refs::classes)
    }

    /// Where what the call sites of this frame give is kept once they are linked, if anywhere.
    pub(crate) fn call_site_refs(&self) -> Option<&'static CallSiteRefs> {
        self.method.refs.map(Refs::call_sites)
    }

    /// Where the constants the instructions of this frame load are kept once found, if
    /// anywhere.
    pub(crate) fn constant_refs(&self) -> Option<&'static ConstantRefs> {
        self.method.refs.map(Refs::constants)
    }

    /// The object this frame constructs, if it is one of the constructor of `java.lang.Object`:
    /// when that returns, the object is constructed as far as finalization goes, whatever the
    /// constructors of its own class go on to do.
    pub(crate) fn constructed_object(&self) -> Option<i32> {
        self.method
            .object_constructor
            .then(|| self.locals().first().map_or(0, Slot::value))
    }

    /// The locals of the frame and what is on its operand stack, for a test that compares two
    /// frames slot by slot, tags and all.
    #[cfg(test)]
    pub(crate) fn slots_for_a_test(&self) -> (&[Slot], &[Slot]) {
        (self.locals(), self.operand_stack())
    }

    /// A bare frame with no bytecode, for tests that exercise slot handling rather than execution.
    #[cfg(test)]
    pub(crate) fn for_test(locals_size: usize, stack_size: usize) -> Self {
        let method = FrameMethod::new(
            Arc::new("test:()V".to_string()),
            Arc::new("Test".to_string()),
            locals_size,
            stack_size,
            Arc::new(Vec::new()),
            Arc::new(BTreeMap::new()),
            Arc::new(ExceptionTable::new(Vec::new())),
        );
        Self::new(method.kept())
    }

    /// A copy of the frame, which holds no monitor, with slots of its own.
    #[cfg(test)]
    pub(crate) fn copy_for_a_test(&self) -> Self {
        assert_eq!(self.monitors().count(), 0);
        let operand_stack = self.slot_count() - self.local_count();
        let mut copy = Self::with_own_slots(self.method, self.local_count(), operand_stack);
        let own = copy.own_slots.as_mut().expect("just made");
        own[..self.top()].copy_from_slice(self.slots_of(0, self.top()));
        (copy.pc, copy.bci, copy.ex_pc) = (self.pc, self.bci, self.ex_pc);
        (copy.top, copy.at_a_way_in) = (self.top, self.at_a_way_in);
        copy
    }

    /// Puts the arguments of the call the frame is for in its first locals. See
    /// [`StackFrames::new_frame_of`].
    fn set_arguments(&mut self, arguments: &[i32], references: &[bool]) {
        for (index, (&argument, &is_reference)) in arguments.iter().zip(references).enumerate() {
            self.set_local_slot(
                index,
                match is_reference {
                    true => Slot::Ref(argument),
                    false => Slot::Value(argument),
                },
            );
        }
    }

    #[inline(always)]
    fn locals(&self) -> &[Slot] {
        self.slots_of(0, self.local_count())
    }

    fn operand_stack(&self) -> &[Slot] {
        self.slots_of(self.local_count(), self.top())
    }

    // From here on, what the handlers of the instructions read and write of a frame is forced
    // inline: each is a load or a store with a check, and a call of it costs more than what it
    // does.
    #[inline(always)]
    pub fn pc(&self) -> usize {
        self.pc
    }

    /// Start pc of the instruction currently being dispatched. See the `bci` field.
    #[inline(always)]
    pub fn bci(&self) -> usize {
        self.bci as usize
    }

    /// Records the start pc of the instruction about to be dispatched. Called by the interpreter
    /// loop before the opcode's operands are read, and before it polls: whoever lists the roots
    /// of the frame goes by the instruction it is at ([`Self::ref_slots`]).
    #[inline(always)]
    pub fn set_bci(&mut self, bci: usize) {
        self.bci = bci as u32;
    }

    /// The name of the class whose code the frame runs. It is the method's, and so there for
    /// whoever goes on to change the frames while it has the name.
    #[inline(always)]
    pub fn current_class_name(&self) -> &'static str {
        &self.method.class_name
    }

    /// The code of the method of the frame, for an instruction that reads its operands where
    /// they are: a switch reads its table so.
    #[inline(always)]
    pub fn code(&self) -> &'static [u8] {
        self.bytecode
    }

    #[inline(always)]
    pub fn get_bytecode_byte(&self) -> u8 {
        self.bytecode[self.pc()]
    }

    #[inline(always)]
    pub fn get_two_bytes_ahead(&self) -> i16 {
        let branchbyte1 = self.bytecode[self.pc() + 1] as u16;
        let branchbyte2 = self.bytecode[self.pc() + 2] as u16;

        ((branchbyte1 << 8) | branchbyte2) as i16
    }

    #[inline(always)]
    pub fn get_four_bytes_ahead(&self) -> i32 {
        let byte1 = self.bytecode[self.pc() + 1] as u32;
        let byte2 = self.bytecode[self.pc() + 2] as u32;
        let byte3 = self.bytecode[self.pc() + 3] as u32;
        let byte4 = self.bytecode[self.pc() + 4] as u32;

        ((byte1 << 24) | (byte2 << 16) | (byte3 << 8) | byte4) as i32
    }

    #[inline(always)]
    pub fn extract_one_byte(&mut self) -> u8 {
        self.incr_pc();
        self.get_bytecode_byte()
    }

    #[inline(always)]
    pub fn extract_two_bytes(&mut self) -> i16 {
        let high = self.extract_one_byte() as i16;
        let low = self.extract_one_byte() as i16;

        (high << 8) | (low)
    }

    #[inline(always)]
    pub fn incr_pc(&mut self) {
        self.advance_pc(1)
    }

    /// Moves the pc by `offset`. A move backward is a round of a loop, which the just-in-time
    /// compiler counts.
    #[inline(always)]
    pub fn advance_pc(&mut self, offset: i16) {
        if offset >= 0 {
            self.pc += offset as usize;
        } else {
            self.pc -= offset.unsigned_abs() as usize;
            if jit::on() {
                // the head of a loop is a way in to the code of the method, if it has any
                self.at_a_way_in = true;
                jit::count_loop_round(self.method);
            }
        }
    }

    /// [`Self::advance_pc`] for an offset of 32 bits, which `goto_w` and the switches have.
    #[inline(always)]
    pub fn advance_pc_wide(&mut self, offset: i32) {
        if offset >= 0 {
            self.pc += offset as usize;
        } else {
            self.pc -= offset.unsigned_abs() as usize;
            if jit::on() {
                // the head of a loop is a way in to the code of the method, if it has any
                self.at_a_way_in = true;
                jit::count_loop_round(self.method);
            }
        }
    }

    #[inline(always)]
    pub fn set_pc(&mut self, pc: usize) {
        self.pc = pc;
    }

    /// Stores the current program counter (PC) in the exception PC (ex_pc) field.
    #[inline(always)]
    pub fn store_ex_pc(&mut self) {
        self.ex_pc = self.pc as u32;
    }

    /// Resets the exception program counter (ex_pc) to None.
    #[inline(always)]
    pub fn reset_ex_pc(&mut self) {
        self.ex_pc = NO_PC;
    }

    /// Records that this frame's `synchronized` method holds the monitor of `obj_ref`, for
    /// [`StackFrames`] to release when the frame is popped. See the `held_monitor` field.
    pub fn hold_monitor(&mut self, obj_ref: i32) {
        // no object is `null`, whose reference is 0
        self.held_monitor = NonZeroI32::new(obj_ref);
        self.left_to_the_vm = true;
    }

    /// The object whose monitor this frame's `synchronized` method holds, if any.
    pub fn held_monitor(&self) -> Option<i32> {
        self.held_monitor.map(NonZeroI32::get)
    }

    /// Records that a `monitorenter` of this frame acquired `obj_ref`. See `entered_monitors`.
    pub fn note_monitor_entered(&mut self, obj_ref: i32) {
        self.entered_monitors.get_or_insert_default().push(obj_ref);
        self.left_to_the_vm = true;
    }

    /// Forgets the most recent `monitorenter` of `obj_ref` by this frame, for its `monitorexit`,
    /// and tells whether there was one to forget.
    pub fn forget_monitor_entered(&mut self, obj_ref: i32) -> bool {
        let Some(entered_monitors) = &mut self.entered_monitors else {
            return false;
        };
        let mut entered = entered_monitors.iter();
        match entered.rposition(|&entered| entered == obj_ref) {
            Some(position) => {
                entered_monitors.remove(position);
                true
            }
            None => false,
        }
    }

    pub fn clear_stack(&mut self) {
        self.top = self.locals;
    }

    #[inline(always)]
    pub fn push<T: StackValue>(&mut self, stack_value: T) -> Result<()> {
        match stack_value.push_onto(self) {
            Ok(()) => Ok(()),
            Err(e) => Err(self.push_failed(e)),
        }
    }

    #[cold]
    #[inline(never)]
    fn push_failed(&self, e: Error) -> Error {
        Error::new_execution(&format!("Reason: {e}; Current Frame: {self}"))
    }

    #[inline(always)]
    pub fn pop<T: StackValue>(&mut self) -> T {
        T::pop_from(self)
    }

    /// Pushes non-reference bits, leaving the slot untagged so a root scan skips it.
    #[inline(always)]
    pub(crate) fn push_raw(&mut self, val: i32) -> Result<()> {
        self.push_slot(Slot::Value(val))
    }

    /// Pops a slot's raw bits, discarding its tag. Popping never needs the tag: the opcode already
    /// knows what it asked for, and the value leaves the frame either way.
    #[inline(always)]
    pub(crate) fn pop_raw(&mut self) -> i32 {
        self.pop_slot().value()
    }

    /// Pushes a slot **with its tag intact**, the slot-level counterpart of [`Self::push_raw`].
    ///
    /// Like `push_raw` this is the low-level primitive reached through a [`StackValue`] impl, and
    /// it reports a stack overflow bare. Call [`Self::push`] instead: it routes here via
    /// `Slot`'s impl and adds the failing frame to the error. Opcodes that relocate values whose
    /// type they do not know (`dup`, `swap`, ...) push a `Slot` for exactly that reason — going
    /// through `push_raw` would strip the reference tag off every value they touch.
    #[inline(always)]
    pub(crate) fn push_slot(&mut self, slot: Slot) -> Result<()> {
        if self.top >= self.slot_count {
            return Err(Self::no_room());
        }
        // SAFETY: a slot of the frame.
        unsafe { self.slots.add(self.top()).write(slot) };
        self.top += 1;
        Ok(())
    }

    #[cold]
    #[inline(never)]
    fn no_room() -> Error {
        Error::new_execution("Exceeded max stack size")
    }

    /// Pops a slot with its tag intact; the counterpart of [`Self::push_slot`], and likewise
    /// reached through [`Self::pop`] rather than called directly.
    #[inline(always)]
    pub(crate) fn pop_slot(&mut self) -> Slot {
        assert!(self.top > self.locals, "Empty stack");
        self.top -= 1;
        // SAFETY: a slot of the frame, whose top was above it.
        unsafe { self.slots.add(self.top()).read() }
    }

    #[inline(always)]
    pub fn set_local<T: StackValue>(&mut self, index: usize, stack_value: T) {
        stack_value.set(index, self);
    }

    #[inline(always)]
    pub fn get_local<T: StackValue>(&mut self, index: usize) -> T {
        T::get(index, self)
    }

    /// Stores non-reference bits in a local. See [`Self::push_raw`].
    #[inline(always)]
    pub fn set_local_raw(&mut self, index: usize, val: i32) {
        self.set_local_slot(index, Slot::Value(val));
    }

    #[inline(always)]
    pub fn get_local_raw(&self, index: usize) -> i32 {
        self.get_local_slot(index).value()
    }

    /// Stores a local with its tag intact; the locals counterpart of [`Self::push_slot`], reached
    /// through [`Self::set_local`].
    #[inline(always)]
    pub(crate) fn set_local_slot(&mut self, index: usize, slot: Slot) {
        assert!(index < self.local_count(), "No local at index");
        // SAFETY: a local of the frame.
        unsafe { self.slots.add(index).write(slot) };
    }

    /// Reads a local with its tag intact; the counterpart of [`Self::set_local_slot`], reached
    /// through [`Self::get_local`].
    #[inline(always)]
    pub(crate) fn get_local_slot(&self, index: usize) -> Slot {
        *self.locals().get(index).expect("No value at index")
    }

    /// Every heap reference this frame holds, in locals and on the operand stack — the frame's
    /// contribution to a garbage collector's root set.
    ///
    /// Only slots the interpreter tagged are reported, so an `int` that happens to equal a live
    /// reference is not mistaken for one.
    ///
    /// Of the locals, only those the method still holds a reference in at the instruction it is
    /// at ([`ReferenceLocals`]). A variable that went out of scope leaves its reference behind in
    /// its slot, and the object is not held for that.
    pub(crate) fn ref_slots(&self) -> impl Iterator<Item = i32> + '_ {
        let held = self.method.reference_locals.as_ref().and_then(|locals| {
            locals.at(
                self.bci(),
                self.bytecode,
                &self.method.exception_table,
                self.local_count(),
            )
        });
        let locals = self
            .locals()
            .iter()
            .enumerate()
            .filter(move |(index, _)| held.map_or(true, |held| held.holds(*index)))
            .map(|(_, slot)| slot);
        locals
            .chain(self.operand_stack())
            .filter(|slot| slot.is_ref())
            .map(|slot| slot.value())
    }

    /// Every object this frame keeps alive: the ones its slots refer to, and the ones it holds
    /// the monitor of, which no slot has to refer to for as long as the monitor is held.
    pub(crate) fn roots(&self) -> impl Iterator<Item = i32> + '_ {
        self.ref_slots().chain(self.monitors())
    }

    /// The objects whose monitors this frame holds, in the order it got them.
    pub(crate) fn monitors(&self) -> impl Iterator<Item = i32> + '_ {
        let of_the_method = self.held_monitor().into_iter();
        of_the_method.chain(
            self.entered_monitors
                .iter()
                .flat_map(|entered| entered.iter().copied()),
        )
    }

    pub fn line_numbers(&self) -> &'static BTreeMap<u16, u16> {
        &self.method.line_numbers
    }

    pub fn exception_table(&self) -> &'static ExceptionTable {
        &self.method.exception_table
    }

    pub fn method_name(&self) -> &'static str {
        &self.method.method_name
    }

    /// What every frame of the method of this frame has of it.
    pub(crate) fn method(&self) -> &'static FrameMethod {
        self.method
    }

    /// Returns the exception program counter (ex_pc) if it is set, otherwise returns the current program counter (pc).
    pub fn ex_pc(&self) -> usize {
        match self.ex_pc {
            NO_PC => self.pc(),
            ex_pc => ex_pc as usize,
        }
    }
}

impl Display for StackFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            r#"StackFrame {{ method_name: "{}", pc: {}, ex_pc: {:?}, locals: {:?}, operand_stack: Stack {{ max_size: {}, data: {:?} }}, bytecode_ref: {:?}, current_class_name: "{}", line_numbers: {:?}, exception_table: {:?} }}"#,
            self.method.method_name,
            self.pc,
            (self.ex_pc != NO_PC).then_some(self.ex_pc),
            self.locals(),
            self.slot_count() - self.local_count(),
            self.operand_stack(),
            self.bytecode,
            self.method.class_name,
            self.method.line_numbers,
            self.method.exception_table,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(locals_size: usize, stack_size: usize) -> StackFrame {
        StackFrame::for_test(locals_size, stack_size)
    }

    #[test]
    fn should_report_no_roots_for_a_fresh_frame() {
        assert_eq!(frame(4, 4).ref_slots().count(), 0);
    }

    #[test]
    fn should_report_only_tagged_slots_as_roots() {
        let mut frame = frame(2, 2);
        frame.set_local(0, Slot::Ref(7));
        frame.set_local(1, 7i32);
        frame.push(Slot::Ref(9)).unwrap();
        frame.push(9i32).unwrap();

        // The untagged `7` and `9` are ordinary ints that merely look like references.
        assert_eq!(frame.ref_slots().collect::<Vec<_>>(), vec![7, 9]);
    }

    /// A frame of a method that declares an object in a loop, in local 1:
    /// `while (argument != 0) { Object o = null; }`.
    fn frame_of_a_loop() -> StackFrame {
        use crate::vm::execution_engine::opcode::*;
        #[rustfmt::skip]
        let code = vec![
            ILOAD_0,           // 0: the head of the loop
            IFEQ, 0, 8,        // 1: to 9
            ACONST_NULL,       // 4
            ASTORE_1,          // 5
            GOTO, 0xff, 0xfa,  // 6: to 0
            RETURN,            // 9
        ];
        let method = FrameMethod::new(
            Arc::new("loop:(I)V".to_string()),
            Arc::new("Test".to_string()),
            2,
            2,
            Arc::new(code),
            Arc::new(BTreeMap::new()),
            Arc::new(ExceptionTable::new(Vec::new())),
        )
        .with_reference_locals(Some(ReferenceLocals::new(&[false])));
        StackFrame::new(method.kept())
    }

    #[test]
    fn should_report_a_local_only_where_the_method_still_holds_it() {
        let mut frame = frame_of_a_loop();
        frame.set_local(1, Slot::Ref(7));

        // right after the store, in the round the object was made in
        frame.set_bci(6);
        assert_eq!(frame.ref_slots().collect::<Vec<_>>(), vec![7]);
        // at the head of the loop, which the first round gets to without it
        frame.set_bci(0);
        assert_eq!(frame.ref_slots().count(), 0);
        // and after the loop, though the slot holds the reference as before
        frame.set_bci(9);
        assert_eq!(frame.ref_slots().count(), 0);
        assert_eq!(frame.get_local_slot(1), Slot::Ref(7));
    }

    #[test]
    fn should_report_the_operand_stack_wherever_the_method_is() {
        let mut frame = frame_of_a_loop();
        frame.push(Slot::Ref(9)).unwrap();
        for bci in [0, 4, 9] {
            frame.set_bci(bci);
            assert_eq!(frame.ref_slots().collect::<Vec<_>>(), vec![9]);
        }
    }

    #[test]
    fn should_go_by_the_slots_alone_where_the_code_tells_nothing() {
        let mut frame = frame_of_a_loop();
        frame.set_local(1, Slot::Ref(7));
        // no instruction of the method is there
        frame.set_bci(40);
        assert_eq!(frame.ref_slots().collect::<Vec<_>>(), vec![7]);
    }

    #[test]
    fn should_treat_null_as_a_reference_slot() {
        let mut frame = frame(1, 1);
        frame.push(Slot::Ref(0)).unwrap();
        assert_eq!(frame.ref_slots().collect::<Vec<_>>(), vec![0]);
    }

    #[test]
    fn should_preserve_the_tag_across_a_slot_move() {
        let mut frame = frame(0, 2);
        frame.push(Slot::Ref(5)).unwrap();

        // What `dup` does: relocate a value of unknown type.
        let slot = frame.pop_slot();
        frame.push_slot(slot).unwrap();
        frame.push_slot(slot).unwrap();

        assert_eq!(frame.ref_slots().collect::<Vec<_>>(), vec![5, 5]);
    }

    #[test]
    fn should_drop_the_tag_when_a_primitive_overwrites_a_local() {
        let mut frame = frame(1, 0);
        frame.set_local(0, Slot::Ref(5));
        frame.set_local(0, 5i32);

        assert_eq!(frame.ref_slots().count(), 0);
    }

    /// `astore` then `aload`: the tag survives a trip through a local.
    #[test]
    fn should_carry_the_tag_between_stack_and_locals() {
        let mut frame = frame(1, 1);
        frame.push(Slot::Ref(-1)).unwrap();

        let stored: Slot = frame.pop();
        frame.set_local(0, stored);
        let loaded: Slot = frame.get_local(0);
        frame.push(loaded).unwrap();

        assert_eq!(loaded, Slot::Ref(-1));
        // Reported twice: the local still holds it, and so does the stack.
        assert_eq!(frame.ref_slots().collect::<Vec<_>>(), vec![-1, -1]);
    }

    /// What a test compares two frames by: every local, and what is on the operand stack and
    /// no more, each slot with its tag.
    #[test]
    fn should_tell_its_locals_and_its_operand_stack_slot_by_slot() {
        let mut frame = frame(2, 3);
        frame.set_local(1, Slot::Ref(7));
        frame.push(5i32).unwrap();
        frame.push(Slot::Ref(9)).unwrap();

        let (locals, operand_stack) = frame.slots_for_a_test();
        assert_eq!(locals, [Slot::Value(0), Slot::Ref(7)]);
        assert_eq!(operand_stack, [Slot::Value(5), Slot::Ref(9)]);

        let _: Slot = frame.pop();
        let (_, operand_stack) = frame.slots_for_a_test();
        assert_eq!(operand_stack, [Slot::Value(5)]);
    }

    /// A frame is at a way in to the compiled code of its method when it starts, when it is
    /// told so, and, with the compiler on, after a branch of it went backward: once for each
    /// time.
    #[test]
    fn should_say_once_that_it_is_at_a_way_in() {
        let mut frame = frame(1, 1);
        assert!(frame.take_way_in());
        assert!(!frame.take_way_in());

        frame.note_way_in();
        assert!(frame.take_way_in());
        assert!(!frame.take_way_in());

        // without the compiler nobody looks for a way in, and a loop round leaves no note
        frame.set_pc(10);
        frame.advance_pc(-10);
        frame.set_pc(10);
        frame.advance_pc_wide(-10);
        assert!(!frame.take_way_in());

        jit::turn_on_for_this_test();
        frame.set_pc(10);
        frame.advance_pc(3);
        assert!(!frame.take_way_in());
        frame.advance_pc(-13);
        assert!(frame.take_way_in());
        assert!(!frame.take_way_in());
        frame.set_pc(10);
        frame.advance_pc_wide(-10);
        assert!(frame.take_way_in());
    }

    /// A frame is written at each call.
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn should_be_eleven_words() {
        assert_eq!(size_of::<StackFrame>(), 88);
    }

    /// A native method's arguments live nowhere else while it runs: the caller popped them before
    /// dispatch. The synthetic frame is what keeps them reachable.
    #[test]
    fn should_report_a_native_frames_arguments_as_roots() {
        let method = FrameMethod::native(
            Arc::new("read:(Ljava/lang/Object;I)I".to_string()),
            Arc::new("Test".to_string()),
        );
        let mut stack_frames = StackFrames::new(vec![]);
        let frame = stack_frames
            .new_native_frame_of(method.kept(), &[3, 8, 64], &[true, true, false])
            .unwrap();

        assert_eq!(frame.ref_slots().collect::<Vec<_>>(), vec![3, 8]);
        assert_eq!(frame.get_local_slot(2), Slot::Value(64));
        // it has no operand stack to push on
        assert!(frame.push(1i32).is_err());
    }

    /// Raw bits from the heap carry no tag, and a `Slot` must never invent one. `aaload` and
    /// friends build `Slot::Ref` themselves instead.
    #[test]
    #[should_panic(expected = "cannot be rebuilt from untagged bits")]
    fn should_refuse_to_rebuild_a_slot_from_untagged_bits() {
        let _ = Slot::from_vec(&[5]);
    }

    /// Overflowing on a `Slot` must report the frame like every other push does. `dup`/`swap` move
    /// slots, so pushing one through `push` rather than `push_slot` is what keeps their overflows
    /// diagnosable.
    #[test]
    fn should_report_the_frame_when_a_slot_overflows_the_stack() {
        let mut frame = frame(0, 1);
        frame.push(Slot::Ref(1)).unwrap();

        let error = frame.push(Slot::Ref(2)).unwrap_err().to_string();

        assert!(error.contains("Exceeded max stack size"), "{error}");
        assert!(error.contains("Current Frame:"), "{error}");
        // The tagged slot already on the stack shows up in the dump.
        assert!(error.contains("#1"), "{error}");
    }

    /// The same overflow taken through the low-level primitive, which by design carries no frame
    /// context — `push` is what adds it, and adding it here too would double-wrap the message.
    #[test]
    fn should_report_a_bare_error_when_a_slot_overflows_via_the_primitive() {
        let mut frame = frame(0, 1);
        frame.push_slot(Slot::Ref(1)).unwrap();

        let error = frame.push_slot(Slot::Ref(2)).unwrap_err().to_string();

        assert!(error.contains("Exceeded max stack size"), "{error}");
        assert!(!error.contains("Current Frame:"), "{error}");
    }

    #[test]
    fn should_not_tag_the_halves_of_a_wide_value() {
        let mut frame = frame(2, 2);
        frame.push(i64::MAX).unwrap();
        frame.set_local(0, f64::MAX);

        assert_eq!(frame.ref_slots().count(), 0);
    }
}

#[cfg(test)]
mod frames_of_calls_tests {
    use super::*;
    use crate::vm::error::ErrorKind;

    fn method(locals: usize, operand_stack: usize) -> &'static FrameMethod {
        FrameMethod::new(
            Arc::new("called:()V".to_string()),
            Arc::new("Test".to_string()),
            locals,
            operand_stack,
            Arc::new(Vec::new()),
            Arc::new(BTreeMap::new()),
            Arc::new(ExceptionTable::new(Vec::new())),
        )
        .kept()
    }

    fn locals_of(frame: &StackFrame) -> Vec<Slot> {
        frame.locals().to_vec()
    }

    #[test]
    fn should_put_the_arguments_of_a_call_in_the_first_locals() {
        let mut stack_frames = StackFrames::new(vec![]);
        let frame = stack_frames
            .new_frame_of(method(4, 2), &[7, 5, 9], &[true, false, true])
            .unwrap();

        // a reference where the method says one is, whatever the value looks like
        assert_eq!(
            locals_of(frame),
            vec![Slot::Ref(7), Slot::Value(5), Slot::Ref(9), Slot::Value(0)]
        );
        assert_eq!(frame.ref_slots().collect::<Vec<_>>(), vec![7, 9]);
        assert_eq!(frame.pc(), 0);
    }

    /// A frame with `values` on its operand stack, the first of them lowest, each as a slot
    /// of the kind that the test says.
    fn caller_with(values: &[Slot]) -> StackFrame {
        let mut frame = StackFrame::new(method(2, values.len()));
        for value in values {
            frame.push_slot(*value).unwrap();
        }
        frame
    }

    #[test]
    fn should_move_the_arguments_of_a_call_from_the_operand_stack_into_the_first_locals() {
        // A value that stays, and the three arguments of the call above it. What the operand
        // stack has them as does not count: the method tells which are references.
        let caller = caller_with(&[Slot::Value(1), Slot::Value(7), Slot::Ref(5), Slot::Ref(9)]);
        let mut stack_frames = StackFrames::new(vec![caller]);
        let frame = stack_frames
            .new_frame_of_a_call(method(5, 2), &[true, false, true])
            .unwrap();

        assert_eq!(
            locals_of(frame),
            vec![
                Slot::Ref(7),
                Slot::Value(5),
                Slot::Ref(9),
                Slot::Value(0),
                Slot::Value(0)
            ]
        );
        assert_eq!(frame.ref_slots().collect::<Vec<_>>(), vec![7, 9]);
        assert_eq!((frame.pc(), frame.operand_stack_depth()), (0, 0));
        // it starts at a way in to the code of its method
        assert!(frame.is_at_a_way_in());

        // the caller has what the call did not take, and nothing of what it took
        assert_eq!(stack_frames.iter().count(), 2);
        let caller = stack_frames.iter().next().unwrap();
        assert_eq!(caller.operand_stack(), [Slot::Value(1)]);
        assert_eq!(caller.ref_slots().count(), 0);
    }

    #[test]
    fn should_make_the_frame_of_a_call_with_no_arguments() {
        let mut stack_frames = StackFrames::new(vec![caller_with(&[Slot::Ref(3)])]);
        let frame = stack_frames.new_frame_of_a_call(method(2, 1), &[]).unwrap();
        assert_eq!(locals_of(frame), vec![Slot::Value(0), Slot::Value(0)]);
        let caller = stack_frames.iter().next().unwrap();
        assert_eq!(caller.operand_stack(), [Slot::Ref(3)]);
    }

    /// The Java stack ends where the frame of a call would just fit: with a byte less the call is
    /// refused.
    #[test]
    fn should_refuse_the_frame_of_a_call_past_the_end_with_the_arguments_where_they_were() {
        let mut stack_frames = StackFrames::new_segment();
        let caller = stack_frames.new_frame_of(method(1, 2), &[], &[]).unwrap();
        caller.push_slot(Slot::Value(1)).unwrap();
        caller.push_slot(Slot::Ref(7)).unwrap();
        let slots_end = caller.slots.wrapping_add(2 + 12);
        let after = stack_frames.frames.next().wrapping_add(1);
        stack_frames.stack_end = thread_stack::place_on_stack(after, slots_end) - 1;
        let error = stack_frames
            .new_frame_of_a_call(method(8, 4), &[true])
            .unwrap_err();
        assert!(matches!(error.kind(), ErrorKind::StackOverflow));
        assert_eq!(stack_frames.iter().count(), 1);
        let caller = stack_frames.last().unwrap();
        assert_eq!(caller.operand_stack(), [Slot::Value(1), Slot::Ref(7)]);

        stack_frames.stack_end += 1;
        let called = stack_frames
            .new_frame_of_a_call(method(8, 4), &[true])
            .unwrap();
        assert_eq!(called.end_of_the_slots(), slots_end);
        // and the next one is too much, until this one is gone
        assert!(stack_frames.new_frame_of(method(0, 0), &[], &[]).is_err());
        stack_frames.exit_frame();
        stack_frames.new_frame_of(method(0, 0), &[], &[]).unwrap();
    }

    #[test]
    fn should_refuse_a_call_whose_arguments_are_not_there() {
        // more arguments than the operand stack of the caller has
        let mut stack_frames = StackFrames::new(vec![caller_with(&[Slot::Value(1)])]);
        let error = stack_frames
            .new_frame_of_a_call(method(4, 2), &[false, false])
            .unwrap_err();
        assert!(
            error.to_string().contains("2 chunks of arguments"),
            "{error}"
        );
        // and more than the method has locals for
        let both = [Slot::Value(1), Slot::Value(2)];
        let mut stack_frames = StackFrames::new(vec![caller_with(&both)]);
        let error = stack_frames
            .new_frame_of_a_call(method(1, 2), &[false, false])
            .unwrap_err();
        assert!(
            error.to_string().contains("the method has 1 locals"),
            "{error}"
        );
        // nothing is taken, and no frame is made
        assert_eq!(stack_frames.iter().count(), 1);
        assert_eq!(stack_frames.iter().next().unwrap().operand_stack(), both);
        // no call by no frame
        let mut no_frames = StackFrames::new(vec![]);
        assert!(no_frames.new_frame_of_a_call(method(1, 1), &[]).is_err());
    }

    #[test]
    fn should_tell_the_values_on_top_of_the_operand_stack_for_the_log() {
        let frame = caller_with(&[Slot::Value(1), Slot::Ref(7), Slot::Value(5)]);
        assert_eq!(frame.values_on_top(2), vec![7, 5]);
        assert_eq!(frame.values_on_top(0), Vec::<i32>::new());
        // as many as there are, if it is asked for more
        assert_eq!(frame.values_on_top(9), vec![1, 7, 5]);
    }

    /// A frame is made in the memory of one that returned, and nothing of that one is to show in
    /// it: a reference left behind would be a root for an object nobody holds, or for whatever
    /// took its place on the heap.
    #[test]
    fn should_give_a_frame_nothing_of_the_one_whose_slots_it_has() {
        let mut stack_frames = StackFrames::new_segment();
        let returned = stack_frames
            .new_frame_of(method(3, 2), &[7, 8, 9], &[true, true, true])
            .unwrap();
        returned.push(Slot::Ref(10)).unwrap();
        returned.push(Slot::Ref(11)).unwrap();
        returned.hold_monitor(12);
        returned.note_monitor_entered(13);
        returned.set_pc(5);
        stack_frames.exit_frame();

        for (locals, operand_stack) in [(4, 3), (2, 1), (0, 0)] {
            let frame = stack_frames
                .new_frame_of(method(locals, operand_stack), &[], &[])
                .unwrap();
            assert_eq!(locals_of(frame), vec![Slot::Value(0); locals]);
            assert_eq!(frame.roots().count(), 0);
            assert_eq!(frame.pc(), 0);
            stack_frames.exit_frame();
        }
    }

    /// The memory a frame has may be more than it asked for, and its operand stack is still its
    /// own size.
    #[test]
    fn should_hold_an_operand_stack_to_its_size_in_memory_that_has_room_for_more() {
        let mut stack_frames = StackFrames::new_segment();
        stack_frames.new_frame_of(method(8, 8), &[], &[]).unwrap();
        stack_frames.exit_frame();

        let frame = stack_frames.new_frame_of(method(1, 1), &[], &[]).unwrap();
        frame.push(1i32).unwrap();
        let error = frame.push(2i32).unwrap_err().to_string();
        assert!(error.contains("Exceeded max stack size"), "{error}");
    }

    #[test]
    #[should_panic(expected = "Empty stack")]
    fn should_not_pop_a_local_off_an_empty_operand_stack() {
        let mut stack_frames = StackFrames::new(vec![]);
        let frame = stack_frames
            .new_frame_of(method(2, 1), &[7, 8], &[false, false])
            .unwrap();
        let _: i32 = frame.pop();
    }

    #[test]
    #[should_panic]
    fn should_not_take_a_slot_of_the_operand_stack_for_a_local() {
        let mut frame = StackFrame::new(method(2, 4));
        frame.set_local(2, 1i32);
    }

    /// The locals of the frame of a call are where the arguments were, on the operand stack of the
    /// caller, and the frames of a run inside the run are above both.
    #[test]
    fn should_have_the_slots_of_every_frame_of_a_thread_in_one_piece() {
        let mut stack_frames = StackFrames::new_segment();
        let caller = stack_frames.new_frame_of(method(2, 3), &[], &[]).unwrap();
        for slot in [Slot::Value(1), Slot::Value(7), Slot::Ref(5)] {
            caller.push_slot(slot).unwrap();
        }
        let of_the_caller = caller.slots;
        let called = stack_frames
            .new_frame_of_a_call(method(4, 2), &[true, false])
            .unwrap();
        assert_eq!(called.slots, of_the_caller.wrapping_add(3));
        let expected = [Slot::Ref(7), Slot::Value(5), Slot::Value(0), Slot::Value(0)];
        assert_eq!(locals_of(called), expected);
        // what the frame does is nothing to its caller
        called.push(Slot::Ref(9)).unwrap();
        let end = called.end_of_the_slots();
        assert_eq!(stack_frames.room_above().start(), end);
        let caller = stack_frames.iter().next().unwrap();
        assert_eq!(caller.operand_stack(), [Slot::Value(1)]);

        stack_frames.exit_frame();
        let caller = stack_frames.last_mut().unwrap();
        caller.push(3i32).unwrap();
        assert_eq!(caller.operand_stack(), [Slot::Value(1), Slot::Value(3)]);
    }

    /// A Java stack can be larger than what a thread has in one piece, as while an error of the
    /// stack is raised.
    #[test]
    fn should_give_a_frame_slots_of_its_own_where_the_thread_has_no_room() {
        let mut stack_frames = StackFrames::new_segment();
        stack_frames.stack_end = usize::MAX;
        let bytes = thread_stack::stack_size();
        let caller = stack_frames
            .new_frame_of(method(bytes / Slot::BYTES - 4, 4), &[], &[])
            .unwrap();
        assert!(caller.own_slots.is_none());
        caller.push(Slot::Ref(7)).unwrap();
        for _ in 0..2 {
            let called = stack_frames
                .new_frame_of_a_call(method(6, 1), &[true])
                .unwrap();
            assert!(called.own_slots.is_some());
            assert_eq!(called.locals()[..2], [Slot::Ref(7), Slot::Value(0)]);
            called.push(Slot::Ref(7)).unwrap();
            assert!(!stack_frames
                .room_above()
                .has(stack_frames.room_above().start(), 1));
        }
    }

    /// Compiled code writes the fields of a frame that change, where the places say.
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn should_have_the_fields_of_a_frame_where_compiled_code_writes_them() {
        const PLACES: PlacesOfFrames = StackFrames::PLACES;
        let method = FrameMethod::new(
            Arc::new("called:()V".to_string()),
            Arc::new("Test".to_string()),
            3,
            2,
            Arc::new(vec![1, 2, 3, 4, 5]),
            Arc::new(BTreeMap::new()),
            Arc::new(ExceptionTable::new(Vec::new())),
        )
        .kept();
        let mut frames = StackFrames::new_segment();
        let frame = frames.new_frame_of(method, &[], &[]).unwrap();
        (frame.pc, frame.bci, frame.ex_pc) = (11, 12, 13);
        frame.push(5i32).unwrap();
        frame.hold_monitor(17);
        let at = std::ptr::from_ref(frame).cast::<u8>();
        // SAFETY: each place is that of a field of this type in the frame.
        let word = |place: i32| unsafe { at.add(place as usize).cast::<usize>().read() };
        // SAFETY: as above.
        let half = |place: i32| unsafe { at.add(place as usize).cast::<u32>().read() };
        assert_eq!(word(PLACES.slots_at), frame.slots.addr());
        assert_eq!((word(PLACES.pc_at), half(PLACES.bci_at)), (11, 12));
        // the two as one word, whatever the order of bytes of the machine
        assert_eq!(half(PLACES.bci_at + 4), 13);
        assert_eq!(half(PLACES.top_at), 4);
        // what is not there is zero
        assert_eq!(word(PLACES.own_slots_at), 0);
        // SAFETY: as above.
        let left_to_the_vm = unsafe { at.add(PLACES.left_to_the_vm_at as usize).read() };
        assert_eq!(left_to_the_vm, 1);
        assert_eq!(frame.is_inside(), 0);
        let at = std::ptr::from_mut(frame).cast::<u8>();
        // SAFETY: as above, and nothing else reads the frame meanwhile.
        unsafe { at.add(PLACES.inside_at as usize).write(2) };
        assert_eq!(frame.is_inside(), 2);
        frame.is_inside_no_more();
        assert_eq!(frame.is_inside(), 0);

        let at = std::ptr::from_ref(&frames).cast::<u8>();
        // SAFETY: each place is that of a field of this type in the segment.
        let word = |place: i32| unsafe { at.add(place as usize).cast::<usize>().read() };
        let bytes = PLACES.bytes_of_a_frame as usize;
        let newest = std::ptr::from_ref(frames.last().unwrap());
        assert_eq!(word(PLACES.next_at), newest.addr() + bytes);
    }

    /// Compiled code makes the frame of a call by a copy of the start of one, and writes where its
    /// slots are. The rest of a place with no frame in it is zero.
    #[test]
    fn should_make_the_frame_of_a_call_by_a_copy_of_its_start() {
        let method = method(3, 2);
        let mut frames = StackFrames::new_segment();
        frames.new_frame_of(method, &[], &[]).unwrap();
        frames.new_frame_of_a_call(method, &[]).unwrap();
        let by_the_vm = frames.last_mut().unwrap();
        // the code is entered by the code that calls
        assert!(by_the_vm.take_way_in());
        let place = std::ptr::from_mut(by_the_vm).cast::<u64>();
        // SAFETY: the first words of a frame, of which no byte is left unwritten.
        let words = unsafe { place.cast::<[u64; WORDS_THAT_ARE_COPIED]>().read() };
        let copied: Vec<u64> = method
            .frame_at_its_start
            .iter()
            .map(|word| word.load(Ordering::Relaxed))
            .collect();
        assert_eq!(copied, words);
        by_the_vm.note_monitor_entered(7);
        frames.exit_frame();
        // SAFETY: the memory of the thread, in which a frame was.
        let of_no_frame = |word| unsafe { place.add(word).read() };
        let after_the_slots = WORDS_THAT_ARE_COPIED + 1;
        assert_eq!(size_of::<StackFrame>() / 8, after_the_slots + 2);
        assert_eq!(of_no_frame(after_the_slots), 0);
        assert_eq!(of_no_frame(after_the_slots + 1), 0);
    }

    #[test]
    fn should_leave_to_the_vm_the_frames_that_compiled_code_cannot_take_away() {
        let method = method(1, 1);
        let mut frames = StackFrames::new_segment();
        // the first frame of a run
        assert!(
            frames
                .new_frame_of(method, &[], &[])
                .unwrap()
                .left_to_the_vm
        );
        let called = frames.new_frame_of_a_call(method, &[]).unwrap();
        assert!(!called.left_to_the_vm);
        called.hold_monitor(5);
        assert!(called.left_to_the_vm);
        let called = frames.new_frame_of_a_call(method, &[]).unwrap();
        called.note_monitor_entered(5);
        assert!(called.forget_monitor_entered(5) && called.left_to_the_vm);
        // one with slots of its own
        assert!(StackFrame::new(method).left_to_the_vm);
    }

    /// The frames of a run and their slots are where those of the run before it were, and nothing of
    /// what they held is to show.
    #[test]
    fn should_give_a_run_the_memory_of_the_run_before_it() {
        let mut first = StackFrames::new_segment();
        for depth in 0..3 {
            let frame = first.new_frame_of(method(4, 2), &[], &[]).unwrap();
            frame.set_local(1, Slot::Ref(100 + depth));
            frame.push(55).unwrap();
        }
        let oldest = std::ptr::from_ref(&first.frames[0]);
        // the run ended with an error, and left its frames
        drop(first);

        let mut second = StackFrames::new_segment();
        assert!(second.is_empty());
        let frame = second.new_frame_of(method(4, 2), &[7], &[true]).unwrap();
        assert_eq!(std::ptr::from_ref(frame), oldest);
        assert_eq!(
            locals_of(frame),
            vec![Slot::Ref(7), Slot::Value(0), Slot::Value(0), Slot::Value(0)]
        );
        assert!(frame.operand_stack().is_empty());
    }

    /// A run inside a run has its frames and their slots after those of the other, which are as they
    /// were when it ends.
    #[test]
    fn should_have_a_run_inside_a_run_above_its_frames() {
        let mut outer = StackFrames::new_segment();
        let frame = outer.new_frame_of(method(2, 2), &[7], &[true]).unwrap();
        frame.push(Slot::Ref(8)).unwrap();
        let _outer = JavaThread::register_stack_frames(&mut outer);

        let mut inner = StackFrames::new_segment();
        assert!(inner.is_empty());
        assert_eq!(inner.height(), outer.height());
        let frame = inner.new_frame_of(method(1, 3), &[9], &[true]).unwrap();
        frame.push(Slot::Ref(10)).unwrap();
        assert_eq!(std::ptr::from_ref(frame), outer.frames_above().as_ptr());
        let below = &outer.frames[0];
        assert_eq!(frame.slots, below.end_of_the_slots());
        drop(inner);

        assert_eq!(locals_of(below), [Slot::Ref(7), Slot::Value(0)]);
        assert_eq!(below.operand_stack(), [Slot::Ref(8)]);
    }
}

#[cfg(test)]
mod held_monitor_tests {
    use super::*;
    use crate::vm::jni::java_thread::JavaThread;

    const LOCKED_OBJECT: i32 = 4242;

    fn frames_holding_the_monitor() -> StackFrames {
        let mut frame = StackFrame::for_test(0, 1);
        monitor::enter(LOCKED_OBJECT);
        frame.hold_monitor(LOCKED_OBJECT);
        StackFrames::new(vec![StackFrame::for_test(0, 1), frame])
    }

    #[test]
    fn should_release_the_monitor_on_return() {
        let mut stack_frames = frames_holding_the_monitor();
        assert!(monitor::holds_lock(LOCKED_OBJECT));
        stack_frames.exit_frame();
        assert!(!monitor::holds_lock(LOCKED_OBJECT));
    }

    #[test]
    fn should_release_the_monitor_when_an_exception_unwinds_the_frame() {
        let mut stack_frames = frames_holding_the_monitor();
        assert!(monitor::holds_lock(LOCKED_OBJECT));
        stack_frames.propagate_exception();
        assert!(!monitor::holds_lock(LOCKED_OBJECT));
    }

    /// A segment discarded on an error, with the synchronized frame buried under another one.
    #[test]
    fn should_release_every_monitor_of_a_discarded_segment() {
        let mut stack_frames = frames_holding_the_monitor();
        stack_frames.new_frame(StackFrame::for_test(0, 1)).unwrap();
        stack_frames.release_held_monitors();
        assert!(!monitor::holds_lock(LOCKED_OBJECT));
        assert!(stack_frames.is_empty());
    }

    #[test]
    fn should_leave_other_frames_monitors_alone() {
        let mut stack_frames = frames_holding_the_monitor();
        stack_frames.new_frame(StackFrame::for_test(0, 1)).unwrap();
        stack_frames.exit_frame();
        assert!(monitor::holds_lock(LOCKED_OBJECT));
        stack_frames.exit_frame();
        assert!(!monitor::holds_lock(LOCKED_OBJECT));
    }

    /// The method body gave its monitor up before returning: nothing to release, nothing raised,
    /// and no exception left pending to surface somewhere unrelated.
    #[test]
    fn should_tolerate_a_monitor_the_method_gave_up_itself() {
        let mut stack_frames = frames_holding_the_monitor();
        monitor::exit(LOCKED_OBJECT).unwrap();
        stack_frames.exit_frame();
        assert!(!monitor::holds_lock(LOCKED_OBJECT));
        assert_eq!(JavaThread::take_pending_exception(), None);
    }
}

#[cfg(test)]
mod entered_monitor_tests {
    use super::*;

    #[test]
    fn should_only_forget_what_was_entered() {
        let mut frame = StackFrame::for_test(0, 1);
        assert!(!frame.forget_monitor_entered(7));
        frame.note_monitor_entered(7);
        assert!(frame.forget_monitor_entered(7));
        assert!(!frame.forget_monitor_entered(7));
    }

    /// Nested blocks on one object enter it twice and must be able to exit it twice.
    #[test]
    fn should_count_repeated_entries() {
        let mut frame = StackFrame::for_test(0, 1);
        frame.note_monitor_entered(7);
        frame.note_monitor_entered(8);
        frame.note_monitor_entered(7);
        assert!(frame.forget_monitor_entered(7));
        assert!(frame.forget_monitor_entered(7));
        assert!(!frame.forget_monitor_entered(7));
        assert!(frame.forget_monitor_entered(8));
    }
}

#[cfg(test)]
mod exception_table_tests {
    use super::*;
    use std::cell::RefCell;

    const STATE: ClassKey = ClassKey::Instance(1);
    const ARGUMENT: ClassKey = ClassKey::Instance(2);
    const IO: ClassKey = ClassKey::Instance(3);

    fn of_class(start: u16, end: u16, handler: u16, class: &str) -> ExceptionTableRecord {
        ExceptionTableRecord::new(start, end, handler, CatchType::Class(class.to_string()))
    }

    fn of_any(start: u16, end: u16, handler: u16) -> ExceptionTableRecord {
        ExceptionTableRecord::new(start, end, handler, CatchType::Any)
    }

    /// The handler of `table` for an exception of the class `of_exception` at `pc`, where an
    /// exception is one of the classes `is_one_of`. Each class that is asked about is noted in
    /// `asked`.
    fn handler(
        table: &ExceptionTable,
        of_exception: ClassKey,
        pc: u16,
        is_one_of: &[&str],
        asked: &RefCell<Vec<String>>,
    ) -> Option<u16> {
        table
            .find_exception_handler(of_exception, pc, |catch_type| {
                asked.borrow_mut().push(catch_type.to_string());
                Ok(is_one_of.contains(&catch_type))
            })
            .unwrap()
    }

    #[test]
    fn should_take_the_first_entry_that_is_for_the_instruction_and_the_class() {
        let table = ExceptionTable::new(vec![
            of_class(0, 10, 100, "State"),
            of_class(0, 10, 200, "Runtime"),
            of_class(10, 20, 300, "Runtime"),
            of_any(0, 20, 400),
        ]);
        let asked = RefCell::new(Vec::new());

        // of both classes: the entry that comes first
        let state = ["State", "Runtime"];
        assert_eq!(handler(&table, STATE, 0, &state, &asked), Some(100));
        assert_eq!(handler(&table, STATE, 9, &state, &asked), Some(100));
        // the end of an entry is the first instruction it is not for
        assert_eq!(handler(&table, STATE, 10, &state, &asked), Some(300));
        // of the second class only
        assert_eq!(
            handler(&table, ARGUMENT, 5, &["Runtime"], &asked),
            Some(200)
        );
        // of neither: the entry that catches everything
        assert_eq!(handler(&table, IO, 5, &[], &asked), Some(400));
        assert_eq!(handler(&table, IO, 19, &[], &asked), Some(400));
        // an instruction that no entry is for
        assert_eq!(handler(&table, STATE, 20, &state, &asked), None);
        assert_eq!(handler(&table, IO, u16::MAX, &[], &asked), None);
    }

    #[test]
    fn should_ask_about_a_class_of_exceptions_once_for_an_entry() {
        let table = ExceptionTable::new(vec![
            of_class(0, 10, 100, "State"),
            of_class(0, 10, 200, "Runtime"),
        ]);
        let asked = RefCell::new(Vec::new());

        assert_eq!(
            handler(&table, ARGUMENT, 5, &["Runtime"], &asked),
            Some(200)
        );
        // both entries were asked about: the first one said no
        assert_eq!(*asked.borrow(), ["State", "Runtime"]);

        // the same class again: nothing is asked, whatever the answer would be now
        for _ in 0..3 {
            assert_eq!(handler(&table, ARGUMENT, 7, &["State"], &asked), Some(200));
        }
        assert_eq!(asked.borrow().len(), 2);

        // another class of exceptions is asked about for itself, and only as far as its entry
        assert_eq!(handler(&table, STATE, 5, &["State"], &asked), Some(100));
        assert_eq!(*asked.borrow(), ["State", "Runtime", "State"]);
        // a class that no entry catches: asked about once, and then known not to be caught
        assert_eq!(handler(&table, IO, 5, &[], &asked), None);
        assert_eq!(handler(&table, IO, 5, &["State", "Runtime"], &asked), None);
        assert_eq!(asked.borrow().len(), 5);
    }

    #[test]
    fn should_keep_the_answers_of_each_entry_apart() {
        // two entries for the same class, for instructions of their own
        let table = ExceptionTable::new(vec![
            of_class(0, 10, 100, "State"),
            of_class(10, 20, 200, "State"),
        ]);
        let asked = RefCell::new(Vec::new());
        assert_eq!(handler(&table, STATE, 5, &["State"], &asked), Some(100));
        // the other entry was not asked about yet
        assert_eq!(handler(&table, STATE, 15, &["State"], &asked), Some(200));
        assert_eq!(asked.borrow().len(), 2);
        assert_eq!(handler(&table, STATE, 15, &[], &asked), Some(200));
        assert_eq!(asked.borrow().len(), 2);
    }

    #[test]
    fn should_ask_nothing_for_an_entry_that_catches_everything() {
        let table = ExceptionTable::new(vec![of_any(0, 10, 100)]);
        let asked = RefCell::new(Vec::new());
        assert_eq!(handler(&table, STATE, 3, &[], &asked), Some(100));
        assert_eq!(handler(&table, IO, 3, &[], &asked), Some(100));
        assert!(asked.borrow().is_empty());
        // and nothing is made to keep answers in
        assert!(table.caught.get().is_none());

        let empty = ExceptionTable::new(Vec::new());
        assert_eq!(handler(&empty, STATE, 0, &[], &asked), None);
        assert!(empty.caught.get().is_none());
    }

    #[test]
    fn should_keep_no_answer_that_could_not_be_found() {
        let table = ExceptionTable::new(vec![of_class(0, 10, 100, "State")]);
        let failed = table.find_exception_handler(STATE, 5, |_| {
            Err(Error::new_execution("the class could not be loaded"))
        });
        assert!(failed.is_err());
        // it is asked again the next time
        let asked = RefCell::new(Vec::new());
        assert_eq!(handler(&table, STATE, 5, &["State"], &asked), Some(100));
        assert_eq!(asked.borrow().len(), 1);
    }

    #[test]
    fn should_give_a_handler_anywhere_in_the_code_of_a_method() {
        let table = ExceptionTable::new(vec![
            of_class(40_000, 40_010, 65_000, "State"),
            of_any(40_000, 40_010, u16::MAX),
        ]);
        let asked = RefCell::new(Vec::new());
        assert_eq!(
            handler(&table, STATE, 40_005, &["State"], &asked),
            Some(65_000)
        );
        assert_eq!(handler(&table, IO, 40_005, &[], &asked), Some(u16::MAX));
    }
}

#[cfg(test)]
mod frame_method_tests {
    use super::*;
    use std::cell::Cell;

    fn method(class_name: &str, method_name: &str) -> FrameMethod {
        FrameMethod::new(
            Arc::new(method_name.to_string()),
            Arc::new(class_name.to_string()),
            1,
            1,
            Arc::new(vec![0xb1]),
            Arc::new(BTreeMap::new()),
            Arc::new(ExceptionTable::new(Vec::new())),
        )
    }

    #[test]
    fn should_ask_once_whether_stack_traces_leave_the_method_out() {
        let left_out = method("Shape", "area:()V");
        let asked = Cell::new(0);
        let told = |answer: bool| {
            asked.set(asked.get() + 1);
            Ok(answer)
        };

        let first = left_out.is_out_of_stack_traces(|class_name, method_name| {
            assert_eq!((class_name, method_name), ("Shape", "area:()V"));
            told(true)
        });
        assert!(first.unwrap());
        // kept: nobody is asked again, whatever the answer would be now
        assert!(left_out.is_out_of_stack_traces(|_, _| told(false)).unwrap());
        let again =
            left_out.is_out_of_stack_traces(|_, _| Err(Error::new_execution("asked again")));
        assert!(again.unwrap());
        assert_eq!(asked.get(), 1);

        let shown = method("Shape", "area:()V");
        assert!(!shown.is_out_of_stack_traces(|_, _| Ok(false)).unwrap());
        assert!(!shown.is_out_of_stack_traces(|_, _| Ok(true)).unwrap());
    }

    #[test]
    fn should_ask_again_when_nobody_could_tell() {
        let method = method("Shape", "area:()V");
        let failed = method.is_out_of_stack_traces(|_, _| Err(Error::new_execution("no class")));
        assert!(failed.is_err());
        assert!(method.is_out_of_stack_traces(|_, _| Ok(true)).unwrap());
    }

    #[test]
    fn should_tell_a_method_by_its_name_whatever_its_descriptor() {
        let filling = method(
            "java/lang/Throwable",
            "fillInStackTrace:(I)Ljava/lang/Throwable;",
        );
        assert!(filling.is_named("fillInStackTrace"));
        assert!(method("Shape", "<init>:()V").is_named("<init>"));
        assert!(method("Shape", "<init>:(Ljava/lang/String;)V").is_named("<init>"));
        // a name that only starts like it, or that it starts
        assert!(!method("Shape", "fillInStackTraces:()V").is_named("fillInStackTrace"));
        assert!(!method("Shape", "fillIn:()V").is_named("fillInStackTrace"));
        assert!(!method("Shape", "<clinit>:()V").is_named("<init>"));
        assert_eq!(filling.class_name(), "java/lang/Throwable");
        assert_eq!(
            filling.method_name(),
            "fillInStackTrace:(I)Ljava/lang/Throwable;"
        );
    }

    #[test]
    fn should_tell_a_native_method_from_one_with_code() {
        assert!(!method("Shape", "area:()V").is_native());
        let native = FrameMethod::native(
            Arc::new("fillInStackTrace:(I)Ljava/lang/Throwable;".to_string()),
            Arc::new("java/lang/Throwable".to_string()),
        );
        assert!(native.is_native());
        assert!(native.is_named("fillInStackTrace"));
    }

    #[test]
    fn should_move_the_pc_by_the_offset_of_a_branch() {
        let mut frame = StackFrame::for_test(0, 0);
        frame.set_pc(40_000);
        frame.advance_pc(i16::MAX);
        assert_eq!(frame.pc(), 72_767);
        // the farthest a branch of 16 bits goes back: its offset has no positive of 16 bits
        frame.advance_pc(i16::MIN);
        assert_eq!(frame.pc(), 39_999);
        frame.advance_pc(-1);
        frame.advance_pc(0);
        assert_eq!(frame.pc(), 39_998);

        frame.advance_pc_wide(25_000);
        assert_eq!(frame.pc(), 64_998);
        frame.advance_pc_wide(-64_998);
        assert_eq!(frame.pc(), 0);
    }

    #[test]
    fn should_keep_a_count_for_a_method_with_code_and_none_for_a_native_one() {
        // the just-in-time compiler never counts a native method up to a threshold
        assert_eq!(method("Shape", "area:()V").jit().counted(), 0);
        let native = FrameMethod::native(
            Arc::new("fillInStackTrace:(I)Ljava/lang/Throwable;".to_string()),
            Arc::new("java/lang/Throwable".to_string()),
        );
        assert_eq!(native.jit().counted(), u32::MAX);
    }
}
