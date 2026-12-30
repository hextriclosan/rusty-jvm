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
use crate::vm::heap::java_instance::{Element, JavaInstance};
use crate::vm::heap::layout::{Kind, Layout};
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::method_area::class_refs::ClassRef;
use crate::vm::method_area::field::FieldValue;
use crate::vm::method_area::java_class::Refs;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::method_refs::{Implementation, MethodRef};
use crate::vm::safepoint::Safepoint;
use crate::vm::stack::slot::Slot;
use crate::vm::stack::stack_frame::{StackFrame, StackFrames};
use std::any::Any;
use std::ffi::c_void;
use std::panic::AssertUnwindSafe;
use tracing::span::EnteredSpan;

/// The machine code of a method. It gets what its calls of the VM are handed back, which only
/// the VM reads, where the slots of the frame are, where the flag is that asks the thread to
/// stop, and the number of the block to start at. It returns when it leaves.
pub(super) type Entry = unsafe extern "C" fn(*mut c_void, *mut Slot, *const u8, u64);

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
    pub(super) fn new(entry: Entry, blocks: Blocks) -> Self {
        Self { entry, blocks }
    }

    /// The number of the block that the loop enters the code at for a frame that is at `pc`
    /// with an operand stack of `depth` slots, if `pc` is a way in. The code goes by the depth
    /// that the blocks have for the instruction: a frame with another is not entered.
    pub(super) fn way_in_at(&self, pc: usize, depth: usize) -> Option<u64> {
        self.blocks.way_in_at(pc, depth).map(|number| number as u64)
    }
}

/// What a run has for the code it enters, and what the code hands back to [`step`]. Generated
/// code does not read it.
struct Context<'r, 'a> {
    run: &'r mut Run<'a>,
    /// The safepoint whose flag the code looks at where it polls.
    safepoint: &'r Safepoint,
    frames: &'r mut StackFrames,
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
        let frames_of_the_caller = self.frames.len();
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
        if self.frames.len() != frames_of_the_caller + 1 {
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
            frames_of_the_caller,
        })
    }

    /// Whether the code that made a call goes on after it, for [`call_static`]: the code of
    /// the method has left, and the frame of the caller, with which the run had
    /// `frames_of_the_caller` frames, is on top again at `next_pc`. Returns [`ON`] then, and
    /// [`LEFT`] otherwise.
    #[cfg_attr(optimized, inline(always))]
    fn back_from_a_call(&mut self, frames_of_the_caller: usize, next_pc: u64) -> i64 {
        if self.failed.is_some() || self.panicked.is_some() {
            return LEFT;
        }
        if self.frames.len() != frames_of_the_caller {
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
    /// `frames_before` frames before it, and the instruction after it is at `next_pc`.
    ///
    /// Returns [`ON`] if the frame is still the one on top and at `next_pc`, the number of
    /// the block that starts where the frame is if it is elsewhere in its method, and
    /// [`LEFT`] if the code has to leave: another frame is on top, or the run has ended with
    /// an error, which is kept for [`enter`], as a panic is.
    fn gone_after(
        &mut self,
        done: std::thread::Result<Result<()>>,
        frames_before: usize,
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
        if self.frames.len() != frames_before {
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
        let method = called.of_class(HEAP.class_key(reference)?)?;
        runs_in_a_frame(&method, chunks).then_some(method)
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
    frames_of_the_caller: usize,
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
                let call = CallOfCode::OnAnObject(&method);
                of_the_code.frame_of_a_call((pc, depth, next_pc), called, call)
            }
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
        let (context, called) = unsafe { (&mut *context.cast::<Context<'_, '_>>(), &*called) };
        context.frame_of_a_call((pc, depth, next_pc), called, call)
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
    unsafe {
        (entered.entry)(context, entered.slots, entered.stop_flag, entered.block);
    }
    // SAFETY: as in `step`: the code that had the context has returned.
    let context = unsafe { &mut *context.cast::<Context<'_, '_>>() };
    context.back_from_a_call(entered.frames_of_the_caller, next_pc)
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
    unsafe {
        entry(
            (&raw mut context).cast(),
            slots,
            safepoint.requested_flag(),
            block,
        )
    };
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
    let frames_before = context.frames.len();
    // What the step leaves half done when it panics is looked at by nobody: the code leaves,
    // and `enter` goes on with the panic.
    let done = std::panic::catch_unwind(AssertUnwindSafe(|| {
        context
            .run
            .step_out_of_line(context.frames, context.last_value, context.span)
    }));
    context.gone_after(done, frames_before, next_pc)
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
    let frames_before = context.frames.len();
    let done = std::panic::catch_unwind(AssertUnwindSafe(|| {
        context.run.return_of_compiled_code(
            context.frames,
            context.last_value,
            pc as usize,
            opcode as u8,
        )
    }));
    context.gone_after(done, frames_before, NO_NEXT_PC)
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

/// Where the word of the static field `field` is, which compiled code reads and writes there:
/// 64 bits, for as long as the VM runs, as the interpreter keeps the field for good.
pub(super) fn word_of_static(field: &FieldValue) -> usize {
    field.word_at()
}

/// What the word of a field holds, as compiled code tells it to [`get_field`] and
/// [`put_field`]: a number for each kind.
pub(super) fn number_of(kind: Kind) -> u64 {
    match kind {
        Kind::Narrow => NARROW,
        Kind::Reference => REFERENCE,
        Kind::Wide => WIDE,
    }
}

const NARROW: u64 = 0;
const REFERENCE: u64 = 1;
const WIDE: u64 = 2;

/// `getfield` for compiled code, of a field that the interpreter has found: the field is in
/// the word `word` of an instance, and holds what `kind` says ([`number_of`]).
///
/// `top` is where the reference to the instance is, on top of the operand stack. The value of
/// the field goes there, tagged as a reference if it is one, and into the slot after it as
/// well if it is a `long` or a `double`: the low half first, as the interpreter keeps it.
///
/// Returns [`GOES_ON`], or [`LEFT`] where the code has to leave: the reference is null, or the
/// heap has no such word for it. Nothing is written then, and the interpreter does the
/// instruction, and throws.
///
/// # Safety
///
/// `top` is where a slot of a frame is, with a slot after it for a field of two slots: the
/// frame is there for as long as the function runs, and nothing else reads or writes it.
pub(super) unsafe extern "C" fn get_field(top: *mut Slot, word: u64, kind: u64) -> i64 {
    // SAFETY: a slot of the frame, as the caller says.
    let reference = unsafe { top.read() }.value();
    if reference == 0 {
        return LEFT;
    }
    let Ok(value) = HEAP.get_object_field_word(reference, word as usize) else {
        return LEFT;
    };
    // SAFETY: the slot of the reference, and the one after it for a value of two slots, are
    // slots of the frame, as the caller says.
    unsafe {
        match kind {
            REFERENCE => top.write(Slot::Ref(value as u32 as i32)),
            WIDE => {
                top.write(Slot::Value(value as u32 as i32));
                top.add(1).write(Slot::Value((value >> 32) as u32 as i32));
            }
            _ => top.write(Slot::Value(value as u32 as i32)),
        }
    }
    GOES_ON
}

/// `putfield` for compiled code, of a field that the interpreter has found: the field is in
/// the word `word` of an instance, and holds what `kind` says ([`number_of`]).
///
/// `below` is where the reference to the instance is on the operand stack: the value to store
/// is in the slot after it, and in the one after that as well if it is a `long` or a `double`.
///
/// Returns [`GOES_ON`], or [`LEFT`] where the code has to leave: the reference is null, or the
/// heap has no such word for it. The interpreter does the instruction then, and throws.
///
/// # Safety
///
/// `below` is where a slot of a frame is, with a slot after it, and one more for a field of
/// two slots: the frame is there for as long as the function runs, and nothing else reads or
/// writes it.
pub(super) unsafe extern "C" fn put_field(below: *mut Slot, word: u64, kind: u64) -> i64 {
    // SAFETY: slots of the frame, as the caller says.
    let (reference, low) = unsafe { (below.read().value(), below.add(1).read().value()) };
    if reference == 0 {
        return LEFT;
    }
    let value = match kind {
        WIDE => {
            // SAFETY: a field of two slots has the second of them there, as the caller says.
            let high = unsafe { below.add(2).read() }.value();
            u64::from(low as u32) | u64::from(high as u32) << 32
        }
        _ => u64::from(low as u32),
    };
    match HEAP.set_object_field_word(reference, word as usize, value) {
        Ok(()) => GOES_ON,
        Err(_) => LEFT,
    }
}

/// The layout that the interpreter keeps for the class that the constant at `index` names, of
/// the class that `refs` is of: what `new` makes an instance by, kept once the class is
/// initialized. `None` if nothing is kept yet.
pub(super) fn layout_of_new(refs: &Refs, index: u16) -> Option<&'static Layout> {
    refs.classes().kept(index)?.of_new()
}

/// The class that the interpreter keeps for the constant at `index`, of the class that `refs`
/// is of, with the answers that `checkcast` and `instanceof` found for it so far. `None` if
/// no instruction has read the constant yet.
pub(super) fn class_of_a_cast(refs: &'static Refs, index: u16) -> Option<&'static ClassRef> {
    refs.classes().kept(index)
}

/// `instanceof` for compiled code, and `checkcast` if `checks` is not zero, of the class
/// `class`, which the interpreter keeps for the constant of the instruction with the answers
/// that it found: whether an object of a class is one of `class`.
///
/// `top` is where the reference to the object is, on top of the operand stack. `instanceof`
/// puts its answer there, one or zero, and zero for null. `checkcast` leaves the reference
/// where it is, for an object of the class and for null.
///
/// Returns [`GOES_ON`], or [`LEFT`] where the code has to leave: no answer is kept for the
/// class of the object, or the object cannot be cast. Nothing is written then, and the
/// interpreter does the instruction: it finds the answer and keeps it, or throws.
///
/// # Safety
///
/// `top` is where a slot of a frame is: the frame is there for as long as the function runs,
/// and nothing else reads or writes it. `class` is the class that the code was made with,
/// which is kept for as long as the VM runs.
pub(super) unsafe extern "C" fn cast(top: *mut Slot, class: *const ClassRef, checks: u64) -> i64 {
    // SAFETY: a slot of the frame, and a class that is kept for good, as the caller says.
    let (reference, class) = unsafe { (top.read().value(), &*class) };
    let is = match reference {
        // null is an instance of no class, and can be cast to every class
        0 => checks != 0,
        _ => {
            let kept = HEAP
                .class_key(reference)
                .and_then(|of_object| class.is_instance(of_object));
            let Some(is) = kept else {
                return LEFT;
            };
            is
        }
    };
    match (checks != 0, is) {
        (true, true) => GOES_ON,
        (true, false) => LEFT,
        (false, is) => {
            // SAFETY: as above.
            unsafe { top.write(Slot::Value(i32::from(is))) };
            GOES_ON
        }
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

/// The array loads for compiled code, all but none: `iaload`, `laload`, `faload`, `daload`,
/// `aaload`, `baload`, `caload` and `saload`. `kind` says what the instruction loads
/// ([`number_of`]): a value of one slot, a reference, or a value of two slots.
///
/// `below` is where the reference to the array is on the operand stack, with the index in
/// the slot after it. The element goes where the reference was, tagged as a reference if it
/// is one, and into the slot after it as well if it is a `long` or a `double`: the low half
/// first, as the interpreter keeps it.
///
/// Returns [`GOES_ON`], or [`LEFT`] where the code has to leave: the reference is null, the
/// array has no element at the index, or the element is not of the kind that the instruction
/// loads. Nothing is written then, and the interpreter does the instruction, and throws.
///
/// # Safety
///
/// `below` is where a slot of a frame is, with a slot after it: the frame is there for as
/// long as the function runs, and nothing else reads or writes it.
pub(super) unsafe extern "C" fn get_element(below: *mut Slot, kind: u64) -> i64 {
    // SAFETY: slots of the frame, as the caller says.
    let (reference, index) = unsafe { (below.read().value(), below.add(1).read().value()) };
    if reference == 0 {
        return LEFT;
    }
    let Ok(Some(element)) = HEAP.get_array_element(reference, index) else {
        return LEFT;
    };
    let (first, second) = match (element, kind) {
        (Element::Narrow(reference), REFERENCE) => (Slot::Ref(reference), None),
        (Element::Narrow(value), NARROW) => (Slot::Value(value), None),
        (Element::Wide(word), WIDE) => {
            let high = Slot::Value((word >> 32) as u32 as i32);
            (Slot::Value(word as u32 as i32), Some(high))
        }
        _ => return LEFT,
    };
    // SAFETY: the slot of the reference and the one of the index, as the caller says.
    unsafe {
        below.write(first);
        if let Some(second) = second {
            below.add(1).write(second);
        }
    }
    GOES_ON
}

/// The array stores for compiled code, all but `aastore`, which asks whether what it stores
/// fits the array: `iastore`, `lastore`, `fastore`, `dastore`, `bastore`, `castore` and
/// `sastore`. `kind` says what the instruction stores ([`number_of`]): a value of one slot
/// or of two.
///
/// `below` is where the reference to the array is on the operand stack: the index is in the
/// slot after it, and the value in the one after that, and in one more if it is a `long` or
/// a `double`. The array takes as many of the lowest bytes of the value as an element has.
///
/// Returns [`GOES_ON`], or [`LEFT`] where the code has to leave: the reference is null, or
/// the array has no element at the index. The interpreter does the instruction then, and
/// throws.
///
/// # Safety
///
/// `below` is where a slot of a frame is, with two slots after it, and one more for a value
/// of two slots: the frame is there for as long as the function runs, and nothing else reads
/// or writes it.
pub(super) unsafe extern "C" fn put_element(below: *mut Slot, kind: u64) -> i64 {
    // SAFETY: slots of the frame, as the caller says.
    let (reference, index, low) = unsafe {
        let (reference, index) = (below.read().value(), below.add(1).read().value());
        (reference, index, below.add(2).read().value())
    };
    if reference == 0 {
        return LEFT;
    }
    let word = match kind {
        WIDE => {
            // SAFETY: a value of two slots has the second of them there, as the caller says.
            let high = unsafe { below.add(3).read() }.value();
            u64::from(low as u32) | u64::from(high as u32) << 32
        }
        _ => u64::from(low as u32),
    };
    match HEAP.set_array_element(reference, index, word) {
        Ok(Some(())) => GOES_ON,
        _ => LEFT,
    }
}

/// `arraylength` for compiled code. `top` is where the reference to the array is, on top of
/// the operand stack: the length of the array goes there.
///
/// Returns [`GOES_ON`], or [`LEFT`] where the code has to leave: the reference is null, or
/// refers to no array. Nothing is written then, and the interpreter does the instruction,
/// and throws.
///
/// # Safety
///
/// `top` is where a slot of a frame is: the frame is there for as long as the function runs,
/// and nothing else reads or writes it.
pub(super) unsafe extern "C" fn array_length(top: *mut Slot) -> i64 {
    // SAFETY: a slot of the frame, as the caller says.
    let reference = unsafe { top.read() }.value();
    if reference == 0 {
        return LEFT;
    }
    let Ok(length) = HEAP.get_array_len(reference) else {
        return LEFT;
    };
    // SAFETY: as above.
    unsafe { top.write(Slot::Value(length)) };
    GOES_ON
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
