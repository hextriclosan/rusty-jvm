//! The just-in-time compiler, and the door to it: the functions here are the only ones of this
//! folder that the rest of the VM calls. `docs/jit.md` tells the design and the plan.
//!
//! Nothing is compiled yet. With `-Xjit` the VM counts the calls and the loop rounds of each
//! method, and a method whose count gets to the threshold is hot: `-Xlog:jit` names it.

mod log;
mod policy;

pub(crate) use policy::OfMethod;

use crate::vm::error::Result;
use crate::vm::stack::stack_frame::FrameMethod;

/// Reads the options of the compiler as the VM starts: `-Xjit`, `-Xint`, `-Xcomp` and
/// `-Xlog:jit` among `jvm_options`, those after `-X`, and `-XX:CompileThreshold` among
/// `advanced_jvm_options`, those after `-XX:`. Fails for a threshold that is no number, or
/// one that is out of range.
pub(crate) fn init(jvm_options: &[String], advanced_jvm_options: &[String]) -> Result<()> {
    policy::init(jvm_options, advanced_jvm_options)?;
    log::init(jvm_options);
    Ok(())
}

/// Counts a call of `method`: a frame of it starts. Without `-Xjit` it counts nothing, and
/// costs the test of one flag.
#[cfg_attr(optimized, inline(always))]
pub(crate) fn count_call(method: &FrameMethod) {
    if policy::on() {
        policy::count(method);
    }
}

/// Counts a round of a loop of `method`: a branch of it went backward. Without `-Xjit` it
/// counts nothing, and costs the test of one flag.
#[cfg_attr(optimized, inline(always))]
pub(crate) fn count_loop_round(method: &FrameMethod) {
    if policy::on() {
        policy::count(method);
    }
}

#[cfg(test)]
mod tests {
    use crate::vm::stack::stack_frame::{ExceptionTable, FrameMethod, StackFrame, StackFrames};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    fn method() -> &'static FrameMethod {
        FrameMethod::new(
            Arc::new("sum:(I)J".to_string()),
            Arc::new("samples/jit/Sum".to_string()),
            1,
            1,
            // `goto` back to itself by three bytes, after three bytes of nothing
            Arc::new(vec![0, 0, 0, 167, 0xff, 0xfd]),
            Arc::new(BTreeMap::new()),
            Arc::new(ExceptionTable::new(Vec::new())),
        )
        .kept()
    }

    #[test]
    fn should_count_nothing_without_the_option_that_turns_the_compiler_on() {
        // The unit tests run a VM that was started with no option, so the compiler is off: a
        // call and a loop round get to the door, and the door counts neither.
        let method = method();
        let mut stack_frames = StackFrames::new(Vec::new());
        for _ in 0..3 {
            stack_frames.new_frame(StackFrame::new(method)).unwrap();
        }
        let frame = stack_frames.last_mut().unwrap();
        frame.advance_pc(3);
        for _ in 0..5 {
            frame.advance_pc(-3);
            frame.advance_pc_wide(3);
            frame.advance_pc_wide(-3);
            frame.advance_pc(3);
        }

        assert_eq!(method.jit().counted(), 0);
    }
}
