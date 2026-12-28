use crate::vm::error::{Error, Result};
use crate::vm::exception::common::throw_exception_with_ref;
use crate::vm::execution_engine::common::last_frame_mut;
use crate::vm::execution_engine::invoker::enter_method_monitor;
use crate::vm::execution_engine::thread_stack;
use crate::vm::execution_engine::{
    ops_comparison_processor, ops_constant_processor, ops_control_processor,
    ops_conversion_processor, ops_extended_processor, ops_load_processor, ops_math_processor,
    ops_reference_processor, ops_stack_processor, ops_store_processor,
};
use crate::vm::gc;
use crate::vm::helper::is_reference;
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::safepoint;
use crate::vm::stack::stack_frame::{StackFrame, StackFrames};
use crate::vm::stack::stack_frames_util::StackFramesUtil;
use std::fmt;
use tracing::{span, trace, Level};

/// How often (in bytecodes) the interpreter polls its safepoint. A power of two so the modulo is a
/// cheap mask; small enough that a dump request is serviced within microseconds.
const SAFEPOINT_POLL_INTERVAL: u32 = 4096;

pub(crate) struct Engine {}

impl Engine {
    /// Runs `java_method` from `initial_stack_frame`, which holds its arguments, in a new segment
    /// of the current thread's stack, on top of the segments of the runs this one is nested in.
    ///
    /// `reason` tells the log why the VM runs the method. It is put into words only when the
    /// log takes it: a run that nobody traces makes no string of it.
    pub(crate) fn execute(
        java_method: &JavaMethod,
        initial_stack_frame: StackFrame,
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
        let mut stack_frames = StackFrames::new_segment();
        if stack_frames.new_frame(initial_stack_frame).is_err() {
            return Err(thread_stack::stack_overflow_error());
        }
        // Register this segment on the thread's stack chain for the whole interpreter loop so
        // stack-walking natives can traverse it (and older segments) without a parameter. The
        // guard pops it on return/unwind, keeping the chain correct across native re-entries.
        let _stack_frames_guard = JavaThread::register_stack_frames(&mut stack_frames);

        let result = last_frame_mut(&mut stack_frames)
            .and_then(|frame| enter_method_monitor(frame, java_method))
            .and_then(|()| Self::interpret(&mut stack_frames));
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
    /// Java exception no frame of the segment handles among them, ends it.
    fn interpret(stack_frames: &mut StackFrames) -> Result<Vec<i32>> {
        // Grabbed once per invocation, not per instruction. The safepoint is polled only every
        // `SAFEPOINT_POLL_INTERVAL` bytecodes (a cheap local-counter test each iteration); that
        // bounds time-to-safepoint to a few microseconds while keeping the hot loop's overhead to a
        // register increment, not an atomic load, on every instruction.
        let safepoint = JavaThread::safepoint();
        debug_assert!(
            !safepoint::is_safe(),
            "a thread that is safe runs Java, which only a running one may"
        );
        let mut poll_counter: u32 = 0;
        let mut last_value = vec![];
        // Whether somebody traces the instructions: asked once for the run, as the answer is
        // settled when the VM starts. The span of an instruction is made only then, and is kept
        // out here: made and dropped in the loop, it would be looked at by every instruction to
        // find that there is nothing to drop.
        let tracing = tracing::enabled!(Level::TRACE);
        let mut span = None;
        // What VM code makes while it handles an instruction is held for it until the instruction
        // is done: from the next one on, whatever is still needed is in a frame.
        let in_flight = JavaThread::in_flight();
        // A run that VM code started may block before it ever gets to a poll, on a monitor or in
        // a read, and another thread may collect meanwhile. Under stress every run therefore
        // starts with a collection, so that whatever its caller holds without rooting it is lost
        // on the spot, not once a thread happens to collect at the wrong moment.
        if gc::stress() {
            gc::collect(gc::Cause::Stress)?;
        }
        while !stack_frames.is_empty() {
            in_flight.release();
            poll_counter = poll_counter.wrapping_add(1);
            if poll_counter % SAFEPOINT_POLL_INTERVAL == 0 {
                // The frame is at its next instruction from here on, and no longer at the one
                // it has done: its roots are listed by where it is, and the last instruction
                // may be the one that stored to a local.
                if let Some(frame) = stack_frames.last_mut() {
                    frame.set_bci(frame.pc());
                }
                safepoint.poll();
                // between two instructions every reference of the thread is in a frame or a
                // temporary root scope, which makes this a place to collect at
                gc::poll()?;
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
                if tracing {
                    span = Some(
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

            // The handlers of all families but two are part of this loop, down to what they
            // read and write of the frame: each is forced inline, as is what it calls. A simple
            // instruction is a few loads and stores, and took four calls to get to them. The
            // references and the extended instructions stay where they are: they do much more
            // than a call costs. What a handler does when it fails is out of line, and cold.
            //
            // In a build that is not optimized the handlers are not made part of the loop: there
            // every local of every handler would have a place of its own in the frame of this
            // function, which is on the OS stack once for every run nested in another, and a
            // frame of 140 KB left a reflective recursion no fifty levels of an 8 MB stack.
            let outcome = match code {
                0u8..=20u8 => ops_constant_processor::process(code, stack_frames),
                21u8..=53u8 => ops_load_processor::process(code, stack_frames),
                54u8..=86u8 => ops_store_processor::process(code, stack_frames),
                87u8..=95u8 => ops_stack_processor::process(code, stack_frames),
                96u8..=132u8 => ops_math_processor::process(code, stack_frames),
                133u8..=147u8 => ops_conversion_processor::process(code, stack_frames),
                148u8..=166u8 => ops_comparison_processor::process(code, stack_frames),
                167u8..=177u8 => ops_control_processor::process(code, stack_frames)
                    .map(|value| last_value = value),
                178u8..=195u8 => ops_reference_processor::process(code, stack_frames),
                196u8..=201u8 => ops_extended_processor::process(code, stack_frames),
                _ => unreachable!("{}", format! {"xxx = {}", code}),
            };
            if let Err(error) = outcome {
                // A Java exception that no frame of a nested segment handled comes back as an
                // error: out of the class initialization an instruction triggered, out of the Java
                // code a native or an `invokedynamic` bootstrap called, and so on. It is thrown
                // here, at the instruction that caused it, so that this segment's frames get their
                // turn at handling it; past the last of them, it goes on to the segment below the
                // same way. An empty stack means this segment has just unwound for it itself.
                // Anything but a Java exception is the VM's own failure and ends the run.
                //
                // A call this segment had no stack left for comes back the same way, and so does
                // an allocation the heap had no room for. Their errors are raised only here, where
                // no borrow of the frames is left to the code that raising them runs.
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
            }
            // the span is left with its instruction, before anything of the next one is done
            if tracing {
                drop(span.take());
            }
        }

        in_flight.release();
        Ok(last_value)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn should_make_the_handlers_part_of_the_loop_in_an_optimized_build_only() {
        // `build.rs` tells the build whether it is optimized, and the handlers are forced
        // inline by that. The profile of an optimized build is "release", and that of one that
        // is not is "debug": the two have to agree, or a release build runs a third slower, or
        // the frame of the loop is fifty times its size in a debug one.
        assert_eq!(cfg!(optimized), env!("JNI_TEST_LIB_PROFILE") == "release");
    }
}
