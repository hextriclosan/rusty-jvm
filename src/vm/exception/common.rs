use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::common::last_frame_mut;
use crate::vm::execution_engine::executor::Executor;
use crate::vm::heap::heap::HEAP;
use crate::vm::method_area::instance_checker::InstanceChecker;
use crate::vm::stack::slot::Slot;
use crate::vm::stack::stack_frame::{StackFrame, StackFrames};
use crate::vm::stack::stack_value::StackValueKind;
use tracing::trace;

pub fn construct_exception_and_throw(
    exception_class_name: &str,
    constructor_signature: &str,
    args: &[StackValueKind],
    stack_frames: &mut StackFrames,
) -> Result<()> {
    let exception_instance_ref = Executor::invoke_args_constructor(
        exception_class_name,
        constructor_signature,
        args,
        Some(&format!(
            "construction of {exception_class_name}:{constructor_signature}({args:?}) instance"
        )),
    )?;

    let found_exception_handler = throw_exception_with_ref(exception_instance_ref, stack_frames)?;

    trace!("<THROWING> -> exception_class_name={exception_class_name}, found_exception_handler={found_exception_handler}");
    Ok(())
}

/// Throws the exception `throwable_ref` on the stack of `stack_frames`: leaves each frame that
/// has no handler for it, and puts the first frame that has one at its handler, whose pc is
/// returned. An error of an uncaught exception if no frame of the segment has one.
pub fn throw_exception_with_ref(
    throwable_ref: i32,
    stack_frames: &mut StackFrames,
) -> Result<u16> {
    trace!("<THROWING> -> about to throw: throwable_ref={throwable_ref}");
    let found_exception_handler = unwind_stack(throwable_ref, stack_frames)?;

    enter_handler(
        last_frame_mut(stack_frames)?,
        found_exception_handler,
        throwable_ref,
    )?;

    Ok(found_exception_handler)
}

/// Positions a frame at its exception handler: pc at the handler, operand stack discarded and
/// replaced by the throwable alone, per JVMS §2.10.
///
/// The frame's saved call-site pc is forgotten as well. It located this exception when it came out
/// of a callee, but the handler runs the frame's own code, so an exception that code raises before
/// the next call (a division by zero, an array index out of bounds, ...) must be located at its own
/// pc, not at the call whose exception has already been handled.
///
/// The throwable is pushed as a reference. It has to be: `clear_stack` has just discarded
/// everything else, so for as long as the handler runs this slot is the frame's only operand-stack
/// root, and an untagged one would hide the in-flight exception — and everything it references,
/// including its backtrace — from a root scan.
///
/// The pc of a handler is a number of 16 bits without a sign: a method has up to 65,535 bytes of
/// code, and a handler can be anywhere in it.
fn enter_handler(stack_frame: &mut StackFrame, handler_pc: u16, throwable_ref: i32) -> Result<()> {
    stack_frame.set_pc(usize::from(handler_pc));
    stack_frame.reset_ex_pc();
    stack_frame.clear_stack(); // according to JVM spec
                               // a handler is a way in to the compiled code of its method
    stack_frame.note_way_in();
    stack_frame.push(Slot::Ref(throwable_ref))
}

/// Leaves the frames of `stack_frames` that have no handler for the exception `throwable_ref`,
/// and gives the pc of the handler of the first frame that has one.
///
/// A handler is for an exception by the class of the exception, which the object has at hand.
/// What an entry of an exception table catches is kept with the entry, so the name of the class
/// is read, and compared with the names of the classes that the entries catch, only the first
/// time an exception of the class comes by an entry.
fn unwind_stack(throwable_ref: i32, stack_frames: &mut StackFrames) -> Result<u16> {
    let of_exception = HEAP.class_key(throwable_ref).ok_or_else(|| {
        Error::new_execution(&format!(
            "no object with reference {throwable_ref} to throw"
        ))
    })?;
    let mut exception_name = None;
    let mut is_one_of = |catch_type: &str| -> Result<bool> {
        let exception_name = match &exception_name {
            Some(read) => read,
            None => exception_name.insert(HEAP.get_instance_name(throwable_ref)?),
        };
        InstanceChecker::checkcast(exception_name, catch_type)
    };

    while let Some(stack_frame) = stack_frames.last() {
        let pc = stack_frame.ex_pc() as u16;
        let handler = stack_frame.exception_table().find_exception_handler(
            of_exception,
            pc,
            &mut is_one_of,
        )?;
        match handler {
            Some(exception_handler) => return Ok(exception_handler),
            None => {
                stack_frames.propagate_exception();
            }
        }
    }

    Err(Error::uncaught_exception(throwable_ref))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HANDLER_PC: u16 = 7;
    const THROWABLE: i32 = 42;

    fn frame_at_handler() -> StackFrame {
        let mut stack_frame = StackFrame::for_test(0, 4);
        // Operands the throwing instruction left behind, one of them a reference.
        stack_frame.push(Slot::Ref(11)).unwrap();
        stack_frame.push(1i32).unwrap();
        enter_handler(&mut stack_frame, HANDLER_PC, THROWABLE).unwrap();
        stack_frame
    }

    /// A catch handler begins with the throwable as its only operand, and it must be visible as a
    /// root for as long as the handler runs.
    #[test]
    fn should_leave_the_throwable_as_the_only_root() {
        assert_eq!(
            frame_at_handler().ref_slots().collect::<Vec<_>>(),
            vec![THROWABLE]
        );
    }

    #[test]
    fn should_hand_the_throwable_to_the_handler_as_a_reference() {
        assert_eq!(frame_at_handler().pop::<Slot>(), Slot::Ref(THROWABLE));
    }

    #[test]
    fn should_position_the_frame_at_the_handler() {
        assert_eq!(frame_at_handler().pc(), HANDLER_PC as usize);
    }

    /// A handler can be anywhere in the code of a method, which has up to 65,535 bytes.
    #[test]
    fn should_position_the_frame_at_a_handler_past_the_middle_of_the_code() {
        for handler_pc in [32_767, 32_768, 44_087, u16::MAX] {
            let mut stack_frame = StackFrame::for_test(0, 4);
            enter_handler(&mut stack_frame, handler_pc, THROWABLE).unwrap();
            assert_eq!(stack_frame.pc(), usize::from(handler_pc));
        }
    }

    /// A call site saved for the exception this handler catches must not locate the next
    /// exception the handler's own code raises.
    #[test]
    fn should_forget_the_caught_call_site() {
        let mut stack_frame = StackFrame::for_test(0, 4);
        stack_frame.set_pc(3);
        stack_frame.store_ex_pc();
        enter_handler(&mut stack_frame, HANDLER_PC, THROWABLE).unwrap();
        assert_eq!(stack_frame.ex_pc(), HANDLER_PC as usize);
    }
}
