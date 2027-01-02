use crate::vm::error::{Error, Result};
use crate::vm::exception::common::throw_exception_with_ref;
use crate::vm::execution_engine::common::{last_frame_mut, push_typed};
use crate::vm::helper::polymorphic_arg_slots;
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::method_refs::MethodRef;
use crate::vm::monitor;
use crate::vm::stack::stack_frame::{StackFrame, StackFrames};
use crate::vm::system_native::dispatcher::invoke::invoke as invoke_native;
use crate::vm::system_native::dispatcher::polymorphic::invoke_polymorphic;
use std::fmt::{Debug, Formatter};
use std::ops::Deref;
use tracing::trace;

/// Where a call's `full_signature` came from, and so whether its descriptor describes the types
/// this particular call actually uses.
///
/// It always does for an ordinary method, whose declared descriptor is its real one. It is only in
/// question for a `@PolymorphicSignature` intrinsic, where the declared descriptor is the
/// placeholder `(Object[])Object` and the real types live at the call site instead.
#[derive(Clone, Copy, Debug)]
pub(crate) enum SignatureOrigin<'a> {
    /// Read from the constant pool entry that made the call. For a polymorphic method this is the
    /// descriptor the call was written with, so it names the real argument and return types
    /// (JVMS §5.4.3.3).
    ///
    /// It comes as the constant itself, with what the constant keeps of that descriptor: which
    /// chunks of the arguments hold a reference, the receiver not counted
    /// ([`MethodRef::argument_references`]), and the types of the call
    /// ([`MethodRef::types_of_the_call`]).
    CallSite(&'a MethodRef),
    /// A resolved method's own declared signature, handed over by VM-side MethodHandle dispatch.
    /// For a polymorphic target that is the placeholder, which describes neither the real types nor
    /// the real widths — and cannot be told apart from a fitting descriptor by inspection, since a
    /// placeholder with a matching chunk count parses and counts just fine.
    ResolvedMethod,
}

/// The call of an `invoke` instruction, once its method is found: of `java_method`, with the
/// `chunks` chunks on top of the operand stack of the frame on top as its arguments, the
/// object that it is called on first, if it is called on one. `called` is the constant of the
/// instruction, and `class_name` the class that the instruction names for the call. The frame
/// is past the instruction.
///
/// A method with code gets a frame, and its arguments go from the operand stack into the
/// locals of that frame with no stop on the way (`StackFrames::new_frame_of_a_call`). A
/// native method gets them as [`invoke`] hands them on.
///
/// The handlers of the four instructions make their call by it, and so does the code of the
/// just-in-time compiler, which has the method at hand (`Run::call_of_compiled_code`).
pub(crate) fn invoke_from_the_stack(
    stack_frames: &mut StackFrames,
    called: &MethodRef,
    java_method: &JavaMethod,
    chunks: usize,
    class_name: &str,
) -> Result<()> {
    if java_method.is_native() {
        let method_args = arguments_off_the_stack(stack_frames, chunks)?;
        return invoke_native_method(
            stack_frames,
            called.signature(),
            SignatureOrigin::CallSite(called),
            &method_args,
            java_method,
            class_name,
        );
    }
    let method = java_method.frame_method_of_code()?;
    // which of the arguments are references is told by the method: the frame tags them so
    let references = java_method.arg_ref_chunks()?;
    if references.len() != chunks {
        return Err(Error::new_execution(&format!(
            "invoking {class_name}.{}: descriptor describes {} chunks but {chunks} were supplied",
            called.signature(),
            references.len(),
        )));
    }
    let frame = stack_frames.new_frame_of_a_call(method, references)?;
    enter_method_monitor(frame, java_method)
}

/// Whether a call with `chunks` chunks of arguments is made on null: the object that the
/// method is called on is the first of them, below the others on the operand stack of the
/// frame on top. Such a call throws a `NullPointerException` at the instruction, and no method
/// runs (JVMS §6.5): of `invokespecial` as much as of `invokevirtual`.
///
/// Each call by `invokespecial` asks: it is a part of who asks.
#[cfg_attr(optimized, inline(always))]
pub(crate) fn is_called_on_null(stack_frames: &StackFrames, chunks: usize) -> bool {
    let object = stack_frames
        .last()
        .and_then(|frame| frame.value_below_the_top(chunks));
    object == Some(0)
}

/// How many arguments a call has at most to keep them where they are taken, and off the heap.
const FEW_ARGUMENTS: usize = 8;

/// The arguments of a call as they were taken off the frame, the receiver first.
pub(crate) enum Arguments {
    Few([i32; FEW_ARGUMENTS], usize),
    Many(Vec<i32>),
}

impl Arguments {
    /// `first` and then `others`: the arguments of a method that takes one more than the call
    /// has, as the method of a form takes its handle and a constructor the new object.
    pub(crate) fn with(first: i32, others: &[i32]) -> Self {
        let number = 1 + others.len();
        let mut few = [0; FEW_ARGUMENTS];
        match few.get_mut(..number) {
            Some(arguments) => {
                arguments[0] = first;
                arguments[1..].copy_from_slice(others);
                Arguments::Few(few, number)
            }
            None => Arguments::Many([&[first], others].concat()),
        }
    }
}

impl Deref for Arguments {
    type Target = [i32];

    fn deref(&self) -> &[i32] {
        match self {
            Arguments::Few(few, number) => &few[..*number],
            Arguments::Many(many) => many,
        }
    }
}

impl Debug for Arguments {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        Debug::fmt(&**self, f)
    }
}

/// Takes the `arg_num` chunks on top of the operand stack of the frame on top off it, as the
/// arguments of a call, the lowest first: for a native method, and for a call site, which get
/// their arguments as numbers.
pub(crate) fn arguments_off_the_stack(
    stack_frames: &mut StackFrames,
    arg_num: usize,
) -> Result<Arguments> {
    let stack_frame = last_frame_mut(stack_frames)?;
    Ok(arguments_off_the_frame(stack_frame, arg_num))
}

/// [`arguments_off_the_stack`] of the frame `stack_frame`.
pub(crate) fn arguments_off_the_frame(stack_frame: &mut StackFrame, arg_num: usize) -> Arguments {
    let mut few = [0; FEW_ARGUMENTS];
    let mut many = Vec::new();
    let arguments = match few.get_mut(..arg_num) {
        Some(few) => few,
        None => {
            many.resize(arg_num, 0);
            &mut many[..]
        }
    };
    // the last of them is on top
    for argument in arguments.iter_mut().rev() {
        *argument = stack_frame.pop();
    }

    if arg_num <= FEW_ARGUMENTS {
        Arguments::Few(few, arg_num)
    } else {
        Arguments::Many(many)
    }
}

pub(crate) fn invoke(
    stack_frames: &mut StackFrames,
    full_signature: &str,
    signature_origin: SignatureOrigin<'_>,
    method_args: &[i32],
    java_method: &JavaMethod,
    class_name: &str,
) -> Result<()> {
    if java_method.is_native() {
        return invoke_native_method(
            stack_frames,
            full_signature,
            signature_origin,
            method_args,
            java_method,
            class_name,
        );
    }
    let method = java_method.frame_method_of_code()?;

    // Arguments were popped off the caller's operand stack as raw chunks, losing their tags on
    // the way. The method's cached mask restores them, exactly as it does for the native frame
    // above, as they are written into the locals.
    let ref_chunks = java_method.arg_ref_chunks()?;
    if ref_chunks.len() != method_args.len() {
        return Err(Error::new_execution(&format!(
            "invoking {class_name}.{full_signature}: descriptor describes {} chunks but {} \
             were supplied",
            ref_chunks.len(),
            method_args.len()
        )));
    }
    let frame = stack_frames.new_frame_of(method, method_args, ref_chunks)?;
    enter_method_monitor(frame, java_method)
}

/// [`invoke`] for a native method: the call of its function, or of the intrinsic that a method
/// of a polymorphic signature is, and what it returns onto the operand stack of the caller.
///
/// It is a function of its own, and no part of [`invoke`]. A call of a native method takes
/// thousands of machine instructions, and one call more is nothing to it. As a part of
/// `invoke`, it had that function save registers and take room on the machine stack for it
/// at each call of a method with a frame, which takes a few hundred.
#[inline(never)]
fn invoke_native_method(
    stack_frames: &mut StackFrames,
    full_signature: &str,
    signature_origin: SignatureOrigin<'_>,
    method_args: &[i32],
    java_method: &JavaMethod,
    class_name: &str,
) -> Result<()> {
    let is_polymorphic = java_method.is_polymorphic_signature();
    let is_static = java_method.is_static();

    // The name and the descriptor the call was written with are for a polymorphic method
    // alone: any other is called as what it is.
    let (method_name, call_site) = if is_polymorphic {
        // a call names a method of a polymorphic signature by the name that it is declared with
        let method_name = java_method.name();

        // Only a call-site descriptor describes a polymorphic call's real types; a resolved
        // method's own is the placeholder. Nothing distinguishes them by inspection, so
        // provenance has to be carried here rather than guessed at.
        match signature_origin {
            SignatureOrigin::CallSite(called) => (method_name, Some(called)),
            SignatureOrigin::ResolvedMethod => (method_name, None),
        }
    } else {
        ("", None)
    };

    let result = if is_polymorphic {
        // Polymorphic intrinsics (MethodHandle/VarHandle) manipulate the caller's top frame
        // directly, so they must remain on top of the current segment (no synthetic native
        // frame is pushed) and are dispatched by their normalized `class:method` key rather
        // than through the libffi-backed built-in native table.
        //
        // That rules out the synthetic frame an ordinary native gets, and leaves the arguments
        // — the receiving `MethodHandle`/`VarHandle` among them — in no frame at all: the
        // caller popped them, and the target's frame does not exist yet. The gap is not
        // instantaneous, since a direct handle runs class initialization and a bound handle
        // re-enters Java before installing that frame. A temporary root scope covers it without
        // disturbing which frame the wrappers see as the top one.
        let args = polymorphic_arg_slots(
            call_site.map(MethodRef::argument_references),
            !is_static,
            java_method.arg_ref_chunks()?,
            method_args,
        );
        let _temp_roots = JavaThread::hold_temp_roots(args);

        trace!(
            "<Calling polymorphic native method> -> {class_name}:{method_name} ({method_args:?})"
        );
        invoke_polymorphic(class_name, method_name, call_site, method_args).map(Chunks::Handed)
    } else {
        trace!("<Calling native method> -> {class_name}:{full_signature} ({method_args:?})");

        // Push a synthetic frame so the native method shows up on the thread's stack chain while
        // it runs (e.g. as `(Native Method)` in a stack trace captured from a Java callback it
        // makes), carrying the arguments so its references stay reachable.
        //
        // Nothing else holds them: they were popped off the caller's operand stack before
        // dispatch and exist otherwise only in a Rust slice. Resolving the native's symbol
        // re-enters Java on its own, so there is a real window in which a receiver or reference
        // argument would sit in no frame at all.
        let ref_chunks = java_method.arg_ref_chunks()?;
        if ref_chunks.len() != method_args.len() {
            return Err(Error::new_execution(&format!(
                "invoking native {class_name}.{full_signature}: argument mismatch: \
                 descriptor describes {} chunks but {} were supplied",
                ref_chunks.len(),
                method_args.len()
            )));
        }
        let frame = stack_frames.new_native_frame_of(
            java_method.frame_method(),
            method_args,
            ref_chunks,
        )?;
        enter_method_monitor(frame, java_method)?;
        // The method is called as what it is, which is what was kept of it the first time:
        // the function of the class that declares it, whatever class the call names.
        let result = invoke_native(java_method, method_args);
        // Plain pop (no ex_pc reset) leaves the caller frame exactly as the native call found
        // it, so pending-exception dispatch below is unaffected by the synthetic frame.
        stack_frames.propagate_exception();
        result.map(|returned| {
            let (chunks, taken) = returned.chunks();
            Chunks::Returned(chunks, taken)
        })
    };
    let result = result?;

    // JNI spec: if the native method set a pending exception, immediately throw it in Java.
    if let Some(throwable_ref) = JavaThread::take_pending_exception() {
        let handler_pc = throw_exception_with_ref(throwable_ref, stack_frames)?;
        trace!("<JNI pending exception thrown> -> throwable_ref={throwable_ref}, handler_pc={handler_pc}");
        return Ok(());
    }

    if is_polymorphic {
        // Intrinsics that push onto the caller's frame themselves (the `MethodHandle.invoke*`
        // wrappers) hand back no chunks, and nothing is pushed for them here. The rest return
        // their result — `VarHandle.compareAndExchange` on a reference field returns a live
        // object — so it is tagged from the call site's return type. Using the declared
        // descriptor instead would be wrong in both directions: it calls every result a
        // reference, and would truncate a `long` result to a single chunk.
        match call_site {
            Some(called) if !result.is_empty() => {
                push_typed(
                    last_frame_mut(stack_frames)?,
                    called.types_of_the_call()?.return_type(),
                    &result,
                )?;
            }
            // No descriptor that describes this call, so the chunks go back exactly as the
            // intrinsic produced them. The placeholder would claim `Object` — one chunk, a
            // reference — and silently truncate a `long` result to half of itself.
            _ => {
                for result_chunk in result.iter().rev() {
                    last_frame_mut(stack_frames)?.push(*result_chunk)?;
                }
            }
        }
    } else {
        // An ordinary native's declared return type is accurate, and is what says whether the
        // untagged chunks it handed back are a reference.
        push_typed(
            last_frame_mut(stack_frames)?,
            java_method.get_method_descriptor().return_type(),
            &result,
        )?;
    }
    Ok(())
}

/// What a native method gave back, in chunks of 32 bits.
enum Chunks {
    /// The value an ordinary native returned: the one or two chunks of it, the upper one first,
    /// and none for `void`.
    Returned([i32; 2], usize),
    /// What an intrinsic handed back, however many chunks that is.
    Handed(Vec<i32>),
}

impl Deref for Chunks {
    type Target = [i32];

    fn deref(&self) -> &[i32] {
        match self {
            Chunks::Returned(chunks, taken) => &chunks[..*taken],
            Chunks::Handed(handed) => handed,
        }
    }
}

/// Enters the monitor a `synchronized` method holds for as long as its frame, `frame`, is on the
/// stack (JVMS §2.11.10): the receiver's for an instance method, the declaring class's mirror for
/// a static one. The frame records it and releases it when it is popped, on return or on an
/// exception unwinding through the method. Any other method needs nothing.
///
/// Entering may block this OS thread until the monitor is free, so it comes last, once the
/// arguments are in the frame's locals and the frame is, where there is one, on the stack: a
/// stack trace taken meanwhile then shows the blocked method, as in HotSpot.
///
/// Every call asks, and few methods are `synchronized`: the question is a part of who asks,
/// and only such a method goes on to [`enter_the_monitor_of`]. As one function that is
/// called, it took a call 16 machine instructions to find that there is nothing to do.
#[cfg_attr(optimized, inline(always))]
pub(crate) fn enter_method_monitor(
    frame: &mut StackFrame,
    java_method: &JavaMethod,
) -> Result<()> {
    if !java_method.is_synchronized() {
        return Ok(());
    }
    enter_the_monitor_of(frame, java_method)
}

/// [`enter_method_monitor`] for a method that is `synchronized`.
#[inline(never)]
fn enter_the_monitor_of(frame: &mut StackFrame, java_method: &JavaMethod) -> Result<()> {
    let obj_ref = if java_method.is_static() {
        CLASSES.get(java_method.class_name())?.mirror_clazz_ref()?
    } else {
        frame.get_local_raw(0)
    };
    frame.hold_monitor(obj_ref);
    monitor::enter(obj_ref);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::stack::slot::Slot;

    fn frames_with(values: &[i32]) -> StackFrames {
        let mut frame = StackFrame::for_test(0, values.len());
        for &value in values {
            frame.push(Slot::Ref(value)).unwrap();
        }
        StackFrames::new(vec![frame])
    }

    #[test]
    fn should_put_one_argument_before_the_others() {
        assert_eq!(*Arguments::with(9, &[]), [9]);
        // as many as are kept off the heap, and one more
        for others in [FEW_ARGUMENTS - 1, FEW_ARGUMENTS] {
            let others: Vec<i32> = (1..=others as i32).collect();
            let arguments = Arguments::with(9, &others);
            assert_eq!(arguments[0], 9);
            assert_eq!(arguments[1..], others);
        }
    }

    #[test]
    fn should_take_the_arguments_of_a_call_in_the_order_they_were_pushed() {
        let mut stack_frames = frames_with(&[1, 2, 3, 4]);

        let arguments = arguments_off_the_stack(&mut stack_frames, 3).unwrap();

        assert_eq!(&*arguments, &[2, 3, 4]);
        assert_eq!(format!("{arguments:?}"), "[2, 3, 4]");
        // what the call does not take stays
        let left: i32 = last_frame_mut(&mut stack_frames).unwrap().pop();
        assert_eq!(left, 1);
    }

    #[test]
    fn should_tell_a_call_on_null_by_the_object_below_its_arguments() {
        // an object, and two arguments above it, one of them null
        let on_an_object = frames_with(&[9, 5, 0, 7]);
        assert!(!is_called_on_null(&on_an_object, 3));
        // the same call on null: the arguments do not matter
        let on_null = frames_with(&[9, 0, 6, 7]);
        assert!(is_called_on_null(&on_null, 3));
        assert!(!is_called_on_null(&on_null, 2));
        // a call with no argument but the object
        assert!(is_called_on_null(&frames_with(&[4, 0]), 1));
        assert!(!is_called_on_null(&frames_with(&[0, 4]), 1));
        // a call that the operand stack is too shallow for, or that no frame makes, is none
        // on null: whoever makes it tells what is wrong with it
        assert!(!is_called_on_null(&frames_with(&[0]), 2));
        assert!(!is_called_on_null(&frames_with(&[0]), 0));
        assert!(!is_called_on_null(&StackFrames::new(Vec::new()), 1));
    }

    #[test]
    fn should_take_more_arguments_than_it_keeps_off_the_heap() {
        for number in [0, 1, FEW_ARGUMENTS, FEW_ARGUMENTS + 1, 255] {
            let pushed: Vec<i32> = (1..=number as i32).collect();
            let mut stack_frames = frames_with(&pushed);

            let arguments = arguments_off_the_stack(&mut stack_frames, number).unwrap();

            assert_eq!(&*arguments, &pushed[..], "{number} arguments");
        }
    }
}
