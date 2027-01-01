use crate::vm::error::{Error, Result};
use crate::vm::exception::common::throw_exception_with_ref;
use crate::vm::exception::helpers::throw_null_pointer_exception;
use crate::vm::execution_engine::common::last_frame_mut;
use crate::vm::execution_engine::invoker::{
    enter_method_monitor, invoke_from_the_stack, is_called_on_null,
};
use crate::vm::execution_engine::opcode::IFEQ;
use crate::vm::execution_engine::thread_stack;
use crate::vm::execution_engine::{
    ops_comparison_processor, ops_constant_processor, ops_control_processor,
    ops_conversion_processor, ops_extended_processor, ops_load_processor, ops_math_processor,
    ops_reference_processor, ops_stack_processor, ops_store_processor,
};
use crate::vm::gc;
use crate::vm::helper::is_reference;
use crate::vm::jit;
use crate::vm::jni::java_thread::{InFlight, JavaThread};
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::method_refs::MethodRef;
use crate::vm::safepoint;
use crate::vm::stack::stack_frame::{StackFrame, StackFrames};
use crate::vm::stack::stack_frames_util::StackFramesUtil;
use crate::vm::HEAP;
use std::fmt;
use tracing::span::EnteredSpan;
use tracing::{span, trace, Level};

/// How often (in bytecodes) the interpreter polls its safepoint. A power of two so the modulo is a
/// cheap mask; small enough that a dump request is serviced within microseconds.
const SAFEPOINT_POLL_INTERVAL: u32 = 4096;

pub(crate) struct Engine {}

impl Engine {
    /// Runs `java_method` in a segment of its own of the current thread's stack, on top of the
    /// segments of the runs this one is nested in. `set_arguments` puts the arguments of the
    /// call in the locals of the first frame.
    ///
    /// The segment is one that a run before this one left with the thread, if there is one,
    /// and is left with the thread again when this run ends: the frames of a run then take no
    /// memory of their own.
    ///
    /// `reason` tells the log why the VM runs the method. It is put into words only when the
    /// log takes it: a run that nobody traces makes no string of it.
    pub(crate) fn execute(
        java_method: &JavaMethod,
        set_arguments: impl FnOnce(&mut StackFrame) -> Result<()>,
        reason: fmt::Arguments<'_>,
    ) -> Result<Vec<i32>> {
        trace!("@@@ Entering execute: {reason}");

        // Starting this run is a call like any other, checked for room on both of the thread's
        // stacks: the OS stack its loop runs on, and the Java stack its frame goes on. Without
        // room, there is no frame here yet to throw the `StackOverflowError` in, so it goes back
        // to whatever made the call, for the frames there to handle.
        if thread_stack::native_stack_exhausted() {
            return Err(thread_stack::stack_overflow_error());
        }
        let method = java_method.frame_method_of_code()?;
        let mut stack_frames = StackFrames::new_segment();
        let result = match stack_frames.new_frame_of(method, &[], &[]) {
            Ok(frame) => set_arguments(frame),
            Err(_) => Err(thread_stack::stack_overflow_error()),
        }
        .and_then(|()| Self::run_segment(java_method, &mut stack_frames));
        // frames that an error left are popped, with their monitors released
        stack_frames.release_held_monitors();
        result
    }

    /// Runs `java_method` in `stack_frames`, whose one frame is of the method and has its
    /// arguments, until that frame returns or an error ends the run.
    fn run_segment(java_method: &JavaMethod, stack_frames: &mut StackFrames) -> Result<Vec<i32>> {
        // Register this segment on the thread's stack chain for the whole interpreter loop so
        // stack-walking natives can traverse it (and older segments) without a parameter. The
        // guard pops it on return/unwind, keeping the chain correct across native re-entries.
        let _stack_frames_guard = JavaThread::register_stack_frames(stack_frames);

        // What VM code makes while it handles an instruction is held for it until the instruction
        // is done: from the next one on, whatever is still needed is in a frame.
        let in_flight = JavaThread::in_flight();
        let result = last_frame_mut(stack_frames)
            .and_then(|frame| enter_method_monitor(frame, java_method))
            // Whether the just-in-time compiler is on is asked once for the run: the answer is
            // settled when the VM starts.
            .and_then(|()| match jit::on() {
                true => Self::interpret_and_enter_code(stack_frames, &in_flight),
                false => Self::interpret(stack_frames, &in_flight),
            });
        // The run hands an object it returns, or the exception it ended in, to the VM code that
        // started it, which keeps it in a local and may well run more Java before it passes it
        // on. With the frames of this run gone, nothing else is sure to hold it.
        match &result {
            Ok(value) if is_reference(java_method.get_method_descriptor().return_type()) => {
                JavaThread::hold_in_flight(value.first().copied().unwrap_or(0));
            }
            Err(error) => JavaThread::hold_in_flight(error.throwable_ref().unwrap_or(0)),
            Ok(_) => {}
        }
        if result.is_err() {
            // An error discards this segment, frames and all, instead of unwinding it: an uncaught
            // exception coming out of a nested segment (a failing class initializer, say) or an
            // internal error. Nothing pops those frames, so the monitors their `synchronized`
            // methods hold would stay owned by a thread that may be about to die, with every other
            // thread that needs them blocked for good.
            stack_frames.release_held_monitors();
        }
        result
    }

    /// The interpreter loop over `stack_frames`, until its last frame returns or an error, a
    /// Java exception no frame of the segment handles among them, ends it. `in_flight` is
    /// what the thread holds in flight, which the loop forgets at each instruction.
    ///
    /// The loop is a function of its own, and gets what it needs of the thread from whoever
    /// calls it. With the look at the thread's own state in this function, how rustc laid the
    /// loop out changed with code that the loop does not run: a round of an empty loop took
    /// 355 machine instructions in one build and 359 in the next, and every instruction a
    /// hundredth more.
    #[inline(never)]
    fn interpret(stack_frames: &mut StackFrames, in_flight: &InFlight) -> Result<Vec<i32>> {
        let mut last_value = vec![];
        let mut span = None;
        let mut run = Run::start(in_flight)?;
        while !stack_frames.is_empty() {
            run.step(stack_frames, &mut last_value, &mut span)?;
        }

        in_flight.release();
        Ok(last_value)
    }

    /// [`Self::interpret`] for a run with the just-in-time compiler on: its loop enters the
    /// code of a method where a frame is at a way in and its method has code, and does one
    /// instruction by the interpreter otherwise (`jit::run`).
    ///
    /// It is a function of its own, and so is the loop: the loop of [`Self::interpret`] then
    /// is what it is without a compiler. There the run is a value that nothing has the address
    /// of, and the loop has its count in a register. Handed to another loop by its address in
    /// the same function, the count was read and written in memory at each instruction, and
    /// an instruction cost 6% more.
    #[inline(never)]
    fn interpret_and_enter_code(
        stack_frames: &mut StackFrames,
        in_flight: &InFlight,
    ) -> Result<Vec<i32>> {
        let mut last_value = vec![];
        let mut span = None;
        let mut run = Run::start(in_flight)?;
        jit::run(&mut run, stack_frames, &mut last_value, &mut span)?;

        in_flight.release();
        Ok(last_value)
    }
}

#[cfg(test)]
thread_local! {
    /// How many times this thread polled between two instructions: for the tests of the poll
    /// of compiled code, which calls the VM more often than the VM polls.
    pub(crate) static POLLS_DONE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Which call compiled code makes by a constant ([`Run::call_of_compiled_code`]).
#[derive(Clone, Copy)]
pub(crate) enum CallOfCode<'a> {
    /// That of `invokestatic`: of the method that the constant keeps for it.
    Static,
    /// That of `invokespecial`: of the method that the constant keeps for it.
    Special,
    /// That of `invokevirtual` or of `invokeinterface`: of this method, which the class of
    /// the object has for the constant.
    OnAnObject(&'a JavaMethod),
}

/// A run of instructions on one segment of a thread's stack: what is kept from one instruction
/// to the next, and the function that does one instruction ([`Run::step`]).
///
/// The interpreter loop is a run that steps until its segment has no frame left. Compiled code
/// is a run too: where it has no machine code for an instruction, it does that one by the same
/// function, and so with the same poll, the same notes in the frame and the same way from an
/// error to a handler.
///
/// A run owns nothing that has to be given back: it is a few numbers and references, and a
/// loop that steps has them in registers. What has to be given back, the value of the last
/// frame and the span of an instruction that is traced, is whoever's that starts the run, and
/// is handed to each step.
pub(crate) struct Run<'a> {
    /// What VM code holds in flight on the thread, to forget at each instruction what the last
    /// one noted.
    in_flight: &'a InFlight,
    /// How many instructions the run has done. The safepoint is polled only every
    /// [`SAFEPOINT_POLL_INTERVAL`] of them: that bounds the time to a safepoint to a few
    /// microseconds, and keeps what an instruction pays for it to an increment of a register,
    /// where a poll is an atomic load.
    poll_counter: u32,
    /// Whether somebody traces the instructions: asked once for the run, as the answer is
    /// settled when the VM starts.
    tracing: bool,
}

impl<'a> Run<'a> {
    /// Starts a run on the current thread, which is about to run Java and has `in_flight` for
    /// what its VM code holds from here on.
    #[cfg_attr(optimized, inline(always))]
    pub(crate) fn start(in_flight: &'a InFlight) -> Result<Self> {
        debug_assert!(
            !safepoint::is_safe(),
            "a thread that is safe runs Java, which only a running one may"
        );
        // A run that VM code started may block before it ever gets to a poll, on a monitor or in
        // a read, and another thread may collect meanwhile. Under stress every run therefore
        // starts with a collection, so that whatever its caller holds without rooting it is lost
        // on the spot, not once a thread happens to collect at the wrong moment.
        if gc::stress() {
            gc::collect(gc::Cause::Stress)?;
        }
        Ok(Self {
            in_flight,
            poll_counter: 0,
            tracing: tracing::enabled!(Level::TRACE),
        })
    }

    /// Forgets what VM code noted as in flight for the instruction that is done: what a step
    /// does first for the instruction before it. Compiled code has it done after an
    /// instruction that it does by a function of its own, which makes an object: the object
    /// is in the frame by then.
    pub(crate) fn forget_what_is_in_flight(&self) {
        self.in_flight.release();
    }

    /// [`Self::step`] as a function that is called: for compiled code, which does by it each
    /// instruction it has no machine code for. The loop of a run with no compiler has the
    /// step as a part of itself.
    #[inline(never)]
    pub(crate) fn step_out_of_line(
        &mut self,
        stack_frames: &mut StackFrames,
        last_value: &mut Vec<i32>,
        span: &mut Option<EnteredSpan>,
    ) -> Result<()> {
        self.step(stack_frames, last_value, span).map(|_| ())
    }

    /// Does instructions, one at the least, until `found` gives something for the frame on
    /// top, or no frame is left: for the loop of a run with the compiler on, which interprets
    /// by it from one place where it can enter code to the next. Returns what `found` gave,
    /// and nothing when no frame is left. An error ends it as it ends a step.
    ///
    /// `found` is asked only after an instruction that can go elsewhere ([`Self::step`]):
    /// an instruction that only goes on to the next one costs here what it costs in the
    /// loop of a run with no compiler. With one call for each instruction it cost 42 machine
    /// instructions more, where it takes 65 in all.
    #[inline(never)]
    pub(crate) fn steps_until<T>(
        &mut self,
        stack_frames: &mut StackFrames,
        last_value: &mut Vec<i32>,
        span: &mut Option<EnteredSpan>,
        mut found: impl FnMut(&mut StackFrame) -> Option<T>,
    ) -> Result<Option<T>> {
        // The run of the steps is a value of this function, which nothing has the address
        // of, so that its count is in a register, as it is in the loop of a run with no
        // compiler. The count goes back to the run when the steps are done.
        let mut run = Run {
            in_flight: self.in_flight,
            poll_counter: self.poll_counter,
            tracing: self.tracing,
        };
        let done = loop {
            match run.step(stack_frames, last_value, span) {
                Ok(false) => {}
                Ok(true) => match stack_frames.last_mut().map(&mut found) {
                    Some(None) => {}
                    Some(found) => break Ok(found),
                    None => break Ok(None),
                },
                Err(error) => break Err(error),
            }
        };
        self.poll_counter = run.poll_counter;
        done
    }

    /// Does one instruction: the one the newest frame of `stack_frames` is at. Before it, what
    /// the last instruction left in flight is forgotten, the safepoint is polled if its count
    /// is up, and the frame notes where it is. After it, an error that is a Java exception is
    /// thrown at the instruction, for the frames of the segment to handle.
    ///
    /// `last_value` gets what the frame returns, if the instruction is a return: it is of use
    /// when the frame was the last one of the segment. `span` is where the span of the
    /// instruction is kept while it is done, if somebody traces: it is empty between two
    /// steps. It is kept out of the step: made and dropped in it, it would be looked at by
    /// every instruction to find that there is nothing to drop.
    ///
    /// Returns whether the instruction can have gone elsewhere than to the one after it: it
    /// is a branch, a switch, a call, a return or one of the others from `ifeq` on, or it
    /// threw. Only then another frame can be on top, or the same one at a way in to its
    /// compiled code.
    ///
    /// An error is returned if the instruction ends the run with one: an exception that no
    /// frame of the segment handles, or a failure of the VM itself.
    #[cfg_attr(optimized, inline(always))]
    pub(crate) fn step(
        &mut self,
        stack_frames: &mut StackFrames,
        last_value: &mut Vec<i32>,
        span: &mut Option<EnteredSpan>,
    ) -> Result<bool> {
        self.in_flight.release();
        if self.poll_is_due() {
            Self::poll(stack_frames)?;
        }
        // Stamp the instruction's start pc so that, if this opcode raises an implicit
        // NullPointerException, the throwable's backtrace records the faulting bytecode index
        // (JEP 358) even though the handler advances `pc` while reading operands.
        //
        // And forget the call site the frame may have saved: a frame that dispatches an
        // instruction has no call of its own in flight, whatever ended the last one (a return,
        // a handler entered here, a native that came back, an `invokedynamic` resolved on the
        // side). Left behind, that site would locate an exception this instruction raises
        // itself at the earlier call, and so at the wrong handler and line.
        //
        // Nothing here is made for an instruction that it may not need: this runs for every
        // one of them. The error is made only if there is no frame, and the span, with the
        // class and the line it is given, only if somebody traces at its level.
        let code = {
            let frame = stack_frames
                .last_mut()
                .ok_or_else(|| Error::new_execution("Error getting stack frame"))?;
            let pc = frame.pc();
            frame.set_bci(pc);
            frame.reset_ex_pc();
            if self.tracing {
                *span = Some(
                    span!(
                        Level::TRACE,
                        "",
                        "{}:{}",
                        frame.current_class_name(),
                        StackFramesUtil::extract_line_number(frame.line_numbers(), pc)
                    )
                    .entered(),
                );
            }
            frame.get_bytecode_byte()
        };

        // The handlers of all families but two are part of this function, and so of the loop
        // that calls it, down to what they read and write of the frame: each is forced inline,
        // as is what it calls. A simple instruction is a few loads and stores, and took four
        // calls to get to them. The references and the extended instructions stay where they
        // are: they do much more than a call costs. What a handler does when it fails is out of
        // line, and cold.
        //
        // In a build that is not optimized the handlers are not made part of the loop: there
        // every local of every handler would have a place of its own in the frame of the loop,
        // which is on the OS stack once for every run nested in another, and a frame of 140 KB
        // left a reflective recursion no fifty levels of an 8 MB stack.
        let outcome = match code {
            0u8..=20u8 => ops_constant_processor::process(code, stack_frames),
            21u8..=53u8 => ops_load_processor::process(code, stack_frames),
            54u8..=86u8 => ops_store_processor::process(code, stack_frames),
            87u8..=95u8 => ops_stack_processor::process(code, stack_frames),
            96u8..=132u8 => ops_math_processor::process(code, stack_frames),
            133u8..=147u8 => ops_conversion_processor::process(code, stack_frames),
            148u8..=166u8 => ops_comparison_processor::process(code, stack_frames),
            167u8..=177u8 => {
                ops_control_processor::process(code, stack_frames).map(|value| *last_value = value)
            }
            178u8..=195u8 => ops_reference_processor::process(code, stack_frames),
            196u8..=201u8 => ops_extended_processor::process(code, stack_frames),
            _ => unreachable!("{}", format! {"xxx = {}", code}),
        };
        // before `ifeq` are the instructions that go on to the next one, unless they throw
        let mut can_be_elsewhere = code >= IFEQ;
        if let Err(error) = outcome {
            Self::throw_at_the_instruction(error, stack_frames)?;
            can_be_elsewhere = true;
        }
        // the span is left with its instruction, before anything of the next one is done
        if self.tracing {
            drop(span.take());
        }
        Ok(can_be_elsewhere)
    }

    /// Counts an instruction, and tells whether the poll of the safepoint is due with it: at
    /// every [`SAFEPOINT_POLL_INTERVAL`]th one.
    #[cfg_attr(optimized, inline(always))]
    fn poll_is_due(&mut self) -> bool {
        self.poll_counter = self.poll_counter.wrapping_add(1);
        self.poll_counter % SAFEPOINT_POLL_INTERVAL == 0
    }

    /// The poll of a branch backward of compiled code, whose frame is at the instruction that
    /// the branch goes to. Compiled code calls for it when it found that the thread was asked
    /// to stop: then `counted` is not set, and the thread polls here. It also calls when it
    /// found the heap overfull, and at each of its branches backward with a collection at
    /// every poll (`-XX:+GCStressAtSafepoints`): then `counted` is set, the branch is counted
    /// as an instruction is, and the thread polls where the count says so. A loop of machine
    /// code then has a collection as often as a loop of the interpreter has, at the most.
    pub(crate) fn poll_of_compiled_code(
        &mut self,
        stack_frames: &mut StackFrames,
        counted: bool,
    ) -> Result<()> {
        if counted && !self.poll_is_due() {
            return Ok(());
        }
        Self::poll(stack_frames)
    }

    /// A call for compiled code, by the constant `called`, of the method that `call` tells:
    /// what [`Self::step`] does for the instruction, but for the look for the constant, which
    /// the code has from when it was compiled, and for the look for the method. The
    /// instruction is at `pc`, where the frame on top is, and the one after it at `next_pc`.
    ///
    /// The frame is left as the handler leaves it before the call: past the instruction, with
    /// the place of the call noted. The call is then made by what the handler makes it by
    /// (`invoker::invoke_from_the_stack`). What it fails with is thrown at the
    /// instruction, as the step throws it: a call that the stack has no room for gets its
    /// `StackOverflowError` here. The call is counted for the poll of the safepoint as an
    /// instruction is.
    pub(crate) fn call_of_compiled_code(
        &mut self,
        stack_frames: &mut StackFrames,
        (pc, next_pc): (usize, usize),
        called: &MethodRef,
        call: CallOfCode<'_>,
    ) -> Result<()> {
        self.in_flight.release();
        if self.poll_is_due() {
            Self::poll(stack_frames)?;
        }
        let frame = last_frame_mut(stack_frames)?;
        frame.set_bci(pc);
        frame.store_ex_pc();
        frame.set_pc(next_pc);
        // the method, the chunks of the call, and the class that the handler names for it
        let found = match call {
            CallOfCode::Static => called.of_static().map(|target| {
                (
                    target.method(),
                    target.argument_chunks(),
                    called.class_name(),
                )
            }),
            CallOfCode::Special => called.of_special().map(|target| {
                let method = target.method();
                (method, target.argument_chunks() + 1, method.class_name())
            }),
            CallOfCode::OnAnObject(method) => {
                Some((method, called.argument_chunks() + 1, method.class_name()))
            }
        };
        // an `invokespecial` of a method that is no constructor asks whether it is on null
        let can_be_on_null = matches!(call, CallOfCode::Special)
            && called
                .of_special()
                .is_some_and(|target| !target.is_a_constructor());
        let made = match found {
            // on null it throws, as its handler has it: no method runs
            Some((_, chunks, _)) if can_be_on_null && is_called_on_null(stack_frames, chunks) => {
                return throw_null_pointer_exception(stack_frames);
            }
            Some((method, chunks, class_name)) => {
                invoke_from_the_stack(stack_frames, called, method, chunks, class_name)
            }
            // the code is made only for a constant that keeps its method
            None => Err(Error::new_execution(
                "compiled code calls by a constant that keeps no method",
            )),
        };
        if let Err(error) = made {
            Self::throw_at_the_instruction(error, stack_frames)?;
        }
        Ok(())
    }

    /// A return for compiled code: what [`Self::step`] does for the return instruction
    /// `opcode` at `pc`, where the frame on top is, but for the reading of the instruction and
    /// the look for its handler among all, as the code knows the instruction from when it
    /// was compiled.
    ///
    /// The return is counted for the poll of the safepoint as an instruction is, and is made
    /// by the handler of the returns, with all that it does: the value goes to the frame of
    /// the caller, or to `last_value` for the first frame of a run, the monitor of a
    /// `synchronized` method is released, and an object with a finalizer is noted where the
    /// constructor of `Object` returns. What it fails with is thrown at the instruction.
    pub(crate) fn return_of_compiled_code(
        &mut self,
        stack_frames: &mut StackFrames,
        last_value: &mut Vec<i32>,
        pc: usize,
        opcode: u8,
    ) -> Result<()> {
        self.in_flight.release();
        if self.poll_is_due() {
            Self::poll(stack_frames)?;
        }
        let frame = last_frame_mut(stack_frames)?;
        frame.set_bci(pc);
        frame.reset_ex_pc();
        match ops_control_processor::process(opcode, stack_frames) {
            Ok(value) => *last_value = value,
            Err(error) => Self::throw_at_the_instruction(error, stack_frames)?,
        }
        Ok(())
    }

    /// The poll between two instructions: stops the thread here if it was asked to stop, and
    /// collects if that is due. It is done seldom, so it finds the safepoint of the thread by
    /// itself each time.
    #[cold]
    fn poll(stack_frames: &mut StackFrames) -> Result<()> {
        // The frame is at its next instruction from here on, and no longer at the one it has
        // done: its roots are listed by where it is, and the last instruction may be the one
        // that stored to a local.
        if let Some(frame) = stack_frames.last_mut() {
            frame.set_bci(frame.pc());
        }
        #[cfg(test)]
        POLLS_DONE.with(|done| done.set(done.get() + 1));
        JavaThread::safepoint().poll();
        // between two instructions every reference of the thread is in a frame or a temporary
        // root scope, which makes this a place to collect at
        gc::poll()?;
        if !HEAP.is_overfull() {
            JavaThread::safepoint().let_code_call();
        }
        Ok(())
    }

    /// What is done with the error of an instruction. A Java exception that no frame of a
    /// nested segment handled comes back as an error: out of the class initialization an
    /// instruction triggered, out of the Java code a native or an `invokedynamic` bootstrap
    /// called, and so on. It is thrown here, at the instruction that caused it, so that this
    /// segment's frames get their turn at handling it; past the last of them, it goes on to the
    /// segment below the same way. An empty stack means this segment has just unwound for it
    /// itself. Anything but a Java exception is the VM's own failure and ends the run.
    ///
    /// A call this segment had no stack left for comes back the same way, and so does an
    /// allocation the heap had no room for. Their errors are raised only here, where no borrow
    /// of the frames is left to the code that raising them runs.
    #[cold]
    fn throw_at_the_instruction(error: Error, stack_frames: &mut StackFrames) -> Result<()> {
        let error = if error.is_stack_overflow() {
            thread_stack::stack_overflow_error()
        } else if let Some(message) = error.out_of_memory_message() {
            gc::out_of_memory_error(message)
        } else {
            error
        };
        let Some(throwable_ref) = error.throwable_ref() else {
            return Err(error);
        };
        if stack_frames.is_empty() {
            return Err(error);
        }
        throw_exception_with_ref(throwable_ref, stack_frames)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::heap::heap::HEAP;
    use crate::vm::heap::java_instance::JavaInstance;
    use crate::vm::heap::layout::testing::layout;
    use crate::vm::stack::slot::Slot;
    use crate::vm::stack::stack_frame::{ExceptionTable, FrameMethod};
    use jclassmodel::exception_table::ExceptionTableRecord;
    use jclassmodel::CatchType;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    #[test]
    fn should_make_the_handlers_part_of_the_loop_in_an_optimized_build_only() {
        // `build.rs` tells the build whether it is optimized, and the handlers are forced
        // inline by that. The profile of an optimized build is "release", and that of one that
        // is not is "debug": the two have to agree, or a release build runs a third slower, or
        // the frame of the loop is fifty times its size in a debug one.
        assert_eq!(cfg!(optimized), env!("JNI_TEST_LIB_PROFILE") == "release");
    }

    const ICONST_0: u8 = 0x03;
    const ICONST_1: u8 = 0x04;
    const ICONST_2: u8 = 0x05;
    const ICONST_3: u8 = 0x06;
    const ILOAD_0: u8 = 0x1a;
    const ALOAD_0: u8 = 0x2a;
    const ISTORE_0: u8 = 0x3b;
    const ASTORE_1: u8 = 0x4c;
    const POP: u8 = 0x57;
    const IADD: u8 = 0x60;
    const IINC: u8 = 0x84;
    const GOTO: u8 = 0xa7;
    const IRETURN: u8 = 0xac;
    const RETURN: u8 = 0xb1;
    const ATHROW: u8 = 0xbf;
    const NOP: u8 = 0x00;

    /// A frame of a method of the code `bytecode`, with two locals and two slots of operand
    /// stack, whose handlers are `handlers`.
    fn frame_of(bytecode: &[u8], handlers: Vec<ExceptionTableRecord>) -> StackFrame {
        let method = FrameMethod::new(
            Arc::new("test:()V".to_string()),
            Arc::new("Test".to_string()),
            2,
            2,
            Arc::new(bytecode.to_vec()),
            Arc::new(BTreeMap::new()),
            Arc::new(ExceptionTable::new(handlers)),
        );
        StackFrame::new(method.kept())
    }

    /// An object to throw: of a class that no table of classes has, which no handler asks for
    /// as long as it catches everything.
    fn thrown() -> i32 {
        let of_a_throwable = layout(990_001, 16, &[("java/lang/Object", &[])]);
        HEAP.create_instance(JavaInstance::new(of_a_throwable))
    }

    /// A handler for every exception that the instructions from `start_pc` to `end_pc` throw.
    fn handler(start_pc: u16, end_pc: u16, handler_pc: u16) -> ExceptionTableRecord {
        ExceptionTableRecord::new(start_pc, end_pc, handler_pc, CatchType::Any)
    }

    /// Does `count` steps of a run on `stack_frames`, and gives what the last frame returned.
    fn steps(stack_frames: &mut StackFrames, count: usize) -> Result<Vec<i32>> {
        let in_flight = JavaThread::in_flight();
        let mut last_value = vec![];
        let mut span = None;
        let mut run = Run::start(&in_flight)?;
        for _ in 0..count {
            run.step(stack_frames, &mut last_value, &mut span)?;
            // no span is left between two steps
            assert!(span.is_none());
        }
        Ok(last_value)
    }

    #[test]
    fn should_do_one_instruction_of_the_newest_frame_at_a_step() {
        let code = [
            ICONST_2, ICONST_3, IADD, ISTORE_0, IINC, 0, 10, ILOAD_0, IRETURN,
        ];
        let mut stack_frames = StackFrames::new(vec![frame_of(&code, Vec::new())]);

        // each step leaves the frame at the next instruction, with what the instruction did
        steps(&mut stack_frames, 2).unwrap();
        let frame = last_frame_mut(&mut stack_frames).unwrap();
        assert_eq!((frame.pc(), frame.bci()), (2, 1));
        steps(&mut stack_frames, 1).unwrap();
        let frame = last_frame_mut(&mut stack_frames).unwrap();
        assert_eq!((frame.pc(), frame.bci()), (3, 2));
        assert_eq!(frame.pop::<i32>(), 5);
        frame.push(5i32).unwrap();

        steps(&mut stack_frames, 2).unwrap();
        let frame = last_frame_mut(&mut stack_frames).unwrap();
        // an instruction of three bytes
        assert_eq!((frame.pc(), frame.bci()), (7, 4));
        assert_eq!(frame.get_local::<i32>(0), 15);

        // the last step returns: the frame is gone, and its value is for who started the run
        let returned = steps(&mut stack_frames, 2).unwrap();
        assert_eq!(returned, vec![15]);
        assert!(stack_frames.is_empty());
    }

    #[test]
    fn should_do_steps_until_something_is_found_for_the_frame_on_top() {
        //  0 iconst_2
        //  1 istore_0
        //  2 iinc 0 10
        //  5 goto 8                    can go elsewhere: the frame is looked at after it
        //  8 iload_0
        //  9 ifeq 12                   and after this one
        // 12 iload_0
        // 13 ireturn                   after this one no frame is left
        let code = [
            ICONST_2, ISTORE_0, IINC, 0, 10, GOTO, 0, 3, ILOAD_0, IFEQ, 0, 3, ILOAD_0, IRETURN,
        ];
        let mut stack_frames = StackFrames::new(vec![frame_of(&code, Vec::new())]);
        let in_flight = JavaThread::in_flight();
        let (mut last_value, mut span) = (vec![], None);
        let mut run = Run::start(&in_flight).unwrap();

        // The steps go on over the instructions that only lead to the next one, and over the
        // first place where the frame is looked at, where nothing is found for it.
        let mut looked_at = Vec::new();
        let found = run
            .steps_until(&mut stack_frames, &mut last_value, &mut span, |frame| {
                looked_at.push(frame.pc());
                (frame.pc() == 12).then_some("found")
            })
            .unwrap();
        assert_eq!(found, Some("found"));
        assert_eq!(looked_at, [8, 12]);
        let frame = last_frame_mut(&mut stack_frames).unwrap();
        assert_eq!((frame.pc(), frame.get_local::<i32>(0)), (12, 12));
        // each instruction was counted for the poll, in the run that goes on after the steps
        assert_eq!(run.poll_counter, 6);
        assert!(span.is_none());

        // With nothing found, the steps go on until no frame is left: what the last frame
        // returned is there, and no frame was there to look at after its return.
        let found = run
            .steps_until(&mut stack_frames, &mut last_value, &mut span, |frame| {
                looked_at.push(frame.pc());
                None::<&str>
            })
            .unwrap();
        assert_eq!(found, None);
        assert_eq!(looked_at, [8, 12]);
        assert!(stack_frames.is_empty());
        assert_eq!(last_value, vec![12]);
        assert_eq!(run.poll_counter, 8);
    }

    #[test]
    fn should_do_one_instruction_at_the_least_before_it_looks_at_the_frame() {
        //  0 goto 3
        //  3 iconst_1
        //  4 ireturn
        let code = [GOTO, 0, 3, ICONST_1, IRETURN];
        let mut stack_frames = StackFrames::new(vec![frame_of(&code, Vec::new())]);
        let in_flight = JavaThread::in_flight();
        let (mut last_value, mut span) = (vec![], None);
        let mut run = Run::start(&in_flight).unwrap();

        // something would be found for the frame as it is: the branch is done first
        let found = run
            .steps_until(&mut stack_frames, &mut last_value, &mut span, |frame| {
                Some(frame.pc())
            })
            .unwrap();
        assert_eq!(found, Some(3));
        assert_eq!(run.poll_counter, 1);
    }

    #[test]
    fn should_end_the_steps_with_the_error_of_an_instruction_that_no_frame_handles() {
        let code = [ICONST_1, POP, ALOAD_0, ATHROW];
        let mut frame = frame_of(&code, Vec::new());
        frame.set_local(0, Slot::Ref(thrown()));
        let mut stack_frames = StackFrames::new(vec![frame]);
        let in_flight = JavaThread::in_flight();
        let (mut last_value, mut span) = (vec![], None);
        let mut run = Run::start(&in_flight).unwrap();

        let ended = run.steps_until(&mut stack_frames, &mut last_value, &mut span, |_| {
            Some("never looked at")
        });
        assert!(ended.is_err());
        // the count of the instructions that were done is kept all the same
        assert_eq!(run.poll_counter, 4);
    }

    #[test]
    fn should_tell_after_a_step_whether_the_instruction_can_have_gone_elsewhere() {
        //  0 iconst_0
        //  1 ifeq 4                    a branch, taken or not
        //  4 aload_0
        //  5 athrow                    → 9, the handler
        //  9 astore_1
        // 10 return
        let code = [
            ICONST_0, IFEQ, 0, 3, ALOAD_0, ATHROW, NOP, NOP, NOP, ASTORE_1, RETURN,
        ];
        let mut frame = frame_of(&code, vec![handler(4, 6, 9)]);
        frame.set_local(0, Slot::Ref(thrown()));
        let mut stack_frames = StackFrames::new(vec![frame]);
        let in_flight = JavaThread::in_flight();
        let (mut last_value, mut span) = (vec![], None);
        let mut run = Run::start(&in_flight).unwrap();
        let mut step = || {
            run.step(&mut stack_frames, &mut last_value, &mut span)
                .unwrap()
        };

        // a constant, a branch, a load, a throw that the frame catches, a store, a return
        let told: Vec<bool> = (0..6).map(|_| step()).collect();
        assert_eq!(told, [false, true, false, true, false, true]);
    }

    #[test]
    fn should_tell_a_step_that_there_is_no_frame_for() {
        let mut stack_frames = StackFrames::new(Vec::new());
        assert!(steps(&mut stack_frames, 1).is_err());
    }

    #[test]
    fn should_leave_the_frame_at_its_handler_when_an_instruction_throws() {
        let code = [ALOAD_0, ATHROW, NOP, NOP, NOP, ASTORE_1, RETURN];
        let mut frame = frame_of(&code, vec![handler(0, 2, 5)]);
        let thrown = thrown();
        frame.set_local(0, Slot::Ref(thrown));
        let mut stack_frames = StackFrames::new(vec![frame]);

        steps(&mut stack_frames, 2).unwrap();
        let frame = last_frame_mut(&mut stack_frames).unwrap();
        // at the handler, with the exception alone on the operand stack
        assert_eq!(frame.pc(), 5);
        assert_eq!(frame.pop::<Slot>(), Slot::Ref(thrown));
        frame.push(Slot::Ref(thrown)).unwrap();

        // the handler goes on from there
        steps(&mut stack_frames, 1).unwrap();
        let frame = last_frame_mut(&mut stack_frames).unwrap();
        assert_eq!(frame.pc(), 6);
        assert_eq!(frame.get_local::<Slot>(1), Slot::Ref(thrown));
    }

    #[test]
    fn should_leave_a_frame_that_has_no_handler_for_the_one_that_called() {
        // the frame that called is at the instruction after its call, with a handler for it
        let mut caller = frame_of(
            &[NOP, NOP, NOP, NOP, NOP, NOP, NOP, RETURN],
            vec![handler(0, 6, 7)],
        );
        caller.set_pc(3);
        let mut callee = frame_of(&[ALOAD_0, ATHROW], Vec::new());
        let thrown = thrown();
        callee.set_local(0, Slot::Ref(thrown));
        let mut stack_frames = StackFrames::new(vec![caller, callee]);

        steps(&mut stack_frames, 2).unwrap();
        assert_eq!(stack_frames.iter().count(), 1);
        let frame = last_frame_mut(&mut stack_frames).unwrap();
        assert_eq!(frame.pc(), 7);
        assert_eq!(frame.pop::<Slot>(), Slot::Ref(thrown));
    }

    #[test]
    fn should_end_the_run_with_an_exception_that_no_frame_handles() {
        // a handler, but for other instructions than the one that throws
        let mut frame = frame_of(&[NOP, ALOAD_0, ATHROW, RETURN], vec![handler(0, 1, 3)]);
        let thrown = thrown();
        frame.set_local(0, Slot::Ref(thrown));
        let mut stack_frames = StackFrames::new(vec![frame]);

        let error = steps(&mut stack_frames, 3).unwrap_err();
        assert_eq!(error.throwable_ref(), Some(thrown));
        assert!(stack_frames.is_empty());
    }

    #[test]
    fn should_throw_the_error_of_an_instruction_at_the_instruction() {
        let thrown = thrown();
        let mut stack_frames =
            StackFrames::new(vec![frame_of(&[NOP, NOP, RETURN], vec![handler(0, 2, 2)])]);
        // an exception that a run inside this one ended with: the frame is at its handler
        let exception = Error::uncaught_exception(thrown);
        Run::throw_at_the_instruction(exception, &mut stack_frames).unwrap();
        let frame = last_frame_mut(&mut stack_frames).unwrap();
        assert_eq!(frame.pc(), 2);
        assert_eq!(frame.pop::<Slot>(), Slot::Ref(thrown));

        // a failure of the VM itself is no exception: it ends the run, and no frame is left
        let failure = Error::new_execution("a failure of the VM");
        let ended = Run::throw_at_the_instruction(failure, &mut stack_frames);
        assert!(ended.unwrap_err().throwable_ref().is_none());
        assert_eq!(stack_frames.iter().count(), 1);

        // with no frame left, an exception goes on to whoever started the run
        let mut no_frames = StackFrames::new(Vec::new());
        let exception = Error::uncaught_exception(thrown);
        let ended = Run::throw_at_the_instruction(exception, &mut no_frames);
        assert_eq!(ended.unwrap_err().throwable_ref(), Some(thrown));
    }

    #[test]
    fn should_poll_when_the_count_of_instructions_is_up() {
        let in_flight = JavaThread::in_flight();
        let mut run = Run::start(&in_flight).unwrap();
        let interval = SAFEPOINT_POLL_INTERVAL as usize;
        let due: Vec<usize> = (1..=3 * interval).filter(|_| run.poll_is_due()).collect();
        assert_eq!(due, [interval, 2 * interval, 3 * interval]);

        // the count goes on past the largest number it holds
        run.poll_counter = u32::MAX - 1;
        assert!(!run.poll_is_due());
        assert!(run.poll_is_due());
        assert!(!run.poll_is_due());
    }

    #[test]
    fn should_poll_for_compiled_code_at_once_or_where_the_count_says() {
        // a frame whose instruction at 2 is done, and which is at 3: a poll notes that
        let frame = || {
            let mut frame = frame_of(&[NOP, NOP, NOP, NOP, RETURN], Vec::new());
            frame.set_bci(2);
            frame.set_pc(3);
            frame
        };
        let noted = |stack_frames: &mut StackFrames| last_frame_mut(stack_frames).unwrap().bci();
        let in_flight = JavaThread::in_flight();
        let mut run = Run::start(&in_flight).unwrap();

        // a call that is not counted polls at once: the thread was asked to stop
        let mut stack_frames = StackFrames::new(vec![frame()]);
        run.poll_of_compiled_code(&mut stack_frames, false).unwrap();
        assert_eq!(noted(&mut stack_frames), 3);
        assert_eq!(run.poll_counter, 0);

        // A call that is counted, as for an overfull heap, is one instruction more to the
        // count, and the thread polls when the count is up: a loop of machine code polls as
        // often as a loop of the interpreter, at the most.
        let mut stack_frames = StackFrames::new(vec![frame()]);
        for call in 1..SAFEPOINT_POLL_INTERVAL {
            run.poll_of_compiled_code(&mut stack_frames, true).unwrap();
            assert_eq!(noted(&mut stack_frames), 2, "{call}");
        }
        run.poll_of_compiled_code(&mut stack_frames, true).unwrap();
        assert_eq!(noted(&mut stack_frames), 3);
        assert_eq!(run.poll_counter, SAFEPOINT_POLL_INTERVAL);
    }

    #[test]
    fn should_go_on_through_a_poll() {
        // a loop of one instruction, done more often than the poll is far away
        let mut stack_frames = StackFrames::new(vec![frame_of(&[GOTO, 0, 0], Vec::new())]);
        steps(&mut stack_frames, 3 * SAFEPOINT_POLL_INTERVAL as usize + 5).unwrap();
        let frame = last_frame_mut(&mut stack_frames).unwrap();
        assert_eq!((frame.pc(), frame.bci()), (0, 0));
    }

    #[test]
    fn should_note_at_a_poll_where_the_frame_goes_on() {
        let mut frame = frame_of(&[NOP, NOP, NOP, NOP, RETURN], Vec::new());
        // the instruction at 2 is done, and the frame is at 3
        frame.set_bci(2);
        frame.set_pc(3);
        let mut stack_frames = StackFrames::new(vec![frame]);

        Run::poll(&mut stack_frames).unwrap();
        let frame = last_frame_mut(&mut stack_frames).unwrap();
        assert_eq!((frame.pc(), frame.bci()), (3, 3));

        // with no frame there is nothing to note, and the poll is done all the same
        Run::poll(&mut StackFrames::new(Vec::new())).unwrap();
    }
}
