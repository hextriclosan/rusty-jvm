//! What compiled code calls of the VM, and how the interpreter loop gets into compiled code:
//! the one file that generated code gets to the rest of the VM by (`docs/jit.md` §5).
//!
//! Compiled code works on the frames that the interpreter works on, and whenever the VM can
//! look at a frame, the frame is right. So the loop can enter the code of a method wherever
//! the frame alone tells everything, and the code can leave after any instruction: the loop
//! goes on from the frames, as it does after every instruction it interprets.

use super::blocks::Blocks;
use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::engine::{CallOfCode, Run};
use crate::vm::execution_engine::thread_stack;
use crate::vm::gc;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::{
    Array, ArrayType, ClassKey, JavaInstance, KIND_OF_AN_ARRAY, KIND_OF_AN_INSTANCE,
};
use crate::vm::heap::layout::Layout;
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::method_area::call_site_refs::Given;
use crate::vm::method_area::class_refs::ClassRef;
use crate::vm::method_area::constant_refs::Loaded;
use crate::vm::method_area::field::FieldValue;
use crate::vm::method_area::java_class::Refs;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::method_refs::{Implementation, MethodRef};
use crate::vm::safepoint::Safepoint;
use crate::vm::stack::frame_stack::HEIGHT_OF_A_FRAME;
use crate::vm::stack::slot::Slot;
use crate::vm::stack::stack_frame::{FrameMethod, PlacesOfFrames, StackFrame, StackFrames};
use crate::vm::system_native::object::hash_of_the_number;
use std::any::Any;
use std::ffi::c_void;
use std::panic::AssertUnwindSafe;
use tracing::span::EnteredSpan;

/// The machine code of a method. It gets what its calls of the VM are handed back, which only
/// the VM reads, where the slots of the frame are, where the flag is that asks the thread to
/// stop, and the number of the block to start at. It returns when it leaves.
///
/// It returns [`RETURNED`] if the method returned by it: the frame is gone, and the caller has the
/// value. It returns [`LEFT`] if it left in another way, or if the VM made the return: the frames
/// tell which.
pub(super) type Entry = unsafe extern "C" fn(*mut c_void, *mut Slot, *const u8, u64) -> i64;

/// What the code of a method returns when it has taken the frame of the method away, less the number
/// of slots that it returned. Those are where the first locals of the method were, which is on top
/// of the operand stack of the frame below. That frame is not told: the code that made the call
/// knows how deep its operand stack is, and [`enter`] tells the frame otherwise.
pub(super) const RETURNED: i64 = -2;

/// How many slots the code of a method has returned, by what it returned: `None` if it left in
/// another way.
fn slots_returned(gone: i64) -> Option<u32> {
    (gone <= RETURNED).then(|| (RETURNED - gone) as u32)
}

/// Where compiled code finds the frames, and what it needs of them.
pub(super) struct WayToTheFrames {
    /// In the context: where the frames of the run are.
    pub(super) frames_at: i32,
    /// From the flag that asks the thread to stop: how far up its stacks a call may go.
    pub(super) limit_of_calls_at: i32,
    /// The same limit as it is while nothing is asked of the thread.
    pub(super) usual_limit_at: i32,
    /// In a method: where what tells of its code is, null until there is any, and the start of a
    /// frame of it.
    pub(super) compiled_at: i32,
    pub(super) frame_at_its_start_at: i32,
    /// How many locals a frame of it has, and how many slots of operand stack: 64 bits each.
    pub(super) locals_at: i32,
    pub(super) operand_stack_at: i32,
    /// In what tells of the code of a method: where the code starts.
    pub(super) entry_at: i32,
    of_frames: PlacesOfFrames,
}

impl std::ops::Deref for WayToTheFrames {
    type Target = PlacesOfFrames;

    fn deref(&self) -> &PlacesOfFrames {
        &self.of_frames
    }
}

pub(super) const WAY_TO_THE_FRAMES: WayToTheFrames = WayToTheFrames {
    frames_at: std::mem::offset_of!(Context<'_, '_>, frames) as i32,
    limit_of_calls_at: Safepoint::LIMIT_OF_CALLS_AT as i32,
    usual_limit_at: Safepoint::USUAL_LIMIT_AT as i32,
    compiled_at: FrameMethod::COMPILED_AT as i32,
    frame_at_its_start_at: FrameMethod::FRAME_AT_ITS_START_AT as i32,
    locals_at: FrameMethod::LOCALS_AT as i32,
    operand_stack_at: FrameMethod::OPERAND_STACK_AT as i32,
    entry_at: std::mem::offset_of!(Compiled, entry) as i32,
    of_frames: StackFrames::PLACES,
};

/// What [`poll`] gives the code when the code goes on after it.
pub(super) const GOES_ON: i64 = 0;

/// What `step` gives the code when the frame is at the instruction after the one it did.
pub(super) const ON: i64 = -2;

/// What `step` gives the code when it has to leave: the frame is no longer the one on top, or
/// it is where the code has no block.
pub(super) const LEFT: i64 = -1;

/// The code of a method that was compiled, with what the code was made by.
pub(crate) struct Compiled {
    pub(super) entry: Entry,
    blocks: Blocks,
    /// How many instructions of the code go by the handler for want of what the interpreter
    /// had not found when the code was made ([`step_that_waits`]).
    waiting: usize,
    /// What the code has of the methods that it calls, in one number (`translate::called_in`).
    called: u64,
}

impl Compiled {
    /// Of the machine code `entry`, which `translate` made of the method whose code is cut
    /// into `blocks`.
    ///
    /// The loop enters `entry` with the slots of a frame of the method and the number of one
    /// of `blocks`. It counts on the code to read and write no memory but those slots, as far
    /// as a frame of the method has them, and to call nothing of the VM but [`step`], with
    /// what it was handed first. Nothing but what `translate` made of these blocks is to be
    /// given here: the door has the one call.
    ///
    /// `waiting` is how many instructions of the code go by the handler for want of what the
    /// interpreter had not found when the code was made, and `called` is what the code has of the
    /// methods that it calls, in one number.
    pub(super) fn new(entry: Entry, blocks: Blocks, waiting: usize, called: u64) -> Self {
        Self {
            entry,
            blocks,
            waiting,
            called,
        }
    }

    /// How many instructions of the code go by the handler for want of what the interpreter
    /// had not found when the code was made.
    pub(super) fn waiting(&self) -> usize {
        self.waiting
    }

    /// What the code has of the methods that it calls, in one number: code that is made when the
    /// calls have met more has another.
    pub(super) fn called(&self) -> u64 {
        self.called
    }

    /// The blocks that the code was made by. Every code of a method is cut into the same
    /// blocks, with the same numbers: they are told by the instructions of the method alone.
    pub(super) fn blocks(&self) -> &Blocks {
        &self.blocks
    }

    /// The number of the block that the loop enters the code at for a frame that is at `pc`
    /// with an operand stack of `depth` slots, if `pc` is a way in. The code goes by the depth
    /// that the blocks have for the instruction: a frame with another is not entered.
    pub(super) fn way_in_at(&self, pc: usize, depth: usize) -> Option<u64> {
        self.blocks.way_in_at(pc, depth).map(|number| number as u64)
    }
}

/// What a run has for the code it enters, and what the code hands back to [`step`]. Generated
/// code reads of it where the frames are, and the limit of the machine stack.
struct Context<'r, 'a> {
    run: &'r mut Run<'a>,
    /// The safepoint whose flag the code looks at where it polls.
    safepoint: &'r Safepoint,
    frames: &'r mut StackFrames,
    /// The `java.lang.Thread` of the thread that runs the code. It is the same one for as long as
    /// the thread runs.
    current_thread: i32,
    last_value: &'r mut Vec<i32>,
    span: &'r mut Option<EnteredSpan>,
    /// The error that ended the run, if an instruction ended it: the code then leaves, and
    /// whoever entered it takes the error out.
    failed: Option<Error>,
    /// What an instruction panicked with, if one did: the code then leaves, and whoever
    /// entered it goes on with the panic.
    panicked: Option<Box<dyn Any + Send>>,
}

impl Context<'_, '_> {
    /// Writes to the newest frame what compiled code knows of it and does not keep there
    /// while it runs: that it is at the instruction at `pc`, with an operand stack of `depth`
    /// slots. The frame is then as the interpreter has it before that instruction. Returns
    /// whether there is a frame.
    fn write_back(&mut self, pc: u64, depth: u64) -> bool {
        let Some(frame) = self.frames.last_mut() else {
            return false;
        };
        frame.set_pc(pc as usize);
        frame.set_operand_stack_depth(depth as usize);
        // the code that a call returned to does not take the place of the call off the frame
        frame.reset_ex_pc();
        true
    }

    /// Makes the frame of a call of compiled code, for [`call_static`], and tells how the
    /// code of the method is entered, if it is to be entered: the method has code, and the
    /// machine stack has room for it. `None` where the code that calls has to leave: the
    /// frames are then as the loop goes on from them.
    ///
    /// It is a part of each of the two functions that the code calls: as a function of its
    /// own, it cost a call 20 machine instructions more.
    #[cfg_attr(optimized, inline(always))]
    fn frame_of_a_call(
        &mut self,
        (pc, depth, next_pc): (u64, u64, u64),
        called: &MethodRef,
        call: CallOfCode<'_>,
    ) -> Option<Entered> {
        if !self.write_back(pc, depth) {
            return None;
        }
        let height_of_the_caller = self.frames.height();
        // What the call leaves half done when it panics is looked at by nobody: the code
        // leaves, and `enter` goes on with the panic.
        let made = std::panic::catch_unwind(AssertUnwindSafe(|| {
            let at = (pc as usize, next_pc as usize);
            self.run
                .call_of_compiled_code(self.frames, at, called, call)
        }));
        match made {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                self.failed = Some(error);
                return None;
            }
            Err(panic) => {
                self.panicked = Some(panic);
                return None;
            }
        }
        // with no frame of the method on top, the call threw: the frames tell the rest
        if self.frames.height() != height_of_the_caller + HEIGHT_OF_A_FRAME {
            return None;
        }
        let frame = self.frames.last_mut()?;
        let compiled = frame.method().jit().compiled()?;
        // A call enters the method at its start, whatever its first instruction is. The loop
        // does not enter at a return: there the code would do nothing but leave. Here the
        // code that calls goes on when it has left.
        let block = compiled.blocks.number_of_block_at(0)? as u64;
        if thread_stack::native_stack_exhausted() {
            return None;
        }
        // the code is entered here, and not by the loop
        frame.take_way_in();
        Some(Entered {
            entry: compiled.entry,
            slots: frame.slots_for_compiled_code(),
            stop_flag: self.safepoint.requested_flag(),
            block,
            height_of_the_caller,
        })
    }

    /// Whether the code that made a call goes on after it, for [`call_static`]: the code of
    /// the method has left, and the frame of the caller, with which the run had
    /// `height_of_the_caller` as the height of its frames, is on top again at `next_pc`. Returns [`ON`] then, and
    /// [`LEFT`] otherwise.
    #[cfg_attr(optimized, inline(always))]
    fn back_from_a_call(&mut self, height_of_the_caller: usize, next_pc: u64) -> i64 {
        if self.failed.is_some() || self.panicked.is_some() {
            return LEFT;
        }
        if self.frames.height() != height_of_the_caller {
            return LEFT;
        }
        match self.frames.last_mut() {
            Some(frame) if frame.pc() as u64 == next_pc => {
                // the note that a call returned to the frame is for the loop, which is not
                // asked: the code goes on by itself
                frame.take_way_in();
                ON
            }
            _ => LEFT,
        }
    }

    /// Where the code goes on after an instruction that the VM did for it, and that could
    /// leave the frame anywhere: `done` is how the instruction ended, the run had
    /// `height_before` frames before it, and the instruction after it is at `next_pc`.
    ///
    /// Returns [`ON`] if the frame is still the one on top and at `next_pc`, the number of
    /// the block that starts where the frame is if it is elsewhere in its method, and
    /// [`LEFT`] if the code has to leave: another frame is on top, or the run has ended with
    /// an error, which is kept for [`enter`], as a panic is.
    fn gone_after(
        &mut self,
        done: std::thread::Result<Result<()>>,
        height_before: usize,
        next_pc: u64,
    ) -> i64 {
        match done {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                self.failed = Some(error);
                return LEFT;
            }
            Err(panic) => {
                self.panicked = Some(panic);
                return LEFT;
            }
        }
        if self.frames.height() != height_before {
            return LEFT;
        }
        let Some(frame) = self.frames.last() else {
            return LEFT;
        };
        let pc = frame.pc();
        if pc as u64 == next_pc {
            return ON;
        }
        frame
            .method()
            .jit()
            .compiled()
            .and_then(|compiled| compiled.blocks.number_of_block_at(pc))
            .map_or(LEFT, |number| number as i64)
    }

    /// Counts for `method` that its code had the VM do what newer code can do by itself
    /// (`policy::count_a_wait`). Returns whether the frame of the method is to leave the code, and
    /// `None` if the compiler panicked: the panic is kept as one of a step is, as the code has
    /// nothing that tells how to unwind it.
    fn counts_a_wait(&mut self, method: &'static FrameMethod) -> Option<bool> {
        let counts = || super::policy::count_a_wait(method);
        match std::panic::catch_unwind(AssertUnwindSafe(counts)) {
            Ok(leaves) => Some(leaves),
            Err(panic) => {
                self.panicked = Some(panic);
                None
            }
        }
    }

    /// Counts a call that the VM makes for the code of the frame on top, as [`counts_a_wait`]
    /// counts and returns: code makes a call of a method that it knows by itself, or has the
    /// method inside. It comes here for an object of a class that the call had not met when the
    /// code was made, and where the instructions of a method inside gave up.
    ///
    /// [`counts_a_wait`]: Context::counts_a_wait
    fn counts_a_call(&mut self) -> Option<bool> {
        let caller = self.method_of_the_code();
        caller.map_or(Some(false), |caller| self.counts_a_wait(caller))
    }

    /// The method whose code runs: that of the newest frame, or of one below it if the frame is that
    /// of a method which the code has inside.
    fn method_of_the_code(&self) -> Option<&'static FrameMethod> {
        let inside = self.frames.last()?.is_inside();
        self.frames.iter().nth_back(inside).map(StackFrame::method)
    }

    /// The method that a call of compiled code on an object calls by the constant `called`,
    /// for [`call_virtual`]: what the interpreter keeps for the class of the object, if it is
    /// a method that the code can call by itself ([`runs_in_a_frame`]). The frame on top has
    /// an operand stack of `depth` slots, with the object below the arguments of the call.
    ///
    /// `None` for a call that the handler makes: the object is null, the instruction has
    /// not met an object of its class yet, or the method is a native one or a `synchronized`
    /// one.
    #[cfg_attr(optimized, inline(always))]
    fn method_of_the_object<'m>(
        &mut self,
        (pc, depth): (u64, u64),
        called: &'m MethodRef,
    ) -> Option<Implementation<'m>> {
        if !self.write_back(pc, depth) {
            return None;
        }
        let chunks = called.argument_chunks() + 1;
        let reference = self.frames.last()?.value_below_the_top(chunks)?;
        if reference == 0 {
            return None;
        }
        let class = HEAP.class_key(reference)?;
        let method = called.of_class(class)?;
        if !runs_in_a_frame(&method, chunks) {
            return None;
        }
        // the code looked for the class in the table of the constant, and did not find it there
        if let Ok(method) = method.frame_method_of_code() {
            called.have_the_code_find(class, method);
        }
        Some(method)
    }

    /// Makes the call `called` of `Object.hashCode` if it is one, on an object whose class has no
    /// method of its own for it: the native only tells a number made of the reference. The frame
    /// is at the call, and then at the instruction after it, `next_pc`. Returns whether it did.
    fn returns_the_identity_hash(&mut self, called: &MethodRef, next_pc: u64) -> bool {
        if called.signature() != "hashCode:()I" {
            return false;
        }
        let Some(frame) = self.frames.last_mut() else {
            return false;
        };
        let reference = frame.value_below_the_top(1).unwrap_or(0);
        let is_the_native = HEAP
            .class_key(reference)
            .and_then(|class| called.of_class(class))
            .is_some_and(|method| method.is_native() && method.class_name() == "java/lang/Object");
        if is_the_native {
            let _: i32 = frame.pop();
            frame.set_pc(next_pc as usize);
            return frame
                .push(Slot::Value(hash_of_the_number(reference)))
                .is_ok();
        }
        false
    }
}

/// How the code of a method is entered for a call of compiled code, and what tells whether
/// the method returned.
struct Entered {
    entry: Entry,
    slots: *mut Slot,
    stop_flag: *const u8,
    block: u64,
    /// How many frames the run had before the frame of the method was made.
    height_of_the_caller: usize,
}

/// Whether compiled code can call `method` by itself, with `chunks` chunks of arguments, the
/// object that it is called on among them: the method has code of its own, which runs in a
/// frame, and holds no monitor while it runs. A native method and a `synchronized` one are
/// called by the handler.
fn runs_in_a_frame(method: &JavaMethod, chunks: usize) -> bool {
    let in_a_frame =
        !method.is_native() && !method.is_synchronized() && method.frame_method_of_code().is_ok();
    // each argument gets its tag from the method: there is one for each chunk of the call
    let tags = method
        .arg_ref_chunks()
        .is_ok_and(|tags| tags.len() == chunks);
    in_a_frame && tags
}

/// The method that the interpreter keeps for the constant at `index`, of the class that `refs`
/// is of, if compiled code can call it by [`call_static`]: `invokestatic` found it, or
/// `invokespecial` if `special` is set, and it is a method that the code can call by itself
/// ([`runs_in_a_frame`]). `None` for every other method, and for one that no instruction has
/// called yet.
pub(super) fn method_of_a_call(
    refs: &'static Refs,
    index: u16,
    special: bool,
) -> Option<&'static MethodRef> {
    let called = refs.methods().kept(index)?;
    let target = match special {
        true => called.of_special(),
        false => called.of_static(),
    }?;
    let chunks = target.argument_chunks() + usize::from(special);
    runs_in_a_frame(target.method(), chunks).then_some(called)
}

/// What a static method of the JDK returns that the compiler has machine code for, instead of a
/// call (`translate/known.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Known {
    /// The number that it is given, by its bits as a number of another type.
    SameBits,
    /// The square root of a `double`.
    SquareRoot,
    /// The largest integer that is not above a `double`.
    Floor,
    /// The smallest integer that is not below it.
    Ceil,
    /// The integer that is the nearest to it.
    Rint,
    /// The thread that runs.
    CurrentThread,
    /// The hash code of an object that has none of its own.
    IdentityHash,
}

/// The methods that the compiler knows, each by its class, its name and its descriptor.
const KNOWN: [(&str, &str, Known); 14] = [
    (
        "java/lang/Double",
        "doubleToRawLongBits:(D)J",
        Known::SameBits,
    ),
    ("java/lang/Double", "longBitsToDouble:(J)D", Known::SameBits),
    ("java/lang/Float", "floatToRawIntBits:(F)I", Known::SameBits),
    ("java/lang/Float", "intBitsToFloat:(I)F", Known::SameBits),
    ("java/lang/Math", "sqrt:(D)D", Known::SquareRoot),
    ("java/lang/Math", "floor:(D)D", Known::Floor),
    ("java/lang/Math", "ceil:(D)D", Known::Ceil),
    ("java/lang/Math", "rint:(D)D", Known::Rint),
    ("java/lang/StrictMath", "sqrt:(D)D", Known::SquareRoot),
    ("java/lang/StrictMath", "floor:(D)D", Known::Floor),
    ("java/lang/StrictMath", "ceil:(D)D", Known::Ceil),
    ("java/lang/StrictMath", "rint:(D)D", Known::Rint),
    (
        "java/lang/Thread",
        "currentThread:()Ljava/lang/Thread;",
        Known::CurrentThread,
    ),
    (
        "java/lang/System",
        "identityHashCode:(Ljava/lang/Object;)I",
        Known::IdentityHash,
    ),
];

/// Where the code finds the thread that runs, from the pointer it is given first.
pub(super) const CURRENT_THREAD_AT: i32 =
    std::mem::offset_of!(Context<'_, '_>, current_thread) as i32;

/// The method that an `invokestatic` by the constant at `index` calls, of the class that `refs` is
/// of, if it is one of the [`KNOWN`]. The interpreter keeps the method for the constant, so its
/// class is initialized. `None` for a constant that no instruction has called by yet.
pub(super) fn known_method(refs: &'static Refs, index: u16) -> Option<Known> {
    let method = refs.methods().kept(index)?.of_static()?.method();
    let (class_name, name_signature) = (method.class_name(), method.name_signature());
    KNOWN
        .iter()
        .find(|(class, name, _)| *class == class_name && *name == name_signature)
        .map(|(_, _, known)| *known)
}

/// What the interpreter keeps for the constant at `index` that an `ldc` loads, of the class
/// that `refs` is of: the number, or the reference to an object that the VM holds for good.
/// `None` if the constant was not loaded yet, or is none that is kept.
pub(super) fn loaded_constant(refs: &Refs, index: u16) -> Option<Loaded> {
    refs.constants().get(index)
}

/// Whether the load of the constant at `index`, of the class that `refs` is of, waits for the
/// interpreter to load the constant: it will be kept, and is not yet.
pub(super) fn waits_for_a_constant(refs: &Refs, index: u16) -> bool {
    let constants = refs.constants();
    constants.keeps(index) && constants.get(index).is_none()
}

/// The method that `called` keeps for `invokestatic`, or for `invokespecial` if `special` is
/// set, with the chunks of its call, the object that it is called on among them: for a call
/// that the code may have the instructions of the method for, in itself
/// (`translate/inside.rs`). `None` for a method that the code cannot call by itself
/// ([`runs_in_a_frame`]).
pub(super) fn method_to_have_inside(
    called: &'static MethodRef,
    special: bool,
) -> Option<(&'static FrameMethod, usize)> {
    let target = match special {
        true => called.of_special(),
        false => called.of_static(),
    }?;
    let chunks = target.argument_chunks() + usize::from(special);
    let method = target.method();
    if !runs_in_a_frame(method, chunks) {
        return None;
    }
    Some((method.frame_method_of_code().ok()?, chunks))
}

/// How compiled code tells which method a call on an object runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum ToldBy {
    /// By the id of the class of the object: the call has met one class or two.
    TheClass,
    /// By the method itself, which the table at this place has for the class of the object
    /// (`MethodRef::of_many_classes`): the call has met more.
    ATable(usize),
}

/// The methods that a call on an object runs, as the interpreter has met them.
pub(super) struct MethodsOfObjects {
    pub(super) told_by: ToldBy,
    /// Each method that the code can call by itself ([`runs_in_a_frame`]), with what tells it: the id
    /// of a class, or where the method is. Those that the most classes have come first.
    pub(super) methods: Vec<(u64, &'static FrameMethod)>,
    /// Whether these are all that the call has met.
    pub(super) all: bool,
    /// The chunks of the call, the object that it is made on among them.
    pub(super) chunks: usize,
}

/// Whether an `invokevirtual` by `called` calls `Object.getClass`: no class can have a method of
/// its own with that name and descriptor, as it is final.
pub(super) fn is_get_class(called: &MethodRef) -> bool {
    called.signature() == "getClass:()Ljava/lang/Class;"
}

/// The methods that `called` keeps for the classes of object that its instruction has met: for a
/// call on an object that the code may make by itself, or have the instructions of a method for
/// (`translate/inside.rs`).
pub(super) fn methods_of_objects(called: &'static MethodRef) -> MethodsOfObjects {
    let chunks = called.argument_chunks() + 1;
    let callable = |method: &JavaMethod| {
        let can = runs_in_a_frame(method, chunks);
        can.then(|| method.frame_method_of_code().ok()).flatten()
    };
    let Some((table, mut many)) = called.of_many_classes() else {
        let first = called.of_the_first_classes();
        let methods: Vec<_> = first
            .iter()
            .flatten()
            .filter_map(|(class, method)| match class {
                ClassKey::Instance(class) => Some((*class as u64, callable(method)?)),
                ClassKey::Array(_) => None,
            })
            .collect();
        return MethodsOfObjects {
            told_by: ToldBy::TheClass,
            all: methods.len() == first.iter().flatten().count(),
            methods,
            chunks,
        };
    };
    many.sort_by_key(|(_, classes)| std::cmp::Reverse(*classes));
    let methods: Vec<_> = many
        .iter()
        .filter_map(|(method, _)| callable(method))
        .map(|method| (std::ptr::from_ref(method) as u64, method))
        .collect();
    MethodsOfObjects {
        told_by: ToldBy::ATable(table),
        all: methods.len() == many.len(),
        methods,
        chunks,
    }
}

/// Whether an instruction has called by `called` on any object.
pub(super) fn has_met_a_class(called: &MethodRef) -> bool {
    called.of_the_first_classes()[0].is_some()
}

/// The method that a call by `called` runs on an instance of the class `class`, if the call has met
/// that class, and if it is a method that the code can call by itself ([`runs_in_a_frame`]).
pub(super) fn method_of_the_class(
    called: &'static MethodRef,
    class: usize,
) -> Option<&'static FrameMethod> {
    let method = called.of_class(ClassKey::Instance(class))?;
    if !runs_in_a_frame(&method, called.argument_chunks() + 1) {
        return None;
    }
    method.frame_method_of_code().ok()
}

/// Where the flag is that says whether a class with a finalizer has been loaded: a byte that
/// is zero until one is, there for as long as the VM runs.
pub(super) fn finalizer_declared_flag() -> *const u8 {
    crate::vm::gc::finalization::declared_flag()
}

/// How many words the object has at the least that `method` is called on, which is in its first
/// local: those of an instance of the class of the method. `None` for a method that is called on
/// none, or where that is not known. The methods of `Object` are called on arrays too.
pub(super) fn words_of_this(method: &FrameMethod) -> Option<usize> {
    if !method.is_on_an_object() || method.class_name() == "java/lang/Object" {
        return None;
    }
    let class = CLASSES.get(method.class_name()).ok()?;
    Some(class.layout().ok()?.words())
}

/// Whether `method` is the constructor of `Object`, at whose return the interpreter notes an
/// object of a class with a finalizer.
pub(super) fn notes_a_finalizer(method: &FrameMethod) -> bool {
    method.is_the_object_constructor()
}

/// The constant at `index`, of the class that `refs` is of, if compiled code can call by it
/// on an object ([`call_virtual`], [`call_interface`]): an instruction has read it. For
/// `invokeinterface`, `of_an_interface` has the two bytes that the instruction has after the
/// index: the constant then names a method of an interface, and the bytes are as the
/// handler takes them, the chunks of the call and a zero.
///
/// Which method is called is told by the object, at each call.
pub(super) fn constant_of_a_call_on_an_object(
    refs: &'static Refs,
    index: u16,
    of_an_interface: Option<[u8; 2]>,
) -> Option<&'static MethodRef> {
    let called = refs.methods().kept(index)?;
    let fits = match of_an_interface {
        Some([chunks, zero]) => {
            called.is_of_interface()
                && usize::from(chunks) == called.argument_chunks() + 1
                && zero == 0
        }
        None => true,
    };
    fits.then_some(called)
}

#[cfg(test)]
thread_local! {
    /// How many times compiled code called the code of a method on this thread, by a call:
    /// for the tests of the calls.
    pub(super) static CALLED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `invokestatic` for compiled code, of the method that the interpreter keeps for the
/// constant `called` ([`method_of_a_call`]).
///
/// The instruction is the one at `pc`, with an operand stack of `depth` slots before it. The
/// frame of the method is made as the handler of the instruction makes it, with the
/// arguments of the call in its locals, and is on top. If the method has code, the code is
/// called here, on the machine stack, and runs until it leaves: at its return, as a rule.
///
/// Returns [`ON`] if the method returned: the frame of the caller is on top again, at the
/// instruction after the call, with what the method returned on its operand stack. Returns
/// [`LEFT`] where the code has to leave, with the frames as the loop goes on from them:
///
/// - the method has no code, or the machine stack has no room for it: its frame is on top;
/// - the code of the method left before its return, as for a call of a method with no code;
/// - the call threw, as for a Java stack with no room for the frame, or the method threw;
/// - the run ended with an error.
///
/// It never unwinds into the code that called it: a panic is kept in the context, as [`step`]
/// keeps one.
///
/// # Safety
///
/// `context` is what [`enter`] gave the code, and `called` the constant that the code was
/// made with, which the class keeps for as long as the VM runs.
pub(super) unsafe extern "C" fn call_static(
    context: *mut c_void,
    pc: u64,
    depth: u64,
    called: *const MethodRef,
) -> i64 {
    // SAFETY: what the caller says.
    unsafe { call(context, (pc, depth), called, CallOfCode::Static) }
}

/// [`call_static`] for `invokespecial`: the object that the method is called on is below the
/// arguments, and is the first local of the frame of the method.
///
/// # Safety
///
/// As for [`call_static`].
pub(super) unsafe extern "C" fn call_special(
    context: *mut c_void,
    pc: u64,
    depth: u64,
    called: *const MethodRef,
) -> i64 {
    // SAFETY: what the caller says.
    unsafe { call(context, (pc, depth), called, CallOfCode::Special) }
}

/// `invokevirtual` for compiled code, by the constant `called`, which an instruction has
/// read ([`constant_of_a_call_on_an_object`]). The object that the method is called on is
/// below the arguments, and its class tells the method: the one that the interpreter keeps
/// for that class and this constant.
///
/// If the method is one that the code can call by itself, the call is made as
/// [`call_static`] makes it, and returns what that returns. Every other call is made by the
/// handler of the instruction, by [`step`], and returns what that returns: of a null object,
/// which throws, of an object of a class that the instruction has not met, whose method the
/// handler finds and keeps, and of a native method or a `synchronized` one.
///
/// # Safety
///
/// As for [`call_static`].
pub(super) unsafe extern "C" fn call_virtual(
    context: *mut c_void,
    pc: u64,
    depth: u64,
    called: *const MethodRef,
) -> i64 {
    // SAFETY: what the caller says.
    unsafe { call_on_an_object(context, (pc, depth), called, BYTES_OF_A_CALL) }
}

/// [`call_virtual`] for `invokeinterface`.
///
/// # Safety
///
/// As for [`call_static`].
pub(super) unsafe extern "C" fn call_interface(
    context: *mut c_void,
    pc: u64,
    depth: u64,
    called: *const MethodRef,
) -> i64 {
    // SAFETY: what the caller says.
    unsafe {
        call_on_an_object(
            context,
            (pc, depth),
            called,
            BYTES_OF_A_CALL_BY_AN_INTERFACE,
        )
    }
}

/// How many bytes an `invokeinterface` is.
const BYTES_OF_A_CALL_BY_AN_INTERFACE: u64 = 5;

/// [`call_virtual`], and [`call_interface`], for an instruction of `bytes` bytes. It is a
/// part of each of the two, as [`call`] is.
///
/// # Safety
///
/// As for [`call_static`].
#[cfg_attr(optimized, inline(always))]
unsafe fn call_on_an_object(
    context: *mut c_void,
    (pc, depth): (u64, u64),
    called: *const MethodRef,
    bytes: u64,
) -> i64 {
    let next_pc = pc + bytes;
    let entered = {
        // SAFETY: as in `step`, and a constant is kept for good.
        let (of_the_code, called) = unsafe { (&mut *context.cast::<Context<'_, '_>>(), &*called) };
        match of_the_code.method_of_the_object((pc, depth), called) {
            Some(method) => {
                match of_the_code.counts_a_call() {
                    Some(false) => {}
                    // the frame is in the newest code when the call has returned to it
                    Some(true) => return step(context, pc, depth, next_pc),
                    None => return LEFT,
                }
                let call = CallOfCode::OnAnObject(&method);
                of_the_code.frame_of_a_call((pc, depth, next_pc), called, call)
            }
            None if of_the_code.returns_the_identity_hash(called, next_pc) => return ON,
            // by the handler, which gets the context as the code hands it on: no reference
            // to it is held here any more
            None => return step(context, pc, depth, next_pc),
        }
    };
    // SAFETY: what the caller says, and the frame of the method is on top.
    unsafe { enter_for_a_call(context, entered, next_pc) }
}

/// How many bytes an `invokestatic` is, and an `invokespecial`: the instruction after the
/// call is so far from it.
const BYTES_OF_A_CALL: u64 = 3;

/// [`call_static`], and [`call_special`], by which of the two `call` is. It is a part of each
/// of the two: a call of code by code then has one frame of the VM on the machine stack.
///
/// # Safety
///
/// As for [`call_static`].
#[cfg_attr(optimized, inline(always))]
unsafe fn call(
    context: *mut c_void,
    (pc, depth): (u64, u64),
    called: *const MethodRef,
    call: CallOfCode<'_>,
) -> i64 {
    let next_pc = pc + BYTES_OF_A_CALL;
    let entered = {
        // SAFETY: as in `step`, and a constant is kept for good.
        let (of_the_code, called) = unsafe { (&mut *context.cast::<Context<'_, '_>>(), &*called) };
        match of_the_code.counts_a_call() {
            Some(false) => {}
            Some(true) => return step(context, pc, depth, next_pc),
            None => return LEFT,
        }
        of_the_code.frame_of_a_call((pc, depth, next_pc), called, call)
    };
    // SAFETY: what the caller says, and the frame of the method is on top.
    unsafe { enter_for_a_call(context, entered, next_pc) }
}

/// Calls the code of the method whose frame was made for a call of compiled code, as
/// `entered` tells, and returns what the function of the call returns: [`ON`] if the method
/// returned to the instruction at `next_pc`, and [`LEFT`] if not, or if the code is not to
/// be entered.
///
/// # Safety
///
/// `context` is what [`enter`] gave the code, and `entered` is of the frame on top.
#[cfg_attr(optimized, inline(always))]
unsafe fn enter_for_a_call(context: *mut c_void, entered: Option<Entered>, next_pc: u64) -> i64 {
    let Some(entered) = entered else {
        return LEFT;
    };
    #[cfg(test)]
    CALLED.with(|called| called.set(called.get() + 1));
    // SAFETY: the code of the method of the frame on top, and its first block, with the slots
    // of that frame, as `enter` has them. The context is the one that the code which calls
    // was handed. No reference to it is held here while the code of the method runs: that
    // code hands it to `step`, as every code does.
    let gone =
        unsafe { (entered.entry)(context, entered.slots, entered.stop_flag, entered.block) };
    if slots_returned(gone).is_some() {
        return ON;
    }
    // SAFETY: as in `step`: the code that had the context has returned.
    let context = unsafe { &mut *context.cast::<Context<'_, '_>>() };
    context.back_from_a_call(entered.height_of_the_caller, next_pc)
}

/// Where the code goes on that called the code of a method by itself, if that code left in another
/// way than by a return of its own: `height` is how high the frames went before the call, and
/// `next_pc` where the instruction after the call is. Returns [`ON`] if the VM made the return, and
/// [`LEFT`] if the code has to leave ([`Context::back_from_a_call`]).
///
/// # Safety
///
/// `context` is what [`enter`] gave the code.
pub(super) unsafe extern "C" fn back_from_a_call(
    context: *mut c_void,
    height: u64,
    next_pc: u64,
    _: u64,
) -> i64 {
    // SAFETY: as in `step`: the code that had the context has returned.
    let context = unsafe { &mut *context.cast::<Context<'_, '_>>() };
    context.back_from_a_call(height as usize, next_pc)
}

/// The loop of a run with the compiler on: until `frames` has no frame left, it enters the
/// code of the method of the newest frame where that frame is at a way in and the method has
/// code, and interprets otherwise.
///
/// A frame says by itself when it is at a way in (`StackFrame::take_way_in`), so the loop
/// looks for code only there, and not before every instruction.
///
/// What it interprets, it interprets up to the next place where it enters code, by one call
/// for all of it (`Run::steps_until`): code that is not compiled then costs little more than
/// it costs with no compiler. The first instruction is done by itself before that. Often it
/// is all there is to do, as the return of a method that code called, and the function for
/// one instruction costs less to call than the one for many.
pub(crate) fn run(
    run: &mut Run<'_>,
    frames: &mut StackFrames,
    last_value: &mut Vec<i32>,
    span: &mut Option<EnteredSpan>,
) -> Result<()> {
    // the code reads the flag of the safepoint of this thread at its branches backward
    let safepoint = JavaThread::safepoint();
    while let Some(frame) = frames.last_mut() {
        if let Some((entry, block)) = way_in_of(frame) {
            enter(entry, block, &safepoint, run, frames, last_value, span)?;
            continue;
        }
        run.step_out_of_line(frames, last_value, span)?;
        // a frame that has the note now is looked at above, as one that code left is
        if frames.last().is_some_and(|frame| !frame.is_at_a_way_in()) {
            let found = run.steps_until(frames, last_value, span, way_in_of)?;
            if let Some((entry, block)) = found {
                enter(entry, block, &safepoint, run, frames, last_value, span)?;
            }
        }
    }
    Ok(())
}

/// Where the loop enters code with `frame` as it is: the code of its method and the number of
/// the block, if the frame has the note that it is at a way in, its method has code, and the
/// code has a way in where the frame is. The note is taken off the frame.
fn way_in_of(frame: &mut StackFrame) -> Option<(Entry, u64)> {
    if !frame.take_way_in() {
        return None;
    }
    let compiled = frame.method().jit().compiled()?;
    let block = compiled.way_in_at(frame.pc(), frame.operand_stack_depth())?;
    Some((compiled.entry, block))
}

#[cfg(test)]
thread_local! {
    /// How many times this thread entered compiled code: for the tests of the loop, which
    /// nothing else tells whether it entered the code of a method or interpreted it.
    pub(super) static ENTERED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Runs the code `entry` from its block `block`, for the newest frame of `frames`, until it
/// leaves. An error is returned if an instruction of the code ended the run with one.
///
/// `safepoint` is the one whose flag the code looks at where it polls: that of the thread
/// that runs the code, for a program.
pub(super) fn enter(
    entry: Entry,
    block: u64,
    safepoint: &Safepoint,
    run: &mut Run<'_>,
    frames: &mut StackFrames,
    last_value: &mut Vec<i32>,
    span: &mut Option<EnteredSpan>,
) -> Result<()> {
    let Some(frame) = frames.last_mut() else {
        return Ok(());
    };
    let slots = frame.slots_for_compiled_code();
    #[cfg(test)]
    ENTERED.with(|entered| entered.set(entered.get() + 1));
    let mut context = Context {
        run,
        safepoint,
        frames,
        // a thread has one before it runs Java. Only the code of a unit test runs with none
        current_thread: JavaThread::current_thread().unwrap_or(0),
        last_value,
        span,
        failed: None,
        panicked: None,
    };
    // SAFETY: `entry` is the code that `translate` made of the method of the newest frame
    // (`Compiled::new`), and `block` the number of one of its blocks. The code hands the
    // pointer to the context to `step` and does nothing else with it, and `step` is done with
    // it when it returns: the context is not touched here while the code runs, and lives
    // until the code has returned. `slots` is where the slots of that frame are, as many as
    // the method has locals and room on its operand stack. They stay there while the frame
    // lives, and the code leaves as soon as another frame is on top. Between two calls of
    // `step` nothing but the code reads or writes them. The flag of the safepoint is a byte
    // that the code only reads, and `safepoint` is held for as long as the code runs.
    let gone = unsafe {
        entry(
            (&raw mut context).cast(),
            slots,
            safepoint.requested_flag(),
            block,
        )
    };
    if let Some(slots) = slots_returned(gone) {
        // a call returned to the frame that is on top now: the loop can enter its code there
        if let Some(caller) = context.frames.last_mut() {
            caller.got_back_from_a_call(slots);
        }
    }
    if let Some(panic) = context.panicked {
        // the panic goes on from here as if no generated code had been in its way
        std::panic::resume_unwind(panic);
    }
    context.failed.map_or(Ok(()), Err)
}

/// Does one instruction for compiled code, by the function of the interpreter for one
/// instruction, with its poll, what it notes in the frame and what it does with an error.
///
/// The instruction is the one at `pc`, and the operand stack is `depth` slots deep before
/// it. The code knows both when it is compiled, and does not keep them in the frame while it
/// runs its own instructions: they are written to the frame here, before the VM looks at it.
/// `next_pc` is where the instruction after this one is in the code.
///
/// Returns where the code goes on: [`ON`] if the frame is still the one on top and at
/// `next_pc`, the number of the block that starts where the frame is if it is elsewhere in
/// its method, and [`LEFT`] if the code has to leave. It leaves when another frame is on top,
/// as after a call, a return and an exception that another frame handles, and when the run
/// has ended with an error.
///
/// It never unwinds into the code that called it, which has nothing that tells how to unwind
/// it: an error is kept in the context, and so is a panic, for [`enter`] to go on with.
pub(super) extern "C" fn step(context: *mut c_void, pc: u64, depth: u64, next_pc: u64) -> i64 {
    // SAFETY: generated code hands back the pointer that `enter` gave it, to a context that
    // lives until the code returns and that nothing else touches meanwhile.
    let context = unsafe { &mut *context.cast::<Context<'_, '_>>() };
    if !context.write_back(pc, depth) {
        return LEFT;
    }
    let height_before = context.frames.height();
    // What the step leaves half done when it panics is looked at by nobody: the code leaves,
    // and `enter` goes on with the panic.
    let done = std::panic::catch_unwind(AssertUnwindSafe(|| {
        context
            .run
            .step_out_of_line(context.frames, context.last_value, context.span)
    }));
    context.gone_after(done, height_before, next_pc)
}

/// [`step`] for an instruction that the code does by the handler only for want of what the
/// interpreter had not found when the method was compiled: the field, the class or the method
/// that the instruction names. The handler finds it now, or has found it at a step before.
///
/// The step is counted for the method of the code, which is compiled again when its code
/// has done many such steps (`policy::count_a_wait`): the code that is made then has what
/// was found since, and does the instruction with no handler. The code that calls is not
/// changed by it. At the step that the count tells of, the code leaves: the loop enters the
/// newest code of the method where the frame is at a way in next.
pub(super) extern "C" fn step_that_waits(
    context: *mut c_void,
    pc: u64,
    depth: u64,
    next_pc: u64,
) -> i64 {
    // the method of the code: that of the frame on top before the step, which can pop it
    let method = {
        // SAFETY: as in `step`.
        let context = unsafe { &mut *context.cast::<Context<'_, '_>>() };
        context.frames.last().map(StackFrame::method)
    };
    let gone = step(context, pc, depth, next_pc);
    // SAFETY: as in `step`, which is done with the context.
    let context = unsafe { &mut *context.cast::<Context<'_, '_>>() };
    let (Some(method), None, None) = (method, &context.failed, &context.panicked) else {
        return gone;
    };
    match context.counts_a_wait(method) {
        Some(false) => gone,
        _ => LEFT,
    }
}

/// A return for compiled code: of the instruction `opcode` at `pc`, one of the six returns,
/// which the method runs with an operand stack of `depth` slots.
///
/// The frame is popped by the handler of the returns, with all that the handler does
/// (`Run::return_of_compiled_code`). It is not done by [`step`]: the code knows which
/// instruction it is, where a step reads the instruction and looks for its handler among
/// all.
///
/// Returns what [`step`] returns for a return: [`LEFT`] as a rule, as the frame is no longer
/// on top, and the number of a block if the frame is still on top, at a handler of what the
/// return threw.
pub(super) extern "C" fn return_(context: *mut c_void, pc: u64, depth: u64, opcode: u64) -> i64 {
    // a unit test stops the code at a return as it stops it at an instruction of the handler
    #[cfg(test)]
    if STOPS_AT.with(std::cell::Cell::get) == Some(pc) {
        return step_up_to(context, pc, depth, NO_NEXT_PC);
    }
    // SAFETY: as in `step`.
    let context = unsafe { &mut *context.cast::<Context<'_, '_>>() };
    if !context.write_back(pc, depth) {
        return LEFT;
    }
    let height_before = context.frames.height();
    let done = std::panic::catch_unwind(AssertUnwindSafe(|| {
        context.run.return_of_compiled_code(
            context.frames,
            context.last_value,
            pc as usize,
            opcode as u8,
        )
    }));
    context.gone_after(done, height_before, NO_NEXT_PC)
}

/// What [`step`] is told for the place of the next instruction where there is none: no
/// instruction is there.
const NO_NEXT_PC: u64 = u64::MAX;

/// Writes back where the frame is, for compiled code that leaves at an instruction it cannot
/// do: one whose check failed, as a division by zero. The instruction is the one at `pc`, and
/// the operand stack is `depth` slots deep before it. The frame is then as the interpreter has
/// it before that instruction, and the interpreter does the instruction, and throws what it
/// throws.
///
/// The note of a way in is taken off the frame: the loop is to interpret this instruction,
/// and not to enter the code at it again.
pub(super) extern "C" fn leaves_at(context: *mut c_void, pc: u64, depth: u64) {
    // SAFETY: as in `step`.
    let context = unsafe { &mut *context.cast::<Context<'_, '_>>() };
    context.write_back(pc, depth);
    if let Some(frame) = context.frames.last_mut() {
        frame.take_way_in();
    }
}

/// [`leaves_at`] for the code of a method inside, whose frame the code has made.
///
/// It is counted for the method of the code as a wait is: a method inside does not get here in code
/// that is made when more is known, if it got to what had never run before.
pub(super) extern "C" fn leaves_inside_at(context: *mut c_void, pc: u64, depth: u64) {
    leaves_at(context, pc, depth);
    // SAFETY: as in `step`.
    let context = unsafe { &mut *context.cast::<Context<'_, '_>>() };
    if let Some(method) = context.method_of_the_code() {
        // the code leaves, whatever the count says, and a panic is kept
        let _ = context.counts_a_wait(method);
    }
    if let Some(frame) = context.frames.last_mut() {
        frame.is_inside_no_more();
    }
}

/// The remainder of `a` by `b` as `frem` has it, for compiled code: what is left of `a` when
/// `b` is taken off it a whole number of times, with the sign of `a`. The machine has no
/// instruction for it, and the handler of the interpreter does it by this same operation.
pub(super) extern "C" fn frem(a: f32, b: f32) -> f32 {
    a % b
}

/// [`frem`] for two numbers of `double`: `drem`.
pub(super) extern "C" fn drem(a: f64, b: f64) -> f64 {
    a % b
}

/// What compiled code goes by from a reference to a word of an instance or to an element of
/// an array, which it reads and writes where it is ([`way_to_an_object`]).
#[derive(Clone, Copy, Debug)]
pub(super) struct WayToAnObject {
    /// Where the slots of the table of the objects are, one for each number of 32 bits: a pointer
    /// to the object of the reference with that number, or null. They stay there for as long as
    /// the VM runs.
    pub(super) slots: usize,
    /// Where the number of slots is that have memory, 64 bits, if a slot that has none cannot be
    /// read. Where it can, it reads as null.
    pub(super) made: Option<usize>,
    /// Where what describes an object has its kind, a byte, and the kinds there are. What
    /// describes an object is the first thing in it, a pointer.
    pub(super) kind_at: i32,
    /// Where what describes an object has the `Class` object of its class, 32 bits, which are zero
    /// until it was asked for.
    pub(super) mirror_at: i32,
    pub(super) kind_of_an_instance: u8,
    pub(super) kind_of_an_array: u8,
    /// Where what describes an instance has the number of its words.
    pub(super) number_of_words_at: i32,
    /// Where what describes an instance has the id of its class.
    pub(super) class_at: i32,
    /// Where what describes an instance has whether the instance is finalized: a byte, one or
    /// zero.
    pub(super) has_finalizer_at: i32,
    /// Where an instance has its words, from where it starts.
    pub(super) words_at: i32,
    /// Where what describes an array has the number of bytes of an element, and whether an
    /// element of two bytes has no sign: a byte, one or zero.
    pub(super) element_bytes_at: i32,
    pub(super) unsigned_at: i32,
    /// Where an array has the number of bytes that all its elements take, and where its
    /// elements start, from where it starts.
    pub(super) bytes_at: i32,
    pub(super) elements_at: i32,
}

// what describes an object has its kind in one place, whichever of the two it describes
const _: () = assert!(Layout::KIND_AT == ArrayType::KIND_AT);
// and the `Class` object of its class
const _: () = assert!(Layout::MIRROR_AT == ArrayType::MIRROR_AT);

/// The way from a reference to a word of an instance and to an element of an array, for
/// compiled code: as `Heap::get_object_field_word` and `Heap::get_array_element` go it.
pub(super) fn way_to_an_object() -> WayToAnObject {
    let (slots, made) = HEAP.slots_for_compiled_code();
    WayToAnObject {
        slots: slots as usize,
        made: cfg!(windows).then_some(made as usize),
        kind_at: Layout::KIND_AT as i32,
        mirror_at: Layout::MIRROR_AT as i32,
        kind_of_an_instance: KIND_OF_AN_INSTANCE,
        kind_of_an_array: KIND_OF_AN_ARRAY,
        number_of_words_at: Layout::WORDS_AT as i32,
        class_at: Layout::CLASS_AT as i32,
        has_finalizer_at: Layout::HAS_FINALIZER_AT as i32,
        words_at: JavaInstance::WORDS_AT as i32,
        element_bytes_at: ArrayType::ELEMENT_BYTES_AT as i32,
        unsigned_at: ArrayType::UNSIGNED_AT as i32,
        bytes_at: Array::BYTES_AT as i32,
        elements_at: Array::ELEMENTS_AT as i32,
    }
}

/// Where the word of the static field `field` is, which compiled code reads and writes there:
/// 64 bits, for as long as the VM runs, as the interpreter keeps the field for good.
pub(super) fn word_of_static(field: &FieldValue) -> usize {
    field.word_at()
}

/// The layout that the interpreter keeps for the class that the constant at `index` names, of
/// the class that `refs` is of: what `new` makes an instance by, kept once the class is
/// initialized. `None` if nothing is kept yet.
pub(super) fn layout_of_new(refs: &Refs, index: u16) -> Option<&'static Layout> {
    refs.classes().kept(index)?.of_new()
}

/// What the call site gives that the constant at `index` names, of the class that `refs` is of.
/// `None` if it is not linked yet.
pub(super) fn given_by_a_call_site(refs: &'static Refs, index: u16) -> Option<&'static Given> {
    refs.call_sites().get(index)
}

/// The class that the interpreter keeps for the constant at `index`, of the class that `refs`
/// is of, with the answers that `checkcast` and `instanceof` found for it so far. `None` if
/// no instruction has read the constant yet.
pub(super) fn class_of_a_cast(refs: &'static Refs, index: u16) -> Option<&'static ClassRef> {
    refs.classes().kept(index)
}

/// What [`cast`] returns: the object is one of the class, or it is none, or no answer is kept for
/// the class of the object.
pub(super) const IS_ONE: i64 = 1;
pub(super) const IS_NONE: i64 = 0;
pub(super) const NOT_TOLD: i64 = 2;

/// What [`store_a_reference`] gives the code when the array has the element.
pub(super) const IS_STORED: i64 = 1;

/// Stores `value` in the element at `index` of `array`, for an `aastore` of compiled code: null, or
/// an object of a class of which the type of the array has kept that it takes it. Returns
/// [`IS_STORED`] if it did, and 0 where the interpreter has to do the instruction: it throws, or
/// finds whether the array takes an object of the class, and keeps that.
pub(super) extern "C" fn store_a_reference(array: u64, index: u64, value: u64) -> i64 {
    let (array, index, value) = (array as i32, index as i32, value as i32);
    let takes = |of_array: &ArrayType| {
        value == 0
            || of_array.takes_any_object()
            || HEAP
                .class_key(value)
                .and_then(|class| of_array.takes(class))
                .unwrap_or(false)
    };
    i64::from(HEAP.store_a_reference_if(array, index, value, takes))
}

/// Whether the object that `reference` refers to is one of the class `class`, which the interpreter
/// keeps for the constant of a `checkcast` or an `instanceof` with the answers that it found:
/// [`IS_ONE`], [`IS_NONE`] or [`NOT_TOLD`]. For null it is what `null_is_one` tells: null can be cast
/// to every class, and is an instance of none.
///
/// It looks at no frame, and changes nothing but the place of the class in the answers for compiled
/// code (`ClassRef::answers`): the code finds the answer there the next time.
///
/// # Safety
///
/// `class` is the class that the code was made with, which is kept for as long as the VM runs.
pub(super) unsafe extern "C" fn cast(
    reference: u64,
    class: *const ClassRef,
    null_is_one: u64,
) -> i64 {
    // SAFETY: a class that is kept for good, as the caller says.
    let class = unsafe { &*class };
    let kept = match reference as u32 as i32 {
        0 => Some(null_is_one != 0),
        reference => HEAP
            .class_key_and_what_describes(reference)
            .and_then(|(of, described_at)| class.is_instance_for_compiled_code(of, described_at)),
    };
    match kept {
        Some(true) => IS_ONE,
        Some(false) => IS_NONE,
        None => NOT_TOLD,
    }
}

/// `new` for compiled code, of a class whose layout the interpreter keeps, which it does once
/// the class is initialized: makes an instance by `layout`, every field of it zero, and puts
/// the reference to it on the operand stack of the frame.
///
/// The instruction is the one at `pc`, and the operand stack is `depth` slots deep before it.
/// Both are written to the frame first, as [`step`] writes them: the heap may be collected to
/// make room for the instance, and the roots of a frame are told by where it is.
///
/// Returns [`GOES_ON`], or [`LEFT`] where the code has to leave: there is no room for the
/// instance. The frame is then as it was before the instruction, and the interpreter does the
/// instruction, and throws the `OutOfMemoryError`.
///
/// It never unwinds into the code that called it: a panic is kept in the context, as [`step`]
/// keeps one.
///
/// # Safety
///
/// `context` is what [`enter`] gave the code, and `layout` the layout that the code was made
/// with, which lives as long as the VM does.
pub(super) unsafe extern "C" fn new_instance(
    context: *mut c_void,
    pc: u64,
    depth: u64,
    layout: *const Layout,
) -> i64 {
    // SAFETY: as in `step`, and a layout is kept for good.
    let (context, layout) = unsafe { (&mut *context.cast::<Context<'_, '_>>(), &*layout) };
    if !context.write_back(pc, depth) {
        return LEFT;
    }
    let made = std::panic::catch_unwind(AssertUnwindSafe(|| {
        // the locals that hold a reference are told by the instruction that the frame is at
        context.frames.last_mut()?.set_bci(pc as usize);
        let instance = JavaInstance::new(layout);
        gc::make_room(instance.size()).ok()?;
        let reference = HEAP.create_instance(instance);
        let frame = context.frames.last_mut()?;
        frame.push(Slot::Ref(reference)).ok()
    }));
    match made {
        Ok(Some(())) => {
            // the instance is in the frame, which holds it from here on
            context.run.forget_what_is_in_flight();
            GOES_ON
        }
        Ok(None) => LEFT,
        Err(panic) => {
            context.panicked = Some(panic);
            LEFT
        }
    }
}

/// [`new_instance`] that looks at no frame: for the code of a method inside, which has none, and for
/// any other code, which has its operand stack in registers. Returns the reference to the instance,
/// or zero if the heap has no room for it with no collection.
///
/// # Safety
///
/// As for [`new_instance`].
pub(super) unsafe extern "C" fn instance_if_there_is_room(
    context: *mut c_void,
    layout: *const Layout,
    _: u64,
) -> u64 {
    // SAFETY: as in `new_instance`.
    let (context, layout) = unsafe { (&mut *context.cast::<Context<'_, '_>>(), &*layout) };
    let made = std::panic::catch_unwind(AssertUnwindSafe(|| {
        let has_room = HEAP.has_room_for(layout.size());
        has_room.then(|| HEAP.create_instance(JavaInstance::new(layout)))
    }));
    match made {
        Ok(Some(reference)) => {
            // no collection comes before the code has put the reference in a frame
            context.run.forget_what_is_in_flight();
            u64::from(reference as u32)
        }
        // what panicked panics again where it can be told
        _ => 0,
    }
}

/// Where the flag of an overfull heap is, which compiled code reads where it polls: a byte
/// that is zero for as long as the heap is not overfull. It is there for as long as the VM
/// runs.
pub(super) fn overfull_flag() -> *const u8 {
    HEAP.overfull_flag()
}

/// The poll of a branch backward of compiled code, which goes to the instruction at `pc`,
/// where the operand stack is `depth` slots deep. The code calls for it when it finds that
/// the thread was asked to stop, or that the heap is overfull, and with a collection at
/// every poll (`-XX:+GCStressAtSafepoints`) at each branch backward.
///
/// A thread that was asked to stop does so here, at once. A call for another reason is
/// counted as an instruction of the interpreter is, and the heap is collected where the
/// count says so: a heap that is over its capacity with nothing to free is overfull again
/// with each object that the VM makes for itself, and a loop that polled it at each of its
/// rounds would collect at each of them.
///
/// The frame is written back first: it is then as the interpreter has it before the
/// instruction at `pc`, for whoever looks at it while the thread is stopped. Returns
/// [`GOES_ON`], or [`LEFT`] if the poll ended the run with an error.
pub(super) extern "C" fn poll(context: *mut c_void, pc: u64, depth: u64) -> i64 {
    // SAFETY: as in `step`.
    let context = unsafe { &mut *context.cast::<Context<'_, '_>>() };
    if !context.write_back(pc, depth) {
        return LEFT;
    }
    #[cfg(test)]
    POLLED.with(|polled| polled.set(polled.get() + 1));
    let counted = !context.safepoint.asked_to_stop();
    let done = std::panic::catch_unwind(AssertUnwindSafe(|| {
        context.run.poll_of_compiled_code(context.frames, counted)
    }));
    match done {
        Ok(Ok(())) => GOES_ON,
        Ok(Err(error)) => {
            context.failed = Some(error);
            LEFT
        }
        Err(panic) => {
            context.panicked = Some(panic);
            LEFT
        }
    }
}

#[cfg(test)]
thread_local! {
    /// How many times compiled code called [`poll`] on this thread: for the tests of the poll.
    pub(super) static POLLED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
thread_local! {
    /// Where [`step_up_to`] stops the code, for the unit test that this thread runs.
    pub(super) static STOPS_AT: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// [`step`] for a unit test that compares the frame of the interpreter with the frame of the
/// code after some instructions: at the instruction that the test named ([`STOPS_AT`]), it
/// does nothing but write back where the frame is, and has the code leave. The frame is then
/// as the interpreter has it before that instruction.
#[cfg(test)]
pub(super) extern "C" fn step_up_to(
    context: *mut c_void,
    pc: u64,
    depth: u64,
    next_pc: u64,
) -> i64 {
    if STOPS_AT.with(std::cell::Cell::get) != Some(pc) {
        return step(context, pc, depth, next_pc);
    }
    // SAFETY: as in `step`.
    let context = unsafe { &mut *context.cast::<Context<'_, '_>>() };
    context.write_back(pc, depth);
    LEFT
}
