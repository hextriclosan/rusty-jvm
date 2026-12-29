use crate::vm::error::{Error, Result};
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::{ArrayType, Element};
use crate::vm::method_area::known_field::KnownField;
use crate::vm::stack::stack_frame::FrameMethod;
use crate::vm::stack::stack_frames_util::{StackElement, StackFramesUtil};

/// How many frames a stack trace has at most: the newest ones. It is HotSpot's
/// `MaxJavaStackTraceDepth`.
const MAX_DEPTH: usize = 1024;

/// How many longs a backtrace has for each of its frames.
const LONGS_OF_A_FRAME: usize = 2;

/// What `fillInStackTrace` leaves for whoever asks for the elements of the stack trace.
static BACKTRACE: KnownField = KnownField::new("java/lang/Throwable", "backtrace");
/// How many frames the backtrace has.
static DEPTH: KnownField = KnownField::new("java/lang/Throwable", "depth");

/// `java.lang.Throwable.fillInStackTrace(I)Ljava/lang/Throwable;`
///
/// Leaves in the throwable where the current thread is: in `Throwable.backtrace` a
/// [backtrace](build_backtrace) of its frames, and in `Throwable.depth` how many they are.
/// Nothing of it is put into words here. The Java code of `Throwable` asks for that only when
/// somebody wants the stack trace
/// ([`init_stack_trace_elements`](super::stack_trace_element::init_stack_trace_elements)), and
/// most exceptions are caught and never asked.
pub(crate) fn fill_in_stack_trace(throwable_ref: i32, _dummy: i32) -> Result<i32> {
    let stack_elements = StackFramesUtil::collect_stack_trace(throwable_ref, MAX_DEPTH)?;
    let backtrace_ref = build_backtrace(&stack_elements)?;

    BACKTRACE.set_reference(throwable_ref, backtrace_ref)?;
    DEPTH.set_int(throwable_ref, stack_elements.len() as i32)?;

    Ok(throwable_ref)
}

/// The backtrace of the throwable `throwable_ref`: null if its stack trace was never filled
/// in.
pub(crate) fn backtrace_of(throwable_ref: i32) -> Result<i32> {
    BACKTRACE.reference(throwable_ref)
}

/// Makes the backtrace of `stack_elements`: the object that `Throwable.backtrace` refers to.
/// The class library hands it back to the VM and reads nothing of it itself, so what it is, is
/// the VM's own business. It is an array of longs, two for each frame:
///
///   - where the [`FrameMethod`] of the frame is, which is there for as long as the VM runs;
///   - the line number, and above it the bytecode index of the instruction (JEP 358).
///
/// It is one object, with no reference in it. Shared by `fillInStackTrace` and
/// `Thread.getStackTrace0` (which takes the stack of another thread at a safepoint), so both
/// come to a `StackTraceElement` the same way.
pub(crate) fn build_backtrace(stack_elements: &[StackElement]) -> Result<i32> {
    let longs = (stack_elements.len() * LONGS_OF_A_FRAME) as i32;
    let backtrace_ref = HEAP.create_array_of(ArrayType::of("[J"), longs);

    for (index, stack_element) in stack_elements.iter().enumerate() {
        let first = (index * LONGS_OF_A_FRAME) as i32;
        let method = std::ptr::from_ref(stack_element.method()) as usize as u64;
        let place =
            (u64::from(stack_element.bci()) << 16) | u64::from(stack_element.line_number());
        HEAP.set_array_element(backtrace_ref, first, method)?;
        HEAP.set_array_element(backtrace_ref, first + 1, place)?;
    }

    Ok(backtrace_ref)
}

/// How many frames the backtrace `backtrace_ref` has.
pub(crate) fn depth_of(backtrace_ref: i32) -> Result<i32> {
    Ok(HEAP.get_array_len(backtrace_ref)? / LONGS_OF_A_FRAME as i32)
}

/// The frame at `index` of the backtrace `backtrace_ref`, the newest being at zero.
pub(crate) fn frame_of(backtrace_ref: i32, index: i32) -> Result<StackElement> {
    let long_at = |at: i32| match HEAP.get_array_element(backtrace_ref, at)? {
        Some(Element::Wide(long)) => Ok(long as u64),
        _ => Err(Error::new_execution(&format!(
            "the backtrace {backtrace_ref} has no frame {index}"
        ))),
    };
    let first = index
        .checked_mul(LONGS_OF_A_FRAME as i32)
        .ok_or_else(|| Error::new_execution(&format!("no frame {index} in a backtrace")))?;
    let method = long_at(first)? as usize as *const FrameMethod;
    let place = long_at(first + 1)?;
    if method.is_null() {
        return Err(Error::new_execution(&format!(
            "the backtrace {backtrace_ref} has no method for its frame {index}"
        )));
    }

    // SAFETY: the address is that of a `FrameMethod` that `build_backtrace` wrote here. What a
    // frame has of its method is made once and never freed ([`FrameMethod::kept`]), so it is
    // there whenever the backtrace is read. Java code has no way to the array but to hand it
    // back to the VM: `Throwable.backtrace` is a field that the class library never reads.
    let method = unsafe { &*method };
    Ok(StackElement::new(
        method,
        place as u16,
        (place >> 16) as u16,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn method(class_name: &str, method_name: &str) -> &'static FrameMethod {
        FrameMethod::native(
            Arc::new(method_name.to_string()),
            Arc::new(class_name.to_string()),
        )
        .kept()
    }

    #[test]
    fn should_read_back_the_frames_a_backtrace_was_made_of() {
        let main = method("Main", "main:([Ljava/lang/String;)V");
        let area = method("Shape", "area:()D");
        let frames = [
            StackElement::new(area, 17, 3),
            // the largest line and index there are
            StackElement::new(main, u16::MAX, u16::MAX),
            StackElement::new(main, 0, 0),
            StackElement::new(area, 1, u16::MAX),
            StackElement::new(area, u16::MAX, 1),
        ];

        let backtrace_ref = build_backtrace(&frames).unwrap();
        assert_eq!(depth_of(backtrace_ref).unwrap(), 5);
        for (index, frame) in frames.iter().enumerate() {
            let read = frame_of(backtrace_ref, index as i32).unwrap();
            assert!(std::ptr::eq(read.method(), frame.method()), "frame {index}");
            assert_eq!(read.line_number(), frame.line_number(), "frame {index}");
            assert_eq!(read.bci(), frame.bci(), "frame {index}");
            assert!(read.is_native());
        }
        assert_eq!(
            frame_of(backtrace_ref, 1).unwrap().method().class_name(),
            "Main"
        );
    }

    #[test]
    fn should_tell_a_frame_that_a_backtrace_has_not() {
        let main = method("Main", "main:([Ljava/lang/String;)V");
        let backtrace_ref = build_backtrace(&[StackElement::new(main, 5, 2)]).unwrap();
        assert!(frame_of(backtrace_ref, 0).is_ok());
        for index in [1, 2, -1, i32::MAX, i32::MIN] {
            assert!(frame_of(backtrace_ref, index).is_err(), "frame {index}");
        }

        // a backtrace of no frames is an array of no longs
        let empty = build_backtrace(&[]).unwrap();
        assert_eq!(depth_of(empty).unwrap(), 0);
        assert!(frame_of(empty, 0).is_err());

        // an array of longs that no backtrace was written to has no method in it
        let zeroed = HEAP.create_array_of(ArrayType::of("[J"), 2);
        assert!(frame_of(zeroed, 0).is_err());
    }
}
