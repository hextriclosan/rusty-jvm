//! A small method run both ways, for the unit tests of the compiler (`docs/jit.md` §11): its
//! bytecode is written in the test, the interpreter runs it on one frame and compiled code on
//! another, and the two must end the same, with the same frames after.
//!
//! The tests of the loop that enters compiled code, and of what the code calls, are here as
//! well: they need a method that was compiled. The folder has this file only in a build of
//! the tests with the feature `jit`.

use super::blocks::{Blocks, Constants};
use super::frame::Slots;
use super::log::Made;
use super::runtime::{enter, step_up_to, Compiled, CALLED, ENTERED, POLLED, STOPS_AT};
use super::translate::frames::OfTheMethod;
use super::translate::plan::IS_CALLED;
use crate::vm::execution_engine::bytecode::Instructions;
use crate::vm::execution_engine::engine::Run;
use crate::vm::execution_engine::opcode::*;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::JavaInstance;
use crate::vm::heap::layout::testing::layout;
use crate::vm::heap::layout::Kind;
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::method_area::call_site_refs::Given;
use crate::vm::method_area::class_refs::ClassRef;
use crate::vm::method_area::field::FieldValue;
use crate::vm::method_area::java_class::Refs;
use crate::vm::method_area::java_method::{CodeContext, JavaMethod};
use crate::vm::method_area::method_refs::{MethodRef, Target};
use crate::vm::safepoint::Safepoint;
use crate::vm::stack::slot::Slot;
use crate::vm::stack::stack_frame::{ExceptionTable, FrameMethod, StackFrame, StackFrames};
use jclassmodel::exception_table::ExceptionTableRecord;
use jclassmodel::CatchType;
use jdescriptor::{MethodDescriptor, TypeDescriptor};
use std::collections::{BTreeMap, HashSet};
use std::panic::AssertUnwindSafe;
use std::sync::Arc;

/// The constants of the methods of these tests. A call by a constant that keeps nothing is
/// of a method that takes nothing and returns an `int`: no test runs such a call itself, it
/// has the frames as they are when the method that was called is about to return, or to
/// throw. A call by a constant that was read takes and gives what its descriptor says. A
/// field takes the slots that it was found to take, and one slot if nothing is found of it.
struct EachCallGivesAnInt(Option<&'static Refs>);

impl Constants for EachCallGivesAnInt {
    fn field_slots(&self, index: u16) -> Option<usize> {
        let kind = self.0.and_then(|refs| {
            let of_an_instance = refs.fields().get(index).map(|field| field.kind);
            of_an_instance.or_else(|| refs.fields().static_at(index).map(|field| field.kind()))
        });
        Some(match kind {
            Some(Kind::Wide) => 2,
            _ => 1,
        })
    }

    fn call_slots(&self, index: u16) -> Option<(usize, usize)> {
        let Some(called) = self.0.and_then(|refs| refs.methods().kept(index)) else {
            return Some((0, 1));
        };
        let (_, descriptor) = called.signature().split_once(':')?;
        let descriptor: MethodDescriptor = descriptor.parse().ok()?;
        let returned = match descriptor.return_type() {
            TypeDescriptor::Void => 0,
            TypeDescriptor::Long | TypeDescriptor::Double => 2,
            _ => 1,
        };
        Some((called.argument_chunks(), returned))
    }

    fn dynamic_call_slots(&self, index: u16) -> Option<(usize, usize)> {
        match self.0?.call_sites().get(index) {
            Some(Given::Instance(captured)) => Some((captured.chunks(), 1)),
            _ => Some((0, 1)),
        }
    }
}

/// How many locals a method of these tests has.
pub(super) const LOCALS: usize = 8;
/// How many slots of operand stack a method of these tests has room for.
pub(super) const STACK: usize = 8;

/// A method of the code `bytecode` with the handlers `handlers`, with [`LOCALS`] locals and
/// room for [`STACK`] slots on its operand stack. It has no code yet.
fn method_of(bytecode: &[u8], handlers: Vec<ExceptionTableRecord>) -> &'static FrameMethod {
    method_with(bytecode, handlers, None)
}

/// [`method_of`], of a class whose instructions were found to mean what `refs` has.
fn method_with(
    bytecode: &[u8],
    handlers: Vec<ExceptionTableRecord>,
    refs: Option<&'static Refs>,
) -> &'static FrameMethod {
    method_with_locals(LOCALS, bytecode, handlers, refs)
}

/// [`method_with`], with `locals` locals.
fn method_with_locals(
    locals: usize,
    bytecode: &[u8],
    handlers: Vec<ExceptionTableRecord>,
    refs: Option<&'static Refs>,
) -> &'static FrameMethod {
    FrameMethod::new(
        Arc::new("test:()V".to_string()),
        Arc::new("Test".to_string()),
        locals,
        STACK,
        Arc::new(bytecode.to_vec()),
        Arc::new(BTreeMap::new()),
        Arc::new(ExceptionTable::new(handlers)),
    )
    .with_refs(refs)
    .kept()
}

/// The blocks of `method`.
fn blocks_of(method: &FrameMethod) -> Blocks {
    let handlers: Vec<usize> = method
        .exception_table()
        .records()
        .iter()
        .map(|record| record.handler_pc() as usize)
        .collect();
    Blocks::of(
        method.code(),
        &handlers,
        STACK,
        &EachCallGivesAnInt(method.refs()),
    )
    .unwrap()
}

/// A method of the code `bytecode` with the handlers `handlers`, compiled.
fn compiled_method(bytecode: &[u8], handlers: Vec<ExceptionTableRecord>) -> &'static FrameMethod {
    let method = method_of(bytecode, handlers);
    compile_by_the_test(method);
    method
}

/// Compiles `method`, which [`method_of`] made.
fn compile_by_the_test(method: &FrameMethod) {
    let blocks = blocks_of(method);
    let generator = super::generator().unwrap();
    let slots = Slots::new(LOCALS);
    let translated = super::translate::translate(
        generator,
        method.code(),
        &blocks,
        slots,
        None,
        OfTheMethod::of(method),
    )
    .unwrap();
    method.jit().keep(Compiled::new(
        translated.entry,
        blocks,
        translated.waiting,
        0,
    ));
}

/// What the compiler makes of a method of the code `bytecode`: how many of its instructions
/// are done each way. The method is not run.
pub(super) fn made_of(bytecode: &[u8]) -> Made {
    let blocks = blocks_of(method_of(bytecode, Vec::new()));
    let generator = super::generator().unwrap();
    super::translate::translate(
        generator,
        bytecode,
        &blocks,
        Slots::new(LOCALS),
        None,
        OfTheMethod::BY_THE_VM,
    )
    .unwrap()
    .made
}

/// A frame as a test compares it with another: where it is, its locals, and what is on its
/// operand stack, each slot with its tag.
pub(super) type Frame = (usize, Vec<Slot>, Vec<Slot>);

/// A method compiled for a test that runs its instructions both ways, on as many frames as
/// the test has values to try.
///
/// The code is the instructions that the test is about, and a last one that is not run, a
/// return, which every way through the code gets to.
pub(super) struct BothWays {
    method: &'static FrameMethod,
    /// Where the last instruction is.
    last: usize,
    /// What the compiler made of the method.
    pub(super) made: Made,
}

impl BothWays {
    /// Of the code `bytecode`.
    pub(super) fn of(bytecode: &[u8]) -> Self {
        Self::of_a_class(bytecode, None)
    }

    /// Of the code `bytecode`, of a class whose instructions were found to mean what `refs`
    /// has: the interpreter and the compiler both go by it.
    pub(super) fn of_a_class(bytecode: &[u8], refs: Option<&'static Refs>) -> Self {
        let instructions = Instructions::of(bytecode).expect("the code of a test can be followed");
        let last = *instructions.starts().last().expect("a test has code");
        let method = method_with(bytecode, Vec::new(), refs);
        let blocks = blocks_of(method);
        let generator = super::generator().unwrap();
        let slots = Slots::new(LOCALS);
        let translated = super::translate::translate_to_call(
            generator,
            bytecode,
            &blocks,
            slots,
            refs,
            OfTheMethod::BY_THE_VM,
            [step_up_to, step_up_to],
        )
        .unwrap();
        let made = translated.made;
        method.jit().keep(Compiled::new(
            translated.entry,
            blocks,
            translated.waiting,
            0,
        ));
        Self { method, last, made }
    }

    /// Runs the instructions but the last both ways, and returns the frame after them.
    ///
    /// A frame of the method, as `set_up` leaves its locals, is run by the interpreter, one
    /// instruction at a time. Another one is entered as compiled code, which is stopped
    /// before the last instruction with the frame written back. The two frames have to be
    /// the same: the pc, the values, and their tags.
    pub(super) fn run(&self, set_up: impl Fn(&mut StackFrame)) -> Frame {
        // The interpreter goes one instruction at a time, until the frame is at the last one:
        // the frame of the test, and not one of a method that it calls.
        let mut by_the_interpreter = StackFrames::new(vec![self.frame(&set_up)]);
        let mut steps = 0;
        let is_at_the_last = |frames: &StackFrames| {
            frames.iter().count() == 1 && frames.last().unwrap().pc() == self.last
        };
        while !is_at_the_last(&by_the_interpreter) {
            interpreted(&mut by_the_interpreter, 1).unwrap();
            steps += 1;
            assert!(steps < 1_000_000, "the method of the test does not end");
        }
        let by_the_code = self.run_the_code(&set_up);

        let [by_the_interpreter] =
            <[Frame; 1]>::try_from(state(&by_the_interpreter)).expect("the one frame of the test");
        assert_eq!(by_the_code, by_the_interpreter);
        assert_eq!(by_the_code.0, self.last);
        by_the_code
    }

    /// Runs a frame of the method, as `set_up` leaves its locals, as compiled code alone, and
    /// returns the frame as the code left it: before the last instruction, or sooner if the
    /// code left by itself, as for a check that failed.
    pub(super) fn run_the_code(&self, set_up: impl Fn(&mut StackFrame)) -> Frame {
        self.run_the_code_with(set_up, &JavaThread::safepoint()).0
    }

    /// [`Self::run_the_code`] on a thread that is asked to stop, as far as the code can tell:
    /// the flag that the code looks at where it polls is set, and is that of a safepoint
    /// which is nobody's. Returns the frame as the code left it, and how many times the code
    /// called the VM for a poll.
    pub(super) fn run_the_code_asked_to_stop(
        &self,
        set_up: impl Fn(&mut StackFrame),
    ) -> (Frame, usize) {
        let safepoint = Safepoint::new();
        safepoint.ask_to_stop_for_a_test();
        self.run_the_code_with(set_up, &safepoint)
    }

    /// Runs the code as [`Self::run_the_code`], where it leaves with other frames above that of
    /// the test: returns all of them, the newest last.
    fn frames_after_the_code(&self, set_up: impl Fn(&mut StackFrame)) -> Vec<Frame> {
        let mut frames = StackFrames::new(vec![self.frame(&set_up)]);
        entered_once_with(&mut frames, &JavaThread::safepoint()).unwrap();
        state(&frames)
    }

    /// Runs the code with `safepoint` as the one whose flag it looks at. Returns the frame as
    /// the code left it, and how many times the code called the VM for a poll.
    pub(super) fn run_the_code_with(
        &self,
        set_up: impl Fn(&mut StackFrame),
        safepoint: &Safepoint,
    ) -> (Frame, usize) {
        let mut frames = StackFrames::new(vec![self.frame(&set_up)]);
        let polled_before = POLLED.with(|polled| polled.get());
        STOPS_AT.with(|stops_at| stops_at.set(Some(self.last as u64)));
        let ended = entered_once_with(&mut frames, safepoint);
        STOPS_AT.with(|stops_at| stops_at.set(None));
        ended.unwrap();
        let polled = POLLED.with(|polled| polled.get()) - polled_before;
        let [frame] = <[Frame; 1]>::try_from(state(&frames)).expect("the one frame of the test");
        (frame, polled)
    }

    fn frame(&self, set_up: impl Fn(&mut StackFrame)) -> StackFrame {
        let mut frame = StackFrame::new(self.method);
        set_up(&mut frame);
        frame
    }
}

/// Runs the instructions of `bytecode` but the last both ways, on a frame whose locals are as
/// `set_up` leaves them, and returns the frame after them, with what the compiler made of the
/// method ([`BothWays`]).
pub(super) fn run_both_ways(bytecode: &[u8], set_up: impl Fn(&mut StackFrame)) -> (Frame, Made) {
    let both_ways = BothWays::of(bytecode);
    (both_ways.run(set_up), both_ways.made)
}

/// A handler for every exception that the instructions from `start_pc` to `end_pc` throw.
fn handler(start_pc: u16, end_pc: u16, handler_pc: u16) -> ExceptionTableRecord {
    ExceptionTableRecord::new(start_pc, end_pc, handler_pc, CatchType::Any)
}

/// An object to throw, of a class that no table of classes has.
fn thrown() -> i32 {
    let of_a_throwable = layout(990_002, 16, &[("java/lang/Object", &[])]);
    HEAP.create_instance(JavaInstance::new(of_a_throwable))
}

/// What tells one state of the frames of a run from another: of each frame, where it is,
/// its locals and its operand stack, each slot with its tag.
fn state(frames: &StackFrames) -> Vec<Frame> {
    frames
        .iter()
        .map(|frame| {
            let (locals, operand_stack) = frame.slots_for_a_test();
            (frame.pc(), locals.to_vec(), operand_stack.to_vec())
        })
        .collect()
}

/// How a run of `frames` ends: what its last frame returned, or the error.
type Ended = std::result::Result<Vec<i32>, String>;

/// Runs `frames` by the interpreter alone, for `steps` instructions or to its end.
fn interpreted(frames: &mut StackFrames, steps: usize) -> Ended {
    let in_flight = JavaThread::in_flight();
    let (mut last_value, mut span) = (vec![], None);
    let mut run = Run::start(&in_flight).map_err(|error| error.to_string())?;
    for _ in 0..steps {
        if frames.is_empty() {
            break;
        }
        run.step_out_of_line(frames, &mut last_value, &mut span)
            .map_err(|error| error.to_string())?;
    }
    Ok(last_value)
}

/// Runs `frames` to the end by the loop of a run with the compiler on. Returns how the run
/// ended, and how many times the loop entered compiled code.
fn with_the_compiler(frames: &mut StackFrames) -> (Ended, usize) {
    let entered_before = ENTERED.with(|entered| entered.get());
    let ended = (|| {
        let in_flight = JavaThread::in_flight();
        let (mut last_value, mut span) = (vec![], None);
        let mut run = Run::start(&in_flight).map_err(|error| error.to_string())?;
        super::run(&mut run, frames, &mut last_value, &mut span)
            .map_err(|error| error.to_string())?;
        Ok(last_value)
    })();
    (
        ended,
        ENTERED.with(|entered| entered.get()) - entered_before,
    )
}

/// Enters the code of the newest frame of `frames` once, at the instruction the frame is
/// at, and gives back when the code has left.
fn entered_once(frames: &mut StackFrames) -> Ended {
    entered_once_with(frames, &JavaThread::safepoint())
}

/// [`entered_once`] with `safepoint` as the one whose flag the code looks at where it polls.
fn entered_once_with(frames: &mut StackFrames, safepoint: &Safepoint) -> Ended {
    let frame = frames.last().unwrap();
    let compiled = frame.method().jit().compiled().unwrap();
    let block = compiled
        .way_in_at(frame.pc(), frame.operand_stack_depth())
        .unwrap_or_else(|| panic!("no way in at {}", frame.pc()));
    let in_flight = JavaThread::in_flight();
    let (mut last_value, mut span) = (vec![], None);
    let mut run = Run::start(&in_flight).map_err(|error| error.to_string())?;
    enter(
        compiled.entry,
        block,
        safepoint,
        &mut run,
        frames,
        &mut last_value,
        &mut span,
    )
    .map_err(|error| error.to_string())?;
    Ok(last_value)
}

/// The code of a call finds the newest code of a method by one pointer in the method.
#[test]
fn should_tell_where_the_newest_code_of_a_method_starts() {
    let told = |method: &FrameMethod| {
        // SAFETY: a pointer in the method, which is there for good.
        unsafe {
            let at = std::ptr::from_ref(method).byte_add(FrameMethod::ENTRY_AT);
            at.cast::<*const ()>().read()
        }
    };
    let method = method_of(&[ICONST_1, IRETURN], Vec::new());
    assert!(told(method).is_null());
    let mut before = std::ptr::null();
    for _ in 0..2 {
        compile_by_the_test(method);
        let entry = method.jit().compiled().unwrap().entry as *const ();
        assert_eq!(told(method), entry);
        // the code is other code each time
        assert_ne!(entry, before);
        before = entry;
    }
}

///  0 iconst_0, istore_1            sum = 0
///  2 iload_0, ifle 16              ← the head of the loop: while (n > 0)
///  6 iload_1, iload_0, iadd, istore_1
/// 10 iinc 0 -1
/// 13 goto 2
/// 16 iload_1, ireturn
const SUM_DOWN: [u8; 18] = [
    ICONST_0, ISTORE_1, ILOAD_0, IFLE, 0, 13, ILOAD_1, ILOAD_0, IADD, ISTORE_1, IINC, 0, 0xff,
    GOTO, 0xff, 0xf5, ILOAD_1, IRETURN,
];

#[test]
fn should_run_a_method_from_its_start_as_the_interpreter_does() {
    let method = compiled_method(&SUM_DOWN, Vec::new());
    for n in [0, 1, 2, 10, 100] {
        let frame = || {
            let mut frame = StackFrame::new(method);
            frame.set_local(0, n);
            frame
        };
        let mut one = StackFrames::new(vec![frame()]);
        let mut other = StackFrames::new(vec![frame()]);
        let by_the_interpreter = interpreted(&mut one, usize::MAX);
        let (by_the_code, entered) = with_the_compiler(&mut other);
        assert_eq!(by_the_code, by_the_interpreter, "{n}");
        assert_eq!(by_the_code, Ok(vec![n * (n + 1) / 2]), "{n}");
        assert!(other.is_empty());
        // The loop entered the code once, at the start of the method, and the code ran all
        // the rounds and the return: a branch inside a method does not make it leave.
        assert_eq!(entered, 1, "{n}");
    }
}

#[test]
fn should_enter_a_method_at_the_head_of_its_loop() {
    let method = compiled_method(&SUM_DOWN, Vec::new());
    let compiled = method.jit().compiled().unwrap();
    // the start and the head of the loop, and nowhere else
    assert_eq!(compiled.way_in_at(0, 0), Some(0));
    assert_eq!(compiled.way_in_at(2, 0), Some(1));
    // and with the operand stack as deep as the code has it there, and no other
    assert_eq!(compiled.way_in_at(2, 1), None);
    for pc in [1, 3, 6, 10, 13, 16, 17, 18] {
        assert_eq!(compiled.way_in_at(pc, 0), None, "{pc}");
    }

    // Three rounds by the interpreter: the frame is at the head of the loop again, by its
    // backward branch, with part of the sum made.
    let mut frame = StackFrame::new(method);
    frame.set_local(0, 10);
    let mut one = StackFrames::new(vec![frame]);
    interpreted(&mut one, 2 + 3 * 8).unwrap();
    assert_eq!(one.last().unwrap().pc(), 2);
    let mut other = StackFrames::new(vec![one.last().unwrap().copy_for_a_test()]);
    assert_eq!(state(&other), state(&one));

    // from there on, one by the interpreter and the other by the code
    let by_the_interpreter = interpreted(&mut one, usize::MAX);
    let by_the_code = entered_once(&mut other);
    assert_eq!(by_the_code, by_the_interpreter);
    assert_eq!(by_the_code, Ok(vec![55]));
    assert!(other.is_empty());
}

#[test]
fn should_leave_when_the_method_returns_with_the_frame_of_the_caller_on_top() {
    //  0 iload_0, iconst_2, imul, ireturn
    let twice = compiled_method(&[ILOAD_0, ICONST_2, IMUL, IRETURN], Vec::new());
    // a caller that is in the middle of its code, with a value on its operand stack
    //  0 iconst_5, 1 invokestatic #1, 4 iadd, ireturn
    let code = [ICONST_5, INVOKESTATIC, 0, 1, IADD, IRETURN];
    let caller = compiled_method(&code, Vec::new());
    // after the call, with the value on the stack and the one that the call returns
    assert!(caller.jit().compiled().unwrap().way_in_at(4, 2).is_some());
    let frames = || {
        let mut below = StackFrame::new(caller);
        below.push(5i32).unwrap();
        below.set_pc(4);
        let mut above = StackFrame::new(twice);
        above.set_local(0, 21);
        StackFrames::new(vec![below, above])
    };

    // the code of the method that is called leaves at its return, and no sooner
    let mut one = frames();
    interpreted(&mut one, 4).unwrap();
    let mut other = frames();
    entered_once(&mut other).unwrap();
    assert_eq!(state(&other), state(&one));
    // the caller is on top, at the instruction after its call, with the value on its stack
    let (pc, _, operand_stack) = &state(&other)[0];
    assert_eq!(other.len(), 1);
    assert_eq!(
        (*pc, operand_stack.as_slice()),
        (4, &[Slot::Value(5), Slot::Value(42)][..])
    );

    // and the loop enters the code of the caller there: a call returned to it
    assert_eq!(with_the_compiler(&mut other), (Ok(vec![47]), 1));
    assert_eq!(interpreted(&mut one, usize::MAX), Ok(vec![47]));
}

#[test]
fn should_go_on_at_a_handler_of_the_frame_that_catches_what_an_instruction_throws() {
    //  0 aload_0, athrow
    //  2 iconst_1, ireturn            nothing gets here
    //  4 astore_1, iconst_2, ireturn  ← the handler
    let code = [
        ALOAD_0, ATHROW, ICONST_1, IRETURN, ASTORE_1, ICONST_2, IRETURN,
    ];
    let method = compiled_method(&code, vec![handler(0, 2, 4)]);
    let exception = thrown();
    let frame = || {
        let mut frame = StackFrame::new(method);
        frame.set_local(0, Slot::Ref(exception));
        frame
    };
    let mut one = StackFrames::new(vec![frame()]);
    let mut other = StackFrames::new(vec![frame()]);
    assert_eq!(interpreted(&mut one, usize::MAX), Ok(vec![2]));
    // the code does not leave for it: the frame is still the one on top
    assert_eq!(entered_once(&mut other), Ok(vec![2]));
    assert!(other.is_empty());

    // a frame that the interpreter left at its handler is entered there
    let mut one = StackFrames::new(vec![frame()]);
    interpreted(&mut one, 2).unwrap();
    assert_eq!(one.last().unwrap().pc(), 4);
    let (_, locals, operand_stack) = &state(&one)[0];
    assert_eq!(operand_stack.as_slice(), [Slot::Ref(exception)]);
    assert_eq!(locals[0], Slot::Ref(exception));
    assert!(method.jit().compiled().unwrap().way_in_at(4, 1).is_some());
    assert_eq!(entered_once(&mut one), Ok(vec![2]));
}

#[test]
fn should_leave_when_another_frame_handles_what_an_instruction_throws() {
    //  0 aload_0, athrow       no handler here
    let thrower = compiled_method(&[ALOAD_0, ATHROW], Vec::new());
    //  0 invokestatic #1, 3 ireturn
    //  4 astore_1, iconst_3, ireturn   ← the handler of the call
    let code = [INVOKESTATIC, 0, 1, IRETURN, ASTORE_1, ICONST_3, IRETURN];
    let caller = compiled_method(&code, vec![handler(0, 3, 4)]);
    let exception = thrown();
    let frames = || {
        let mut below = StackFrame::new(caller);
        // where it called from, as an exception is located by it
        below.set_pc(0);
        below.store_ex_pc();
        below.set_pc(3);
        let mut above = StackFrame::new(thrower);
        above.set_local(0, Slot::Ref(exception));
        StackFrames::new(vec![below, above])
    };

    let mut one = frames();
    interpreted(&mut one, 2).unwrap();
    let mut other = frames();
    entered_once(&mut other).unwrap();
    // the frame that threw is gone, and the caller is at its handler with the exception
    assert_eq!(state(&other), state(&one));
    assert_eq!(other.len(), 1);
    let (pc, _, operand_stack) = &state(&other)[0];
    assert_eq!(
        (*pc, operand_stack.as_slice()),
        (4, &[Slot::Ref(exception)][..])
    );
    // which is a way in to the code of the caller, and the loop enters there
    assert_eq!(with_the_compiler(&mut other), (Ok(vec![3]), 1));
}

#[test]
fn should_end_the_run_with_the_error_of_an_instruction_that_no_frame_handles() {
    let thrower = compiled_method(&[ALOAD_0, ATHROW], Vec::new());
    let exception = thrown();
    let frames = || {
        let mut frame = StackFrame::new(thrower);
        frame.set_local(0, Slot::Ref(exception));
        StackFrames::new(vec![frame])
    };
    let by_the_interpreter = interpreted(&mut frames(), usize::MAX);
    let (by_the_code, entered) = with_the_compiler(&mut frames());
    assert!(by_the_code.is_err());
    assert_eq!(by_the_code, by_the_interpreter);
    assert_eq!(entered, 1);
}

#[test]
fn should_go_on_with_the_panic_of_an_instruction_when_the_code_has_left() {
    //  0 iload 200, ireturn     the method has no such local
    let method = compiled_method(&[ILOAD, 200, IRETURN], Vec::new());
    let message = |entered: bool| {
        let mut frames = StackFrames::new(vec![StackFrame::new(method)]);
        let run = AssertUnwindSafe(|| match entered {
            true => entered_once(&mut frames),
            false => interpreted(&mut frames, usize::MAX),
        });
        let panic = std::panic::catch_unwind(run).unwrap_err();
        panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|text| text.to_string()))
    };
    let by_the_interpreter = message(false);
    let by_the_code = message(true);
    assert!(by_the_code.is_some());
    assert_eq!(by_the_code, by_the_interpreter);
}

#[test]
fn should_enter_code_only_where_a_frame_says_that_it_is_at_a_way_in() {
    // with the compiler on, as a branch backward leaves its note on the frame only then
    super::turn_on_for_this_test();
    let method = compiled_method(&SUM_DOWN, Vec::new());

    // A frame of straight code is entered at its start, where it says that it is at a way
    // in. With the note taken away, the loop interprets it to its end: it asks for the
    // code of a method only where a frame has the note.
    let twice = compiled_method(&[ILOAD_0, ICONST_2, IMUL, IRETURN], Vec::new());
    let frame = || {
        let mut frame = StackFrame::new(twice);
        frame.set_local(0, 21);
        frame
    };
    let mut frames = StackFrames::new(vec![frame()]);
    assert_eq!(with_the_compiler(&mut frames), (Ok(vec![42]), 1));
    let mut noted_no_more = frame();
    assert!(noted_no_more.take_way_in());
    let mut frames = StackFrames::new(vec![noted_no_more]);
    assert_eq!(with_the_compiler(&mut frames), (Ok(vec![42]), 0));

    // A frame in the middle of a loop, with no note, is interpreted up to its next round:
    // the branch backward leaves the note, and the loop enters the code at the head.
    let mut frame = StackFrame::new(method);
    frame.set_local(0, 3);
    frame.set_local(1, 0);
    frame.set_pc(6);
    assert!(frame.take_way_in());
    let mut frames = StackFrames::new(vec![frame]);
    assert_eq!(with_the_compiler(&mut frames), (Ok(vec![6]), 1));
}

/// A method of [`SUM_DOWN`] that was never compiled.
fn sum_down_with_no_code() -> &'static FrameMethod {
    let method = FrameMethod::new(
        Arc::new("test:()V".to_string()),
        Arc::new("Test".to_string()),
        LOCALS,
        STACK,
        Arc::new(SUM_DOWN.to_vec()),
        Arc::new(BTreeMap::new()),
        Arc::new(ExceptionTable::new(Vec::new())),
    )
    .kept();
    assert!(method.jit().compiled().is_none());
    method
}

#[test]
fn should_interpret_a_method_that_has_no_code() {
    let mut frame = StackFrame::new(sum_down_with_no_code());
    frame.set_local(0, 4);
    let mut frames = StackFrames::new(vec![frame]);
    assert_eq!(with_the_compiler(&mut frames), (Ok(vec![10]), 0));
}

#[test]
fn should_interpret_a_method_with_no_code_to_its_return_and_enter_the_code_of_its_caller() {
    // with the compiler on, as a branch backward leaves its note on the frame only then
    super::turn_on_for_this_test();
    // each round of the loop of this method leaves the note of a way in, and there is no
    // code to enter
    let no_code = sum_down_with_no_code();
    //  0 iconst_5, 1 invokestatic #1, 4 iadd, ireturn
    let code = [ICONST_5, INVOKESTATIC, 0, 1, IADD, IRETURN];
    let caller = compiled_method(&code, Vec::new());
    let frames = || {
        // the caller is in its call, with a value on its operand stack
        let mut below = StackFrame::new(caller);
        below.push(5i32).unwrap();
        below.set_pc(4);
        assert!(below.take_way_in());
        let mut above = StackFrame::new(no_code);
        above.set_local(0, 4);
        StackFrames::new(vec![below, above])
    };

    // The loop interprets the method on top to its return, whatever its frame notes on the
    // way, and enters code once: that of the caller, where the call returned to it.
    let mut one = frames();
    let mut other = frames();
    assert_eq!(with_the_compiler(&mut other), (Ok(vec![15]), 1));
    assert_eq!(interpreted(&mut one, usize::MAX), Ok(vec![15]));
}

/// What a method of [`Calls`] is, for the call of it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Called {
    /// A static method, which `invokestatic` found.
    Static,
    /// A method of an object: one that `invokespecial` found, or one that a class has.
    OnAnObject,
    /// A static method that holds the monitor of its class while it runs.
    Synchronized,
    /// A method of an object that holds the monitor of the object while it runs.
    SynchronizedOnAnObject,
    /// A static method with no code of its own.
    Native,
}

/// A class of methods that call each other, for the tests of a call from code to code: what
/// its constants were found to mean is kept as the interpreter keeps it for a class.
struct Calls {
    refs: &'static Refs,
}

impl Calls {
    fn new() -> Self {
        Self {
            refs: Refs::for_a_test(16),
        }
    }

    /// A method with the descriptor `descriptor` and the code `bytecode`, which the constant
    /// `index` of the class names, as the interpreter keeps it once an instruction called by
    /// that constant. It has no code yet ([`Self::compile`]).
    fn method(
        &self,
        index: u8,
        descriptor: &str,
        bytecode: &[u8],
        handlers: Vec<ExceptionTableRecord>,
        what: Called,
    ) -> &'static FrameMethod {
        let (method, frame_method) = self.made(index, descriptor, bytecode, handlers, what);
        let called = self.constant(index, descriptor, false);
        let target = Target::new(method).unwrap();
        match what {
            Called::OnAnObject => called.keep_of_special(target),
            _ => called.keep_of_static(target),
        };
        frame_method
    }

    /// A method of an object with the descriptor `descriptor` and the code `bytecode`, which
    /// the class of the object `object` has for the constant `index`, as the interpreter
    /// keeps it once `invokevirtual` was run on an object of that class by the constant, or
    /// `invokeinterface` if `of_an_interface` is set. `what` tells what holds of the method
    /// beside that. It has no code yet.
    fn method_of_the_class_of(
        &self,
        object: i32,
        (index, of_an_interface): (u8, bool),
        descriptor: &str,
        bytecode: &[u8],
        what: Called,
    ) -> &'static FrameMethod {
        let (method, frame_method) = self.made(index, descriptor, bytecode, Vec::new(), what);
        let called = self.constant(index, descriptor, of_an_interface);
        called.keep_of_class(HEAP.class_key(object).unwrap(), &method);
        frame_method
    }

    /// [`Self::method_of_the_class_of`], of a method whose frames have no local but the
    /// `locals` slots of its arguments, the object that it is called on among them, as a
    /// small method of a program has.
    fn small_method_of_the_class_of(
        &self,
        locals: usize,
        object: i32,
        (index, of_an_interface): (u8, bool),
        descriptor: &str,
        bytecode: &[u8],
    ) -> &'static FrameMethod {
        let what = Called::OnAnObject;
        let (method, frame_method) =
            self.made_with_locals(locals, index, descriptor, bytecode, Vec::new(), what);
        let called = self.constant(index, descriptor, of_an_interface);
        called.keep_of_class(HEAP.class_key(object).unwrap(), &method);
        frame_method
    }

    /// The constant `index` of the class, which names a method with the descriptor
    /// `descriptor`, of an interface if `of_an_interface` is set: read, as an instruction
    /// that calls by it reads it.
    fn constant(&self, index: u8, descriptor: &str, of_an_interface: bool) -> &'static MethodRef {
        let name = format!("method{index}");
        self.refs
            .methods()
            .get_or_read(u16::from(index), || {
                MethodRef::new("Test".to_string(), &name, descriptor, of_an_interface)
            })
            .unwrap()
    }

    /// A method for the constant `index`, as the VM has a method of a class, and what its
    /// frames have of it. Nothing keeps it yet. A call of it is made, and its instructions are
    /// never inside its caller: for the tests of what a call does.
    fn made(
        &self,
        index: u8,
        descriptor: &str,
        bytecode: &[u8],
        handlers: Vec<ExceptionTableRecord>,
        what: Called,
    ) -> (Arc<JavaMethod>, &'static FrameMethod) {
        let made = self.made_with_locals(LOCALS, index, descriptor, bytecode, handlers, what);
        IS_CALLED.with_borrow_mut(|called| called.insert(std::ptr::from_ref(made.1) as usize));
        made
    }

    /// A method with the descriptor `descriptor` and the code `bytecode` whose frames have no
    /// local but the `locals` slots of its arguments, as a small method of a program has:
    /// one that the constant `index` names, kept as [`Self::method`] keeps one.
    fn small_method(
        &self,
        locals: usize,
        index: u8,
        descriptor: &str,
        bytecode: &[u8],
        what: Called,
    ) -> &'static FrameMethod {
        let (method, frame_method) =
            self.made_with_locals(locals, index, descriptor, bytecode, Vec::new(), what);
        let called = self.constant(index, descriptor, false);
        let target = Target::new(method).unwrap();
        match what {
            Called::OnAnObject => called.keep_of_special(target),
            _ => called.keep_of_static(target),
        };
        frame_method
    }

    /// [`Self::made`], of a method whose frames have `locals` locals.
    fn made_with_locals(
        &self,
        locals: usize,
        index: u8,
        descriptor: &str,
        bytecode: &[u8],
        handlers: Vec<ExceptionTableRecord>,
        what: Called,
    ) -> (Arc<JavaMethod>, &'static FrameMethod) {
        let name = format!("method{index}");
        let frame_method = method_with_locals(locals, bytecode, handlers.clone(), Some(self.refs));
        let code = CodeContext::new(
            STACK as u16,
            locals as u16,
            Arc::new(bytecode.to_vec()),
            Arc::new(BTreeMap::new()),
            Arc::new(ExceptionTable::new(handlers)),
            Arc::new(Vec::new()),
        );
        const STATIC: i32 = 0x0008;
        const SYNCHRONIZED: i32 = 0x0020;
        const NATIVE: i32 = 0x0100;
        let flags = match what {
            Called::Static => STATIC,
            Called::OnAnObject => 0,
            Called::Synchronized => STATIC | SYNCHRONIZED,
            Called::SynchronizedOnAnObject => SYNCHRONIZED,
            Called::Native => STATIC | NATIVE,
        };
        let method = JavaMethod::new(
            descriptor.parse().unwrap(),
            "Test",
            &format!("{name}:{descriptor}"),
            (what != Called::Native).then_some(code),
            what == Called::Native,
            Vec::new(),
            flags,
            &name,
            None,
            None,
            HashSet::new(),
            None,
            0,
        );
        let method = match what {
            Called::Native => method,
            _ => method.with_frame_method(frame_method),
        };
        (Arc::new(method), frame_method)
    }

    /// Compiles `method`, by what the class keeps at this moment, and returns what the
    /// compiler made of it.
    fn compile(&self, method: &'static FrameMethod) -> Made {
        let blocks = blocks_of(method);
        let generator = super::generator().unwrap();
        let slots = Slots::new(method.locals());
        let refs = Some(self.refs);
        let translated = super::translate::translate(
            generator,
            method.code(),
            &blocks,
            slots,
            refs,
            OfTheMethod::of(method),
        )
        .unwrap();
        method.jit().keep(Compiled::new(
            translated.entry,
            blocks,
            translated.waiting,
            0,
        ));
        translated.made
    }
}

/// Runs a frame of `method`, as `set_up` leaves its locals, to the end by the interpreter and
/// by the loop of a run with the compiler on. The two must end the same. Returns how they
/// ended, how many times the loop entered code, and how many times code called code.
fn run_the_calls(
    method: &'static FrameMethod,
    set_up: impl Fn(&mut StackFrame),
) -> (Ended, usize, usize) {
    let frames = || {
        let mut frame = StackFrame::new(method);
        set_up(&mut frame);
        StackFrames::new(vec![frame])
    };
    let by_the_interpreter = interpreted(&mut frames(), usize::MAX);
    let called_before = CALLED.with(|called| called.get());
    let mut with_code = frames();
    let (by_the_code, entered) = with_the_compiler(&mut with_code);
    let called = CALLED.with(|called| called.get()) - called_before;
    assert_eq!(by_the_code, by_the_interpreter);
    assert!(with_code.is_empty() || by_the_code.is_err());

    // The frame of a test has slots of its own, so each call and each return of it is made by the
    // VM. With the frame in the memory of a thread, the code makes them by itself.
    let (by_itself, _) = run_the_calls_by_code(method, &set_up);
    assert_eq!(by_itself, by_the_interpreter);
    (by_the_code, entered, called)
}

/// Runs a frame of `method`, as `set_up` leaves its locals, to the end by the loop of a run with the
/// compiler on, as the first frame of a run of this thread: the code makes the frames of its calls
/// by itself then. Returns how it ended, and how many calls the VM made for the code all the same.
fn run_the_calls_by_code(
    method: &'static FrameMethod,
    set_up: impl Fn(&mut StackFrame),
) -> (Ended, usize) {
    let mut frames = StackFrames::new_segment();
    let height_before = frames.height();
    set_up(frames.new_frame_of(method, &[], &[]).unwrap());
    let called_before = CALLED.with(|called| called.get());
    let (ended, _) = with_the_compiler(&mut frames);
    let called = CALLED.with(|called| called.get()) - called_before;
    if ended.is_ok() {
        // each frame was taken away again
        assert!(frames.is_empty());
        assert_eq!(frames.height(), height_before);
    }
    (ended, called)
}

///  0 iload_0, iconst_2, imul, ireturn
const TWICE: [u8; 4] = [ILOAD_0, ICONST_2, IMUL, IRETURN];

///  0 iload_0, 1 invokestatic #1, 4 iconst_1, iadd, ireturn
const TWICE_AND_ONE: [u8; 7] = [ILOAD_0, INVOKESTATIC, 0, 1, ICONST_1, IADD, IRETURN];

#[test]
fn should_call_the_code_of_a_method_from_the_code_that_calls_it() {
    let class = Calls::new();
    let twice = class.method(1, "(I)I", &TWICE, Vec::new(), Called::Static);
    let caller = class.method(2, "(I)I", &TWICE_AND_ONE, Vec::new(), Called::Static);
    class.compile(twice);
    let made = class.compile(caller);
    // the call is made by a function of the VM, and the return by the handler
    assert_eq!(
        (
            made.in_machine_code,
            made.by_a_function,
            made.by_the_handler
        ),
        (3, 1, 1)
    );

    for n in [0, 21, -4, i32::MAX] {
        let (ended, entered, called) = run_the_calls(caller, |frame| frame.set_local(0, n));
        assert_eq!(ended, Ok(vec![n.wrapping_mul(2).wrapping_add(1)]), "{n}");
        // The loop entered the code of the caller, and that code called the code of the
        // method: the loop was not asked again, neither for the call nor for the return.
        assert_eq!((entered, called), (1, 1), "{n}");
    }
}

#[test]
fn should_make_the_frame_of_a_call_and_take_it_away_in_machine_code() {
    let class = Calls::new();
    let twice = class.method(1, "(I)I", &TWICE, Vec::new(), Called::Static);
    let caller = class.method(2, "(I)I", &TWICE_AND_ONE, Vec::new(), Called::Static);
    class.compile(twice);
    class.compile(caller);
    let of_21 = || run_the_calls_by_code(caller, |frame| frame.set_local(0, 21));
    assert_eq!(of_21(), (Ok(vec![43]), 0));

    // with something in the way, the VM makes the call
    JavaThread::set_stack(0, usize::MAX);
    let with_no_room = run_the_calls_by_code(caller, |frame| frame.set_local(0, 21));
    JavaThread::set_stack(0, 0);
    assert_eq!(with_no_room.0, Ok(vec![43]));
    assert_eq!(of_21(), (Ok(vec![43]), 0));
}

#[test]
fn should_leave_at_a_call_of_a_method_that_has_no_code() {
    let class = Calls::new();
    class.method(1, "(I)I", &TWICE, Vec::new(), Called::Static);
    let caller = class.method(2, "(I)I", &TWICE_AND_ONE, Vec::new(), Called::Static);
    assert_eq!(class.compile(caller).by_a_function, 1);

    // The frame of the method is made, and the code leaves: the loop interprets the method,
    // and enters the code of the caller again where the call returned to it.
    let (ended, entered, called) = run_the_calls(caller, |frame| frame.set_local(0, 21));
    assert_eq!((ended, entered, called), (Ok(vec![43]), 2, 0));
}

#[test]
fn should_count_the_instructions_that_wait_as_it_makes_the_code() {
    //  0 goto 7, 3 aload_0, 4 getfield #9, which the method does not get to,
    //  7 aload_0, 8 getfield #1, 11 pop, 12 aload_0, 13 getfield #2, 16 pop,
    // 17 getstatic #3, 20 pop, 21 new #4, 24 pop, 25 aload_0, 26 checkcast #5,
    // 29 instanceof #5, 32 pop, 33 invokestatic #6, 36 pop, 37 aload_0,
    // 38 invokevirtual #7, 41 pop, 42 aload_0, 43 monitorenter, 44 return
    #[rustfmt::skip]
    let bytecode = [
        GOTO, 0, 7,
        ALOAD_0, GETFIELD, 0, 9,
        ALOAD_0, GETFIELD, 0, 1, POP,
        ALOAD_0, GETFIELD, 0, 2, POP,
        GETSTATIC, 0, 3, POP,
        NEW, 0, 4, POP,
        ALOAD_0, CHECKCAST, 0, 5, INSTANCEOF, 0, 5, POP,
        INVOKESTATIC, 0, 6, POP,
        ALOAD_0, INVOKEVIRTUAL, 0, 7, POP,
        ALOAD_0, MONITORENTER,
        RETURN,
    ];
    let refs = Refs::for_a_test(16);
    // what the compiler makes of the method with what the class has found by now
    let made_now = |refs: Option<&'static Refs>| {
        let method = method_with(&bytecode, Vec::new(), refs);
        let blocks = blocks_of(method);
        let translated = super::translate::translate(
            super::generator().unwrap(),
            &bytecode,
            &blocks,
            Slots::new(LOCALS),
            refs,
            OfTheMethod::BY_THE_VM,
        )
        .unwrap();
        // the door counts the same, with no code made
        assert_eq!(
            translated.waiting,
            super::translate::waiting_in(&bytecode, &blocks, refs)
        );
        (translated.waiting, translated.made)
    };

    // Nothing is found: the eight instructions that name a field, a class or a method wait,
    // and the one that the method does not get to is not among them. `monitorenter` and the
    // return go by the handler too, and wait for nothing.
    let (waiting, made) = made_now(Some(refs));
    assert_eq!(waiting, 8);
    assert_eq!(made.by_the_handler, 10);
    assert_eq!(made.by_a_function, 0);
    let in_machine_code = made.in_machine_code;

    // a field of an instance is found: its instruction is machine code
    let of_a_class = layout(990_610, 16, &[("Test", &[("number", "I")])]);
    refs.fields()
        .note(2, of_a_class.field("Test", "number").unwrap(), false);
    let (waiting, made) = made_now(Some(refs));
    assert_eq!(waiting, 7);
    assert_eq!(made.by_the_handler, 9);
    assert_eq!(made.in_machine_code, in_machine_code + 1);

    // a static field, and the class of the two casts
    let field = Arc::new(FieldValue::new("I".parse().unwrap()).unwrap());
    refs.fields().keep_static(3, &field);
    refs.classes()
        .get_or_read(5, || Ok(ClassRef::new("Test".to_string())))
        .unwrap();
    let (waiting, made) = made_now(Some(refs));
    assert_eq!(waiting, 4);
    assert_eq!(made.by_the_handler, 6);

    // A class that keeps nothing has every one of them go by the handler, and none of them
    // waits: nothing is ever found for it.
    let (waiting, made) = made_now(None);
    assert_eq!(waiting, 0);
    assert_eq!(made.by_the_handler, 10);
}

#[test]
fn should_have_what_is_below_the_arguments_of_a_call_in_the_frame() {
    let class = Calls::new();
    let twice = class.method(1, "(I)I", &TWICE, Vec::new(), Called::Static);
    //  0 iload_0, 1 iconst_3, 2 iload_0, 3 invokestatic #1, 6 iadd, 7 iadd, 8 ireturn: two
    // numbers are on the operand stack below the argument, in registers until the call
    let caller = class.method(
        2,
        "(I)I",
        &[
            ILOAD_0,
            ICONST_3,
            ILOAD_0,
            INVOKESTATIC,
            0,
            1,
            IADD,
            IADD,
            IRETURN,
        ],
        Vec::new(),
        Called::Static,
    );
    // the method that is called has no code yet: the call leaves, and the loop goes on
    class.compile(caller);
    for n in [0, 21, -4] {
        let (ended, entered, called) = run_the_calls(caller, |frame| frame.set_local(0, n));
        assert_eq!(ended, Ok(vec![n + 3 + 2 * n]), "{n}");
        assert_eq!((entered, called), (2, 0));
    }
    // and with code: the function of the VM calls it, and the code of the caller goes on
    class.compile(twice);
    for n in [0, 21, -4, 1_000_000] {
        let (ended, entered, called) = run_the_calls(caller, |frame| frame.set_local(0, n));
        assert_eq!(ended, Ok(vec![n + 3 + 2 * n]), "{n}");
        assert_eq!((entered, called), (1, 1));
    }
}

/// What the compiler made of `caller` by what `class` keeps, as the three counts of its log.
fn made_of_the_caller(class: &Calls, caller: &'static FrameMethod) -> (usize, usize, usize) {
    let made = class.compile(caller);
    (
        made.in_machine_code,
        made.by_a_function,
        made.by_the_handler,
    )
}

#[test]
fn should_have_a_small_method_inside_the_code_that_calls_it() {
    let class = Calls::new();
    // a method with no local but its argument, which is not compiled
    class.small_method(1, 1, "(I)I", &TWICE, Called::Static);
    let caller = class.method(2, "(I)I", &TWICE_AND_ONE, Vec::new(), Called::Static);
    // the call is machine code: no function of the VM is called for it
    assert_eq!(made_of_the_caller(&class, caller), (4, 0, 1));

    for n in [0, 21, -4, i32::MAX] {
        let (ended, entered, called) = run_the_calls(caller, |frame| frame.set_local(0, n));
        assert_eq!(ended, Ok(vec![n.wrapping_mul(2).wrapping_add(1)]), "{n}");
        // the loop entered the code once, and the code called no code and did not leave
        assert_eq!((entered, called), (1, 0));
    }
}

#[test]
fn should_give_a_method_inside_its_arguments_and_take_what_it_returns() {
    let class = Calls::new();
    //  0 lload_0, 1 iload_2, 2 i2l, 3 ladd, 4 dload_3, 5 d2l, 6 lsub, 7 lreturn: a `long`,
    // an `int` and a `double`, in five slots
    class.small_method(
        5,
        1,
        "(JID)J",
        &[LLOAD_0, ILOAD_2, I2L, LADD, DLOAD_3, D2L, LSUB, LRETURN],
        Called::Static,
    );
    //  0 aload_1, 1 areturn: the second of two references
    class.small_method(2, 2, "(LA;LA;)LA;", &[ALOAD_1, ARETURN], Called::Static);
    //  0 return
    class.small_method(1, 3, "(I)V", &[RETURN], Called::Static);
    //  0 iload_0 (below the calls), 1 lload_1, 2 iload_3, 3 dload 4, 5 invokestatic #1,
    //  8 aload 6, 10 aload 7, 12 invokestatic #2, 15 astore 7, 17 iload_0, 18 invokestatic #3,
    // 21 l2i, 22 iadd, 23 ireturn
    let caller = class.method(
        4,
        "(IJIDLA;LA;)I",
        &[
            ILOAD_0,
            LLOAD_1,
            ILOAD_3,
            DLOAD,
            4,
            INVOKESTATIC,
            0,
            1,
            ALOAD,
            6,
            ALOAD,
            7,
            INVOKESTATIC,
            0,
            2,
            ASTORE,
            7,
            ILOAD_0,
            INVOKESTATIC,
            0,
            3,
            L2I,
            IADD,
            IRETURN,
        ],
        Vec::new(),
        Called::Static,
    );
    // the three calls among the instructions in machine code
    assert_eq!(made_of_the_caller(&class, caller), (13, 0, 1));
    let (ended, entered, called) = run_the_calls(caller, |frame| {
        frame.set_local(0, 1_000);
        frame.set_local(1, 5_000_000_000i64);
        frame.set_local(3, -7);
        frame.set_local(4, 2.75f64);
        frame.set_local_slot(6, Slot::Ref(0));
        frame.set_local_slot(7, Slot::Ref(0));
    });
    // 1,000 and the low half of 5,000,000,000 - 7 - 2
    assert_eq!(ended, Ok(vec![1_000 + (5_000_000_000i64 - 9) as i32]));
    assert_eq!((entered, called), (1, 0));
}

#[test]
fn should_make_the_call_when_a_method_inside_fails_a_check() {
    let class = Calls::new();
    //  0 iload_0, 1 iload_1, 2 idiv, 3 ireturn
    class.small_method(
        2,
        1,
        "(II)I",
        &[ILOAD_0, ILOAD_1, IDIV, IRETURN],
        Called::Static,
    );
    //  0 iload_0 (below the call), 1 iload_0, 2 iload_1, 3 invokestatic #1, 6 iadd, 7 return
    let caller = [ILOAD_0, ILOAD_0, ILOAD_1, INVOKESTATIC, 0, 1, IADD, RETURN];
    let both_ways = BothWays::of_a_class(&caller, Some(class.refs));
    assert_eq!(
        (both_ways.made.in_machine_code, both_ways.made.by_a_function),
        (5, 0)
    );
    for (a, b) in [(100, 7), (-9, 2), (i32::MIN, -1)] {
        let (_, _, stack) = both_ways.run(|frame| {
            frame.set_local(0, a);
            frame.set_local(1, b);
        });
        let sum = a.wrapping_add(a.wrapping_div(b));
        assert_eq!(stack, [Slot::Value(sum)], "{a} / {b}");
    }
    // For a division by zero the code makes the call: the method has a frame with its
    // arguments, where it will throw, and what is below them is in the frame of the caller.
    let frames = both_ways.frames_after_the_code(|frame| {
        frame.set_local(0, 100);
        frame.set_local(1, 0);
    });
    let [(pc, _, stack), (pc_of_the_method, arguments, _)] = &frames[..] else {
        panic!("the caller and the method: {frames:?}");
    };
    assert_eq!((*pc, *pc_of_the_method), (6, 0));
    assert_eq!(stack, &[Slot::Value(100)]);
    assert_eq!(arguments, &[Slot::Value(100), Slot::Value(0)]);
}

#[test]
fn should_call_a_method_that_is_not_one_to_have_inside() {
    // with a loop:  0 iinc 0 -1, 3 iload_0, 4 ifgt 0, 7 iload_0, 8 ireturn
    let with_a_loop = [IINC, 0, 0xff, ILOAD_0, IFGT, 0xff, 0xfc, ILOAD_0, IRETURN];
    // with a call by a constant that no instruction has read, on the only way through it:
    //  0 iload_0, 1 invokestatic #7, 4 ireturn
    let with_a_call_not_found = [ILOAD_0, INVOKESTATIC, 0, 7, IRETURN];
    // longer than a small method is: 81 bytes
    let mut long = vec![ILOAD_0];
    long.extend([ICONST_1, IADD].repeat(39));
    long.extend([NOP, IRETURN]);
    assert_eq!(long.len(), 81);
    for (bytecode, runs) in [
        (&with_a_loop[..], true),
        // the tests have no table of classes to find the method of that constant in
        (&with_a_call_not_found[..], false),
        (&long[..], true),
    ] {
        let class = Calls::new();
        let loops = class.small_method(1, 1, "(I)I", &with_a_loop, Called::Static);
        class.compile(loops);
        let callee = class.small_method(1, 3, "(I)I", bytecode, Called::Static);
        //  0 iload_0, 1 invokestatic #3, 4 ireturn
        let code = [ILOAD_0, INVOKESTATIC, 0, 3, IRETURN];
        let caller = class.method(2, "(I)I", &code, Vec::new(), Called::Static);
        // the call is made by the function of the VM
        assert_eq!(
            made_of_the_caller(&class, caller),
            (1, 1, 1),
            "{bytecode:?}"
        );
        if !runs {
            continue;
        }
        class.compile(callee);
        let (ended, _, called) = run_the_calls(caller, |frame| frame.set_local(0, 5));
        assert!(ended.is_ok(), "{bytecode:?}: {ended:?}");
        assert!(called >= 1, "{bytecode:?}");
    }
}

#[test]
fn should_have_a_method_with_branches_inside_the_code_that_calls_it() {
    let class = Calls::new();
    // The larger of two `long`s and an `int`, with a local that is no argument:
    //  0 lload_0, lstore 5, 3 lload_0, lload_2, lcmp, 6 ifge 12, 9 lload_2, lstore 5,
    // 12 lload 5, 14 iload 4, 16 ifne 21, 19 lreturn, 20 nop, 21 iload 4, i2l, ladd, lreturn
    let largest = [
        LLOAD_0, LSTORE, 5, LLOAD_0, LLOAD_2, LCMP, IFGE, 0, 6, LLOAD_2, LSTORE, 5, LLOAD, 5,
        ILOAD, 4, IFNE, 0, 5, LRETURN, NOP, ILOAD, 4, I2L, LADD, LRETURN,
    ];
    class.small_method(7, 1, "(JJI)J", &largest, Called::Static);
    //  0 iload 4 (below the call), 2 lload_0, lload_2, iload 4, 6 invokestatic #1, 9 l2i,
    // iadd, ireturn
    let code = [
        ILOAD,
        4,
        LLOAD_0,
        LLOAD_2,
        ILOAD,
        4,
        INVOKESTATIC,
        0,
        1,
        L2I,
        IADD,
        IRETURN,
    ];
    let caller = class.method(2, "(JJI)I", &code, Vec::new(), Called::Static);
    assert_eq!(made_of_the_caller(&class, caller), (7, 0, 1));
    for (a, b) in [
        (1i64, 2i64),
        (2, 1),
        (-5_000_000_000, 7),
        (i64::MAX, i64::MIN),
    ] {
        for plus in [0, 1, -9] {
            let (ended, entered, called) = run_the_calls(caller, |frame| {
                frame.set_local(0, a);
                frame.set_local(2, b);
                frame.set_local(4, plus);
            });
            let sum = a.max(b).wrapping_add(i64::from(plus)) as i32;
            assert_eq!(ended, Ok(vec![sum.wrapping_add(plus)]), "{a} {b} {plus}");
            assert_eq!((entered, called), (1, 0), "{a} {b} {plus}");
        }
    }
}

#[test]
fn should_have_a_local_inside_at_the_block_after_a_goto() {
    let class = Calls::new();
    // The local 1 is set on the one way to 17, which the `goto` before it does not go:
    //  0 iload_0, 1 ifle 12, 4 iload_0, 5 iconst_2, 6 imul, 7 dup, 8 istore_1, 9 ifne 17,
    // 12 bipush 9, 14 goto 18, 17 iload_1, 18 ireturn
    let picks = [
        ILOAD_0, IFLE, 0, 11, ILOAD_0, ICONST_2, IMUL, DUP, ISTORE_1, IFNE, 0, 8, BIPUSH, 9, GOTO,
        0, 4, ILOAD_1, IRETURN,
    ];
    class.small_method(2, 1, "(I)I", &picks, Called::Static);
    let caller = class.method(2, "(I)I", &TWICE_AND_ONE, Vec::new(), Called::Static);
    assert_eq!(made_of_the_caller(&class, caller), (4, 0, 1));
    for (n, picked) in [(5, 10), (0, 9), (-4, 9)] {
        let (ended, entered, called) = run_the_calls(caller, |frame| frame.set_local(0, n));
        assert_eq!(
            (ended, entered, called),
            (Ok(vec![picked + 1]), 1, 0),
            "{n}"
        );
    }
}

#[test]
fn should_have_the_blocks_of_a_switch_inside_the_code_that_calls_it() {
    let class = Calls::new();
    //  0 iload_0, 1 tableswitch 0 to 1: 24 and 26, default 28, 24 iconst_5, ireturn,
    // 26 iload_0, ireturn, 28 bipush 9, ireturn
    let picks = [
        ILOAD_0,
        TABLESWITCH,
        0,
        0,
        0,
        0,
        0,
        27,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        1,
        0,
        0,
        0,
        23,
        0,
        0,
        0,
        25,
        ICONST_5,
        IRETURN,
        ILOAD_0,
        IRETURN,
        BIPUSH,
        9,
        IRETURN,
    ];
    class.small_method(1, 1, "(I)I", &picks, Called::Static);
    let caller = class.method(2, "(I)I", &TWICE_AND_ONE, Vec::new(), Called::Static);
    assert_eq!(made_of_the_caller(&class, caller), (4, 0, 1));
    for (n, picked) in [(0, 5), (1, 1), (2, 9), (-1, 9)] {
        let (ended, entered, called) = run_the_calls(caller, |frame| frame.set_local(0, n));
        assert_eq!(
            (ended, entered, called),
            (Ok(vec![picked + 1]), 1, 0),
            "{n}"
        );
    }
}

#[test]
fn should_make_the_call_when_a_method_inside_comes_to_a_block_that_never_ran() {
    let class = Calls::new();
    // As a method that checks its argument, and calls what no instruction has called yet where it
    // is wrong:  0 iload_0, 1 ifge 9, 4 iload_0, 5 invokestatic #7, 8 pop, 9 iload_0, ireturn
    let checks = [
        ILOAD_0,
        IFGE,
        0,
        8,
        ILOAD_0,
        INVOKESTATIC,
        0,
        7,
        POP,
        ILOAD_0,
        IRETURN,
    ];
    class.small_method(1, 1, "(I)I", &checks, Called::Static);
    class.constant(7, "(I)I", false);
    //  0 iload_0 (below the call), 1 iload_0, 2 invokestatic #1, 5 iadd, 6 return
    let caller = [ILOAD_0, ILOAD_0, INVOKESTATIC, 0, 1, IADD, RETURN];
    let both_ways = BothWays::of_a_class(&caller, Some(class.refs));
    assert_eq!(
        (both_ways.made.in_machine_code, both_ways.made.by_a_function),
        (4, 0)
    );
    let (_, _, stack) = both_ways.run(|frame| frame.set_local(0, 21));
    assert_eq!(stack, [Slot::Value(42)]);
    // the call is made from its start, with the argument that it had
    let frames = both_ways.frames_after_the_code(|frame| frame.set_local(0, -3));
    let [(pc, _, stack), (pc_of_the_method, arguments, _)] = &frames[..] else {
        panic!("the caller and the method: {frames:?}");
    };
    assert_eq!((*pc, *pc_of_the_method), (5, 0));
    assert_eq!(
        (&stack[..], &arguments[..]),
        (&[Slot::Value(-3)][..], &[Slot::Value(-3)][..])
    );
}

#[test]
fn should_have_a_small_method_that_calls_a_small_method_inside() {
    let class = Calls::new();
    class.small_method(1, 1, "(I)I", &TWICE, Called::Static);
    // a method that calls it:  0 iload_0, 1 invokestatic #1, 4 iconst_1, iadd, ireturn
    class.small_method(1, 3, "(I)I", &TWICE_AND_ONE, Called::Static);
    //  0 iload_0 (below the call), 1 iload_0, 2 invokestatic #3, 5 iadd, 6 ireturn
    let caller = class.method(
        2,
        "(I)I",
        &[ILOAD_0, ILOAD_0, INVOKESTATIC, 0, 3, IADD, IRETURN],
        Vec::new(),
        Called::Static,
    );
    // the call is among the instructions in machine code, and so is the call inside it
    assert_eq!(made_of_the_caller(&class, caller), (4, 0, 1));
    for n in [0, 7, -3, i32::MAX] {
        let (ended, entered, called) = run_the_calls(caller, |frame| frame.set_local(0, n));
        assert_eq!(ended, Ok(vec![n.wrapping_mul(3).wrapping_add(1)]), "{n}");
        // the code calls no code and does not leave
        assert_eq!((entered, called), (1, 0), "{n}");
    }
}

#[test]
fn should_give_a_method_inside_a_method_inside_its_arguments() {
    let class = Calls::new();
    //  0 lload_0, 1 iload_2, 2 i2l, 3 lsub, 4 lreturn: a `long` less an `int`
    let less = [LLOAD_0, ILOAD_2, I2L, LSUB, LRETURN];
    class.small_method(3, 1, "(JI)J", &less, Called::Static);
    //  0 iload_0, 1 i2l (below the call), 2 lload_1, 3 iload_0, 4 invokestatic #1, 7 lmul,
    //  8 lreturn: the `int` times what the first method gives
    let times = [
        ILOAD_0,
        I2L,
        LLOAD_1,
        ILOAD_0,
        INVOKESTATIC,
        0,
        1,
        LMUL,
        LRETURN,
    ];
    class.small_method(3, 3, "(IJ)J", &times, Called::Static);
    //  0 iload_0 (below the call), 1 iload_0, 2 lload_1, 3 invokestatic #3, 6 l2i, 7 iadd,
    //  8 ireturn
    let caller = class.method(
        2,
        "(IJ)I",
        &[
            ILOAD_0,
            ILOAD_0,
            LLOAD_1,
            INVOKESTATIC,
            0,
            3,
            L2I,
            IADD,
            IRETURN,
        ],
        Vec::new(),
        Called::Static,
    );
    assert_eq!(made_of_the_caller(&class, caller), (6, 0, 1));
    for (i, j) in [(3i32, 5_000_000_000i64), (-7, 11), (0, i64::MIN)] {
        let (ended, entered, called) = run_the_calls(caller, |frame| {
            frame.set_local(0, i);
            frame.set_local(1, j);
        });
        let times = i64::from(i).wrapping_mul(j.wrapping_sub(i64::from(i)));
        assert_eq!(ended, Ok(vec![i.wrapping_add(times as i32)]), "{i} {j}");
        assert_eq!((entered, called), (1, 0), "{i} {j}");
    }
}

#[test]
fn should_have_the_methods_of_a_call_on_an_object_inside_one_another() {
    let class = Calls::new();
    // a class with a field that the interpreter has found, by the constant 9
    let of_a_class = layout(990_350, 24, &[("Test", &[("number", "I")])]);
    let number = of_a_class.field("Test", "number").unwrap();
    class.refs.fields().note(9, number, false);
    let object = HEAP.create_instance(JavaInstance::new(of_a_class));
    // As a constructor and the one of its superclass:  0 return, which `invokespecial`
    // calls, and  0 aload_0, 1 invokespecial #1, 4 aload_0, 5 iload_1, 6 putfield #9, 9 return
    class.small_method(1, 1, "()V", &[RETURN], Called::OnAnObject);
    let sets = [
        ALOAD_0,
        INVOKESPECIAL,
        0,
        1,
        ALOAD_0,
        ILOAD_1,
        PUTFIELD,
        0,
        9,
        RETURN,
    ];
    class.small_method(2, 3, "(I)V", &sets, Called::OnAnObject);
    //  0 iload_1 (below the call), 1 aload_0, 2 iload_1, 3 invokespecial #3, 6 return
    let caller = [ILOAD_1, ALOAD_0, ILOAD_1, INVOKESPECIAL, 0, 3, RETURN];
    let both_ways = BothWays::of_a_class(&caller, Some(class.refs));
    assert_eq!(
        (both_ways.made.in_machine_code, both_ways.made.by_a_function),
        (4, 0)
    );
    let (_, _, stack) = both_ways.run(|frame| {
        frame.set_local_slot(0, Slot::Ref(object));
        frame.set_local(1, 77);
    });
    assert_eq!(stack, [Slot::Value(77)]);
    assert_eq!(HEAP.get_object_field_word(object, number.word).unwrap(), 77);
}

#[test]
fn should_make_the_call_of_the_code_when_a_method_inside_a_method_inside_fails_a_check() {
    let class = Calls::new();
    //  0 iload_0, 1 iload_1, 2 idiv, 3 ireturn
    let divides = [ILOAD_0, ILOAD_1, IDIV, IRETURN];
    class.small_method(2, 1, "(II)I", &divides, Called::Static);
    //  0 iload_1 (below the call), 1 iload_0, 2 iload_1, 3 invokestatic #1, 6 iadd, 7 ireturn
    let calls_it = [ILOAD_1, ILOAD_0, ILOAD_1, INVOKESTATIC, 0, 1, IADD, IRETURN];
    class.small_method(2, 3, "(II)I", &calls_it, Called::Static);
    //  0 iload_0 (below the call), 1 iload_0, 2 iload_1, 3 invokestatic #3, 6 iadd, 7 return
    let caller = [ILOAD_0, ILOAD_0, ILOAD_1, INVOKESTATIC, 0, 3, IADD, RETURN];
    let both_ways = BothWays::of_a_class(&caller, Some(class.refs));
    assert_eq!(
        (both_ways.made.in_machine_code, both_ways.made.by_a_function),
        (5, 0)
    );
    for (a, b) in [(100, 7), (-9, 2), (i32::MIN, -1)] {
        let (_, _, stack) = both_ways.run(|frame| {
            frame.set_local(0, a);
            frame.set_local(1, b);
        });
        let sum = a.wrapping_add(b).wrapping_add(a.wrapping_div(b));
        assert_eq!(stack, [Slot::Value(sum)], "{a} / {b}");
    }
    // For a division by zero in the method that is two calls deep, the code makes its own call:
    // the method that it calls is at its start, and makes the next call itself.
    let frames = both_ways.frames_after_the_code(|frame| {
        frame.set_local(0, 100);
        frame.set_local(1, 0);
    });
    let [(pc, _, stack), (pc_of_the_method, arguments, _)] = &frames[..] else {
        panic!("the caller and the method: {frames:?}");
    };
    assert_eq!((*pc, *pc_of_the_method), (6, 0));
    assert_eq!(stack, &[Slot::Value(100)]);
    assert_eq!(arguments, &[Slot::Value(100), Slot::Value(0)]);
}

#[test]
fn should_call_a_method_that_is_too_deep_or_too_long() {
    //  0 iload_0, 1 invokestatic #n, 4 ireturn, for the constant n
    let calls = |constant: u8| [ILOAD_0, INVOKESTATIC, 0, constant, IRETURN];
    // What the code makes of a caller of the method of the constant 3: the three counts of
    // its log.
    let made_of_a_caller = |class: &Calls| {
        let caller = class.method(2, "(I)I", &calls(3), Vec::new(), Called::Static);
        made_of_the_caller(class, caller)
    };

    // Eight methods inside one another are the most: the method of the constant 8 calls that of
    // 9, and so on up to 15, which calls the one that doubles.
    let class = Calls::new();
    class.small_method(1, 1, "(I)I", &TWICE, Called::Static);
    class.small_method(1, 15, "(I)I", &calls(1), Called::Static);
    for constant in (8..15).rev() {
        class.small_method(1, constant, "(I)I", &calls(constant + 1), Called::Static);
    }
    let of_a_caller = |index: u8, called: u8| {
        class.method(index, "(I)I", &calls(called), Vec::new(), Called::Static)
    };
    // nine deep: two of them are inside, and make the call of the third
    let caller = of_a_caller(2, 8);
    assert_eq!(made_of_the_caller(&class, caller), (1, 1, 1));
    let (ended, _, _) = run_the_calls(caller, |frame| frame.set_local(0, 21));
    assert_eq!(ended, Ok(vec![42]));
    // eight deep: it is no call
    let caller = of_a_caller(3, 9);
    assert_eq!(made_of_the_caller(&class, caller), (2, 0, 1));
    let (ended, entered, called) = run_the_calls(caller, |frame| frame.set_local(0, 21));
    assert_eq!((ended, entered, called), (Ok(vec![42]), 1, 0));

    // The methods of one call have 200 bytes together at the most. Three of 75 bytes are more:
    //  0 iload_0, 35 times iconst_1 and iadd, 71 invokestatic, 74 ireturn
    let long_and_calls = |constant: u8| {
        let mut long = vec![ILOAD_0];
        long.extend([ICONST_1, IADD].repeat(35));
        long.extend([INVOKESTATIC, 0, constant, IRETURN]);
        assert_eq!(long.len(), 75);
        long
    };
    let class = Calls::new();
    class.small_method(1, 8, "(I)I", &TWICE, Called::Static);
    class.small_method(1, 1, "(I)I", &long_and_calls(8), Called::Static);
    class.small_method(1, 4, "(I)I", &long_and_calls(1), Called::Static);
    class.small_method(1, 3, "(I)I", &long_and_calls(4), Called::Static);
    assert_eq!(made_of_a_caller(&class), (1, 1, 1));
    // with two of them the call is no call
    let caller = class.method(7, "(I)I", &calls(4), Vec::new(), Called::Static);
    assert_eq!(made_of_the_caller(&class, caller), (2, 0, 1));

    // What can fail may come after a write: the code makes the frame of the method there, if the
    // division fails. So it may after a call of a method that writes.
    let of_a_class = layout(990_351, 24, &[("Test", &[("number", "I")])]);
    let number = of_a_class.field("Test", "number").unwrap();
    //  0 aload_0, 1 iload_1, 2 putfield #9, 5 iconst_5, 6 iload_1, 7 idiv, 8 ireturn
    let writes_and_divides = [
        ALOAD_0, ILOAD_1, PUTFIELD, 0, 9, ICONST_5, ILOAD_1, IDIV, IRETURN,
    ];
    //  0 aload_0, 1 iload_1, 2 putfield #9, 5 iload_1, 6 invokestatic #1, 9 ireturn
    let writes_and_calls = [
        ALOAD_0,
        ILOAD_1,
        PUTFIELD,
        0,
        9,
        ILOAD_1,
        INVOKESTATIC,
        0,
        1,
        IRETURN,
    ];
    //  0 aload_0, 1 iload_1, 2 putfield #9, 5 return
    let writes = [ALOAD_0, ILOAD_1, PUTFIELD, 0, 9, RETURN];
    //  0 aload_0, 1 iload_1, 2 invokestatic #4, 5 iload_1, 6 iconst_1, 7 iadd, 8 ireturn, and
    // the same with a division
    let calls_and = |op: u8| {
        [
            ALOAD_0,
            ILOAD_1,
            INVOKESTATIC,
            0,
            4,
            ILOAD_1,
            ICONST_1,
            op,
            IRETURN,
        ]
    };
    //  0 iload_1 (below the call), 1 aload_0, 2 iload_1, 3 invokestatic #4, 6 ireturn
    let calls_and_returns = [ILOAD_1, ALOAD_0, ILOAD_1, INVOKESTATIC, 0, 4, IRETURN];
    let signature = "(Ljava/lang/Object;I)I";
    //  0 aload_0, 1 iload_1, 2 invokestatic #3, 5 ireturn
    let calls_the_third = [ALOAD_0, ILOAD_1, INVOKESTATIC, 0, 3, IRETURN];
    for (third, counts) in [
        (&writes_and_divides[..], (3, 0, 1)),
        (&calls_and(IDIV)[..], (3, 0, 1)),
        (&writes_and_calls[..], (3, 0, 1)),
        (&calls_and(IADD)[..], (3, 0, 1)),
        (&calls_and_returns[..], (3, 0, 1)),
    ] {
        let class = Calls::new();
        class.refs.fields().note(9, number, false);
        class.small_method(1, 1, "(I)I", &TWICE, Called::Static);
        class.small_method(2, 4, "(Ljava/lang/Object;I)V", &writes, Called::Static);
        class.small_method(2, 3, signature, third, Called::Static);
        let caller = class.method(2, signature, &calls_the_third, Vec::new(), Called::Static);
        assert_eq!(made_of_the_caller(&class, caller), counts, "{third:?}");
    }
}

#[test]
fn should_have_a_method_of_an_object_inside_that_does_not_look_at_the_object() {
    let class = Calls::new();
    //  0 iconst_5, 1 ireturn: a method of an object that does not look at the object
    class.small_method(1, 1, "()I", &[ICONST_5, IRETURN], Called::OnAnObject);
    //  0 iload_1 (below the call), 1 aload_0, 2 invokespecial #1, 5 return
    let caller = [ILOAD_1, ALOAD_0, INVOKESPECIAL, 0, 1, RETURN];
    let both_ways = BothWays::of_a_class(&caller, Some(class.refs));
    assert_eq!(
        (both_ways.made.in_machine_code, both_ways.made.by_a_function),
        (3, 0)
    );
    // on an object, the method is machine code of its caller
    let object = thrown();
    let (_, _, stack) = both_ways.run(|frame| {
        frame.set_local_slot(0, Slot::Ref(object));
        frame.set_local(1, 9);
    });
    assert_eq!(stack, [Slot::Value(9), Slot::Value(5)]);
}

#[test]
fn should_leave_at_a_call_that_the_machine_stack_has_no_room_for() {
    let class = Calls::new();
    let twice = class.method(1, "(I)I", &TWICE, Vec::new(), Called::Static);
    let caller = class.method(2, "(I)I", &TWICE_AND_ONE, Vec::new(), Called::Static);
    class.compile(twice);
    class.compile(caller);

    // a thread whose machine stack is used up, as far as the check tells
    let (size, limit) = (JavaThread::stack_size(), JavaThread::native_stack_limit());
    JavaThread::set_stack(size, usize::MAX);
    let run = std::panic::catch_unwind(AssertUnwindSafe(|| {
        run_the_calls(caller, |frame| frame.set_local(0, 21))
    }));
    JavaThread::set_stack(size, limit);

    // The frame of the method is made, and the code leaves with no call on the machine
    // stack: the loop enters the code of the method, and then that of the caller again.
    assert_eq!(run.unwrap(), (Ok(vec![43]), 3, 0));
}

#[test]
fn should_leave_when_the_code_that_it_called_leaves_before_its_return() {
    let class = Calls::new();
    // the method at the end has no code
    class.method(1, "(I)I", &TWICE, Vec::new(), Called::Static);
    let middle = class.method(2, "(I)I", &TWICE_AND_ONE, Vec::new(), Called::Static);
    //  0 iload_0, 1 invokestatic #2, 4 iconst_3, iadd, ireturn
    let code = [ILOAD_0, INVOKESTATIC, 0, 2, ICONST_3, IADD, IRETURN];
    let caller = class.method(3, "(I)I", &code, Vec::new(), Called::Static);
    class.compile(middle);
    class.compile(caller);

    // The code of the caller calls the code of the method in the middle, which leaves at
    // its own call. Then the caller leaves too, with the three frames as they are. The loop
    // interprets the method on top, and enters each of the two again after its call.
    let (ended, entered, called) = run_the_calls(caller, |frame| frame.set_local(0, 5));
    assert_eq!((ended, entered, called), (Ok(vec![14]), 3, 1));
}

#[test]
fn should_call_a_method_that_calls_itself() {
    let class = Calls::new();
    //  0 iload_0, 1 ifgt 6, 4 iconst_0, ireturn
    //  6 iload_0, iload_0, iconst_1, isub, 10 invokestatic #1, 13 iadd, ireturn
    let code = [
        ILOAD_0,
        IFGT,
        0,
        5,
        ICONST_0,
        IRETURN,
        ILOAD_0,
        ILOAD_0,
        ICONST_1,
        ISUB,
        INVOKESTATIC,
        0,
        1,
        IADD,
        IRETURN,
    ];
    let sum = class.method(1, "(I)I", &code, Vec::new(), Called::Static);
    class.compile(sum);

    for n in [0, 1, 7, 100] {
        let (ended, entered, called) = run_the_calls(sum, |frame| frame.set_local(0, n));
        assert_eq!(ended, Ok(vec![n * (n + 1) / 2]), "{n}");
        // a frame of code on the machine stack for each frame of the method, but the first
        assert_eq!((entered, called), (1, n as usize), "{n}");
    }
}

#[test]
fn should_hand_each_argument_to_the_method_as_what_it_is() {
    let class = Calls::new();
    // a `long`, a reference and an `int`: the method gives back the `long` and the `int`
    // as one number, if the reference is the one that it got
    //  0 aload_2, 1 ifnull 9
    //  4 lload_0, iload_3, i2l, ladd, lreturn
    //  9 lconst_0, lreturn
    let code = [
        ALOAD_2, IFNULL, 0, 8, LLOAD_0, ILOAD_3, I2L, LADD, LRETURN, LCONST_0, LRETURN,
    ];
    let adds = class.method(
        1,
        "(JLjava/lang/Object;I)J",
        &code,
        Vec::new(),
        Called::Static,
    );
    //  0 lload_0, aload_2, iload_3, 3 invokestatic #1, 6 lreturn
    let code = [LLOAD_0, ALOAD_2, ILOAD_3, INVOKESTATIC, 0, 1, LRETURN];
    let caller = class.method(
        2,
        "(JLjava/lang/Object;I)J",
        &code,
        Vec::new(),
        Called::Static,
    );
    // the object that a method is called on is its first local, by `invokespecial`
    //  0 aload_0, areturn
    let itself = class.method(
        3,
        "()Ljava/lang/Object;",
        &[ALOAD_0, ARETURN],
        Vec::new(),
        Called::OnAnObject,
    );
    //  0 aload_0, 1 invokespecial #3, 4 areturn
    let code = [ALOAD_0, INVOKESPECIAL, 0, 3, ARETURN];
    let asks = class.method(
        4,
        "()Ljava/lang/Object;",
        &code,
        Vec::new(),
        Called::OnAnObject,
    );
    for method in [adds, caller, itself] {
        class.compile(method);
    }
    assert_eq!(class.compile(asks).by_a_function, 1);

    let object = thrown();
    let number = 5_000_000_000i64;
    let (ended, entered, called) = run_the_calls(caller, |frame| {
        frame.set_local(0, number);
        frame.set_local(2, Slot::Ref(object));
        frame.set_local(3, 7);
    });
    // what a run returns has the upper half of a `long` first
    let sum = number + 7;
    assert_eq!(ended, Ok(vec![(sum >> 32) as i32, sum as i32]));
    assert_eq!((entered, called), (1, 1));

    let on_the_object = |frame: &mut StackFrame| frame.set_local(0, Slot::Ref(object));
    let (ended, entered, called) = run_the_calls(asks, on_the_object);
    assert_eq!((ended, entered, called), (Ok(vec![object]), 1, 1));
}

#[test]
fn should_leave_when_the_method_that_it_called_throws() {
    let class = Calls::new();
    //  0 aload_0, athrow
    let throws = class.method(
        1,
        "(Ljava/lang/Object;)I",
        &[ALOAD_0, ATHROW],
        Vec::new(),
        Called::Static,
    );
    //  0 aload_0, 1 invokestatic #1, 4 ireturn
    //  5 pop, bipush 7, ireturn           ← the handler
    let code = [
        ALOAD_0,
        INVOKESTATIC,
        0,
        1,
        IRETURN,
        POP,
        BIPUSH,
        7,
        IRETURN,
    ];
    let catches = class.method(
        2,
        "(Ljava/lang/Object;)I",
        &code,
        vec![handler(0, 4, 5)],
        Called::Static,
    );
    // the same with no handler: the exception ends the run
    let code = [ALOAD_0, INVOKESTATIC, 0, 1, IRETURN];
    let passes = class.method(
        3,
        "(Ljava/lang/Object;)I",
        &code,
        Vec::new(),
        Called::Static,
    );
    for method in [throws, catches, passes] {
        class.compile(method);
    }

    let exception = thrown();
    let with_the_exception = |frame: &mut StackFrame| frame.set_local(0, Slot::Ref(exception));
    // The code of the method leaves with its frame gone, and the caller is at its handler:
    // the code of the caller leaves, and the loop enters it again there.
    let (ended, entered, called) = run_the_calls(catches, with_the_exception);
    assert_eq!((ended, entered, called), (Ok(vec![7]), 2, 1));

    let (ended, entered, called) = run_the_calls(passes, with_the_exception);
    assert!(ended.is_err());
    assert_eq!((entered, called), (1, 1));
}

#[test]
fn should_leave_a_call_that_is_not_of_a_method_with_a_frame_of_its_own_to_the_handler() {
    let class = Calls::new();
    class.method(1, "(I)I", &TWICE, Vec::new(), Called::Synchronized);
    class.method(2, "(I)I", &[], Vec::new(), Called::Native);
    // the constant 3 was read by no instruction, and the class keeps nothing for it
    for index in [1, 2, 3] {
        let code = [ILOAD_0, INVOKESTATIC, 0, index, IRETURN];
        let caller = class.method(index + 8, "(I)I", &code, Vec::new(), Called::Static);
        let made = class.compile(caller);
        assert_eq!((made.by_a_function, made.by_the_handler), (0, 2), "{index}");
    }
    // `invokespecial` by a constant that only `invokestatic` found a method for
    let code = [ALOAD_0, ILOAD_1, INVOKESPECIAL, 0, 9, IRETURN];
    let caller = class.method(7, "(I)I", &code, Vec::new(), Called::OnAnObject);
    assert_eq!(class.compile(caller).by_a_function, 0);
}

/// An object of a class of its own, which no table of classes has: `number` tells the class
/// from the others of the tests.
fn object_of_a_class(number: usize) -> i32 {
    let of_the_class = layout(990_300 + number, 16, &[("java/lang/Object", &[])]);
    HEAP.create_instance(JavaInstance::new(of_the_class))
}

/// A class of [`Calls`] with the method `value()I`, which the classes of three objects each
/// have as their own, by the constant 5 for `invokevirtual` and by the constant 6 for
/// `invokeinterface`: the method of the first object gives 1, and so on. Each has code.
/// Returns the class with the three objects.
fn class_with_three_classes_of_objects() -> (Calls, [i32; 3]) {
    let class = Calls::new();
    let objects = [1, 2, 3].map(object_of_a_class);
    for (object, value) in objects.iter().zip([ICONST_1, ICONST_2, ICONST_3]) {
        for constant in [(5, false), (6, true)] {
            let code = [value, IRETURN];
            let method =
                class.method_of_the_class_of(*object, constant, "()I", &code, Called::OnAnObject);
            class.compile(method);
        }
    }
    (class, objects)
}

///  0 aload_0, 1 invokevirtual #5, 4 bipush 10, iadd, ireturn
const VALUE_AND_TEN: [u8; 8] = [ALOAD_0, INVOKEVIRTUAL, 0, 5, BIPUSH, 10, IADD, IRETURN];

///  0 aload_0, 1 invokeinterface #6 1 0, 6 bipush 10, iadd, ireturn
const VALUE_BY_THE_INTERFACE_AND_TEN: [u8; 10] = [
    ALOAD_0,
    INVOKEINTERFACE,
    0,
    6,
    1,
    0,
    BIPUSH,
    10,
    IADD,
    IRETURN,
];

#[test]
fn should_call_the_code_of_the_method_that_the_class_of_the_object_has() {
    let (class, objects) = class_with_three_classes_of_objects();
    let signature = "(Ljava/lang/Object;)I";
    let virtual_caller = class.method(1, signature, &VALUE_AND_TEN, Vec::new(), Called::Static);
    let interface_caller = class.method(
        2,
        signature,
        &VALUE_BY_THE_INTERFACE_AND_TEN,
        Vec::new(),
        Called::Static,
    );
    for caller in [virtual_caller, interface_caller] {
        let made = class.compile(caller);
        // the call by a function of the VM, and the return by the handler
        assert_eq!((made.by_a_function, made.by_the_handler), (1, 1));

        // An object of the first class, of the second, and of a third, which the constant
        // keeps apart from the two at hand: the code calls the code of the method of each.
        for (object, value) in objects.iter().zip([1, 2, 3]) {
            let on_the_object = |frame: &mut StackFrame| frame.set_local(0, Slot::Ref(*object));
            let (ended, entered, called) = run_the_calls(caller, on_the_object);
            assert_eq!(ended, Ok(vec![value + 10]), "{value}");
            assert_eq!((entered, called), (1, 1), "{value}");
        }
    }
}

#[test]
fn should_have_the_small_method_of_the_one_class_inside_a_call_on_an_object() {
    let signature = "(Ljava/lang/Object;)I";
    let callers: [((u8, bool), &[u8]); 2] = [
        ((5, false), &VALUE_AND_TEN),
        ((6, true), &VALUE_BY_THE_INTERFACE_AND_TEN),
    ];
    for (constant, bytecode) in callers {
        let class = Calls::new();
        let [met, other] = [31, 32].map(object_of_a_class);
        // the instruction has met objects of one class, whose method is a small one
        let value = [ICONST_1, IRETURN];
        class.small_method_of_the_class_of(1, met, constant, "()I", &value);
        let caller = class.method(1, signature, bytecode, Vec::new(), Called::Static);
        // the call is counted with those by a function: for another object it is one
        let made = class.compile(caller);
        assert_eq!((made.by_a_function, made.by_the_handler), (1, 1));

        // on an object of that class the code has the method in itself: it calls no code
        let on_it = |frame: &mut StackFrame| frame.set_local(0, Slot::Ref(met));
        let (ended, entered, called) = run_the_calls(caller, on_it);
        assert_eq!(ended, Ok(vec![11]), "{constant:?}");
        assert_eq!((entered, called), (1, 0), "{constant:?}");

        // An object of another class, which the instruction meets after the code was made:
        // the code calls the method of that class, by the function of the VM.
        let method = class.method_of_the_class_of(
            other,
            constant,
            "()I",
            &[ICONST_2, IRETURN],
            Called::OnAnObject,
        );
        class.compile(method);
        let on_the_other = |frame: &mut StackFrame| frame.set_local(0, Slot::Ref(other));
        let (ended, entered, called) = run_the_calls(caller, on_the_other);
        assert_eq!(ended, Ok(vec![12]), "{constant:?}");
        assert_eq!((entered, called), (1, 1), "{constant:?}");
        // and the first object is still served by the code itself
        let (ended, _, called) = run_the_calls(caller, on_it);
        assert_eq!((ended, called), (Ok(vec![11]), 0), "{constant:?}");
    }
}

#[test]
fn should_have_the_small_methods_of_two_classes_inside_a_call_on_an_object() {
    let signature = "(Ljava/lang/Object;)I";
    let callers: [((u8, bool), &[u8]); 2] = [
        ((5, false), &VALUE_AND_TEN),
        ((6, true), &VALUE_BY_THE_INTERFACE_AND_TEN),
    ];
    for (constant, bytecode) in callers {
        let class = Calls::new();
        let [first, second, third] = [41, 42, 43].map(object_of_a_class);
        // The instruction has met objects of two classes. The method of the first is a
        // small one, and so is that of the second, which gives another value.
        class.small_method_of_the_class_of(1, first, constant, "()I", &[ICONST_1, IRETURN]);
        class.small_method_of_the_class_of(1, second, constant, "()I", &[ICONST_2, IRETURN]);
        let caller = class.method(1, signature, bytecode, Vec::new(), Called::Static);
        class.compile(caller);

        // on an object of either class the code has the method in itself
        for (object, value) in [(first, 11), (second, 12), (first, 11)] {
            let on_it = |frame: &mut StackFrame| frame.set_local(0, Slot::Ref(object));
            let (ended, entered, called) = run_the_calls(caller, on_it);
            assert_eq!(ended, Ok(vec![value]), "{constant:?}");
            assert_eq!((entered, called), (1, 0), "{constant:?}");
        }

        // what code that is made now calls by itself: the same, until the instruction meets a class
        let called_now = || {
            let blocks = blocks_of(caller);
            let refs = caller.refs();
            super::translate::called_in(caller.code(), &blocks, refs)
        };
        let of_two_classes = called_now();
        assert_eq!(called_now(), of_two_classes);

        // an object of a third class, which the instruction meets after the code was made,
        // has its method called
        let method = class.method_of_the_class_of(
            third,
            constant,
            "()I",
            &[ICONST_3, IRETURN],
            Called::OnAnObject,
        );
        class.compile(method);
        let on_the_third = |frame: &mut StackFrame| frame.set_local(0, Slot::Ref(third));
        let (ended, entered, called) = run_the_calls(caller, on_the_third);
        assert_eq!(ended, Ok(vec![13]), "{constant:?}");
        assert_eq!((entered, called), (1, 1), "{constant:?}");

        assert_ne!(called_now(), of_two_classes, "{constant:?}");

        // Code that is made when the instruction has met three classes has no method
        // inside: each call is made.
        let later = class.method(2, signature, bytecode, Vec::new(), Called::Static);
        class.compile(later);
        let on_the_first = |frame: &mut StackFrame| frame.set_local(0, Slot::Ref(first));
        let (ended, _, _) = run_the_calls(later, on_the_first);
        assert_eq!(ended, Ok(vec![11]), "{constant:?}");
    }
}

#[test]
fn should_take_what_a_call_on_an_object_returns_whichever_way_it_is_made() {
    let class = Calls::new();
    let [met, other] = [61, 62].map(object_of_a_class);
    let (wide, reference, nothing) = ((5, false), (6, false), (7, false));
    // The methods of the class that the calls have met are small ones: a `long` of its two
    // arguments, the object itself, and nothing.
    let sum = [LLOAD_1, ILOAD_3, I2L, LADD, LRETURN];
    class.small_method_of_the_class_of(4, met, wide, "(JI)J", &sum);
    let itself = [ALOAD_0, ARETURN];
    class.small_method_of_the_class_of(1, met, reference, "()Ljava/lang/Object;", &itself);
    class.small_method_of_the_class_of(1, met, nothing, "()V", &[RETURN]);
    //  0 iload_3 (below the calls), 1 aload_0, 2 lload_1, 3 iload_3, 4 invokevirtual #5,
    //  7 l2i, 8 iadd, 9 aload_0, 10 invokevirtual #6, 13 astore 5, 15 aload_0,
    // 16 invokevirtual #7, 19 aload 5, 21 aload_0, 22 if_acmpne 29, 25 sipush 1000, 28 iadd,
    // 29 ireturn
    let caller = class.method(
        1,
        "(Ljava/lang/Object;JI)I",
        &[
            ILOAD_3,
            ALOAD_0,
            LLOAD_1,
            ILOAD_3,
            INVOKEVIRTUAL,
            0,
            5,
            L2I,
            IADD,
            ALOAD_0,
            INVOKEVIRTUAL,
            0,
            6,
            ASTORE,
            5,
            ALOAD_0,
            INVOKEVIRTUAL,
            0,
            7,
            ALOAD,
            5,
            ALOAD_0,
            IF_ACMPNE,
            0,
            7,
            SIPUSH,
            3,
            232,
            IADD,
            IRETURN,
        ],
        Vec::new(),
        Called::Static,
    );
    class.compile(caller);
    let on = |object: i32| {
        move |frame: &mut StackFrame| {
            frame.set_local_slot(0, Slot::Ref(object));
            frame.set_local(1, 5_000_000_000i64);
            frame.set_local(3, 7);
            frame.set_local_slot(5, Slot::Ref(0));
        }
    };

    // On an object of that class the code calls nothing: 7, the low half of 5,000,000,007,
    // and 1,000 for the object that came back.
    let (ended, entered, called) = run_the_calls(caller, on(met));
    assert_eq!(ended, Ok(vec![7 + 5_000_000_007i64 as i32 + 1_000]));
    assert_eq!((entered, called), (1, 0));

    // The methods of another class, which the calls meet after the code was made, are
    // called: the first argument, null, and nothing. What they return is in the frame, and
    // the code goes on with it as with what a method inside returns.
    for (constant, descriptor, bytecode) in [
        (wide, "(JI)J", &[LLOAD_1, LRETURN][..]),
        (
            reference,
            "()Ljava/lang/Object;",
            &[ACONST_NULL, ARETURN][..],
        ),
        (nothing, "()V", &[RETURN][..]),
    ] {
        let what = Called::OnAnObject;
        let method = class.method_of_the_class_of(other, constant, descriptor, bytecode, what);
        class.compile(method);
    }
    let (ended, entered, called) = run_the_calls(caller, on(other));
    assert_eq!(ended, Ok(vec![7 + 5_000_000_000i64 as i32]));
    assert_eq!((entered, called), (1, 3));
    // and the object of the first class is served by the code itself as before
    let (ended, _, called) = run_the_calls(caller, on(met));
    assert_eq!(ended, Ok(vec![7 + 5_000_000_007i64 as i32 + 1_000]));
    assert_eq!(called, 0);
}

#[test]
fn should_have_what_the_method_of_a_class_calls_inside_a_call_on_an_object() {
    let signature = "(Ljava/lang/Object;)I";
    let callers: [((u8, bool), &[u8]); 2] = [
        ((5, false), &VALUE_AND_TEN),
        ((6, true), &VALUE_BY_THE_INTERFACE_AND_TEN),
    ];
    for (constant, bytecode) in callers {
        let class = Calls::new();
        let object = object_of_a_class(71);
        class.small_method(1, 1, "(I)I", &TWICE, Called::Static);
        // As the method of the class of a lambda, which calls the method with the body:
        //  0 iconst_3, 1 invokestatic #1, 4 ireturn
        let calls = [ICONST_3, INVOKESTATIC, 0, 1, IRETURN];
        class.small_method_of_the_class_of(1, object, constant, "()I", &calls);
        let caller = class.method(2, signature, bytecode, Vec::new(), Called::Static);
        class.compile(caller);

        // the code calls no code: the method of the class and what it calls are inside
        let on_it = |frame: &mut StackFrame| frame.set_local(0, Slot::Ref(object));
        let (ended, entered, called) = run_the_calls(caller, on_it);
        assert_eq!(ended, Ok(vec![16]), "{constant:?}");
        assert_eq!((entered, called), (1, 0), "{constant:?}");
    }
}

#[test]
fn should_write_every_field_of_the_object_of_a_method_inside() {
    let class = Calls::new();
    // a class with two fields that the interpreter has found, by the constants 9 and 10
    let of_a_class = layout(990_360, 32, &[("Test", &[("x", "I"), ("y", "J")])]);
    let [x, y] = ["x", "y"].map(|name| of_a_class.field("Test", name).unwrap());
    class.refs.fields().note(9, x, false);
    class.refs.fields().note(10, y, false);
    let object = HEAP.create_instance(JavaInstance::new(of_a_class));
    // As a constructor: the object is no null, so no write after the first can fail.
    //  0 aload_0, 1 iload_1, 2 putfield #9, 5 aload_0, 6 lload_2, 7 putfield #10, 10 return
    let sets = [
        ALOAD_0, ILOAD_1, PUTFIELD, 0, 9, ALOAD_0, LLOAD_2, PUTFIELD, 0, 10, RETURN,
    ];
    class.small_method(4, 3, "(IJ)V", &sets, Called::OnAnObject);
    // And one that writes the fields of another object, which could be null for the second: the code
    // makes the frame of the method then.
    //  0 aload_1, 1 iconst_1, 2 putfield #9, 5 aload_2, 6 iconst_1, 7 putfield #9, 10 return
    let sets_two = [
        ALOAD_1, ICONST_1, PUTFIELD, 0, 9, ALOAD_2, ICONST_1, PUTFIELD, 0, 9, RETURN,
    ];
    class.small_method(3, 4, "(LA;LA;)V", &sets_two, Called::OnAnObject);

    //  0 aload_0, 1 iload_1, 2 lload_2, 3 invokespecial #3, 6 return
    let caller = [ALOAD_0, ILOAD_1, LLOAD_2, INVOKESPECIAL, 0, 3, RETURN];
    let both_ways = BothWays::of_a_class(&caller, Some(class.refs));
    assert_eq!(
        (both_ways.made.in_machine_code, both_ways.made.by_a_function),
        (4, 0)
    );
    both_ways.run(|frame| {
        frame.set_local_slot(0, Slot::Ref(object));
        frame.set_local(1, 77);
        frame.set_local(2, -5_000_000_000i64);
    });
    assert_eq!(HEAP.get_object_field_word(object, x.word).unwrap(), 77);
    let wide = HEAP.get_object_field_word(object, y.word).unwrap();
    assert_eq!(wide as i64, -5_000_000_000);

    let caller = [ALOAD_0, ALOAD_0, ALOAD_0, INVOKESPECIAL, 0, 4, RETURN];
    let made = BothWays::of_a_class(&caller, Some(class.refs)).made;
    assert_eq!((made.in_machine_code, made.by_a_function), (4, 0));
}

/// The frames of a run that `method` starts, as `set_up` leaves its locals, where its code left: the
/// frame is in the memory of the thread, as the code makes no frame above any other.
fn frames_where_the_code_left(
    method: &'static FrameMethod,
    set_up: impl Fn(&mut StackFrame),
) -> Vec<Frame> {
    let mut frames = StackFrames::new_segment();
    set_up(frames.new_frame_of(method, &[], &[]).unwrap());
    entered_once(&mut frames).unwrap();
    state(&frames)
}

/// The frames of such a run where the interpreter gets to the instruction at `pc` with `count`
/// frames.
fn frames_of_the_interpreter_at(
    method: &'static FrameMethod,
    set_up: impl Fn(&mut StackFrame),
    (count, pc): (usize, usize),
) -> Vec<Frame> {
    let mut frames = StackFrames::new_segment();
    set_up(frames.new_frame_of(method, &[], &[]).unwrap());
    while frames.iter().count() != count || frames.last().unwrap().pc() != pc {
        interpreted(&mut frames, 1).unwrap();
        assert!(!frames.is_empty(), "the run does not get there");
    }
    state(&frames)
}

#[test]
fn should_make_the_frames_of_the_methods_inside_where_a_check_fails_after_a_write() {
    let class = Calls::new();
    let of_a_class = layout(990_372, 24, &[("Test", &[("number", "I")])]);
    let number = of_a_class.field("Test", "number").unwrap();
    class.refs.fields().note(9, number, false);
    let object = HEAP.create_instance(JavaInstance::new(of_a_class));

    // With a local that is never written, and a `long` and a reference in others:
    //  0 aload_0, 1 iload_1, 2 putfield #9, 5 aload_0, 6 astore 5, 8 iconst_5, 9 iload_1, 10 idiv,
    // 11 ireturn
    let divides = [
        ALOAD_0, ILOAD_1, PUTFIELD, 0, 9, ALOAD_0, ASTORE, 5, ICONST_5, ILOAD_1, IDIV, IRETURN,
    ];
    let signature = "(Ljava/lang/Object;IJ)I";
    class.small_method(6, 3, signature, &divides, Called::Static);
    //  0 iload_1 (below the call), 1 aload_0, 2 iload_1, 3 lload_2, 4 invokestatic #3, 7 iadd,
    //  8 ireturn
    let calls_it = [
        ILOAD_1,
        ALOAD_0,
        ILOAD_1,
        LLOAD_2,
        INVOKESTATIC,
        0,
        3,
        IADD,
        IRETURN,
    ];
    class.small_method(4, 4, signature, &calls_it, Called::Static);
    //  0 aload_0 (below the call), 1 aload_0, 2 iload_1, 3 lload_2, 4 invokestatic #4, 7 swap, 8 pop,
    //  9 ireturn
    let code = [
        ALOAD_0,
        ALOAD_0,
        ILOAD_1,
        LLOAD_2,
        INVOKESTATIC,
        0,
        4,
        SWAP,
        POP,
        IRETURN,
    ];
    let caller = class.method(2, signature, &code, Vec::new(), Called::Static);
    // the call is one of the instructions in machine code
    assert_eq!(made_of_the_caller(&class, caller), (7, 0, 1));
    let with = |by: i32| {
        move |frame: &mut StackFrame| {
            frame.set_local_slot(0, Slot::Ref(object));
            frame.set_local(1, by);
            frame.set_local(2, -5_000_000_000i64);
        }
    };
    let (ended, _, _) = run_the_calls(caller, with(2));
    assert_eq!(ended, Ok(vec![4]));

    // By zero, the method is at its division with a frame of its own, and so is the one that calls
    // it: each slot of the three frames is what the interpreter has there.
    let by_the_code = frames_where_the_code_left(caller, with(0));
    let by_the_interpreter = frames_of_the_interpreter_at(caller, with(0), (3, 10));
    assert_eq!(by_the_code, by_the_interpreter);
    assert_eq!(HEAP.get_object_field_word(object, number.word).unwrap(), 0);

    // With no room for the frames, the call is made before anything is written.
    JavaThread::set_stack(0, usize::MAX);
    let (ended, _) = run_the_calls_by_code(caller, with(2));
    JavaThread::set_stack(0, 0);
    assert_eq!(ended, Ok(vec![4]));
}

#[test]
fn should_make_a_call_in_the_frame_of_a_method_inside() {
    let class = Calls::new();
    // a method with a loop is never inside:
    //  0 iinc 0 -1, 3 iload_0, 4 ifgt 0, 7 iload_0, 8 ireturn
    let counts_down = [IINC, 0, 0xff, ILOAD_0, IFGT, 0xff, 0xfc, ILOAD_0, IRETURN];
    let loops = class.small_method(1, 1, "(I)I", &counts_down, Called::Static);
    //  0 iload_0 (below the call), 1 iload_0, 2 invokestatic #1, 5 isub, 6 ireturn
    let calls_it = [ILOAD_0, ILOAD_0, INVOKESTATIC, 0, 1, ISUB, IRETURN];
    class.small_method(1, 3, "(I)I", &calls_it, Called::Static);
    //  0 iload_0 (below the call), 1 iload_0, 2 invokestatic #3, 5 imul, 6 ireturn
    let code = [ILOAD_0, ILOAD_0, INVOKESTATIC, 0, 3, IMUL, IRETURN];
    let caller = class.method(2, "(I)I", &code, Vec::new(), Called::Static);
    assert_eq!(made_of_the_caller(&class, caller), (3, 1, 1));
    let of_7 = |frame: &mut StackFrame| frame.set_local(0, 7);

    // the method with the loop has no code: the code leaves with the three frames
    let by_the_code = frames_where_the_code_left(caller, of_7);
    let by_the_interpreter = frames_of_the_interpreter_at(caller, of_7, (3, 0));
    assert_eq!(by_the_code, by_the_interpreter);

    // and with code it is called, and the code goes on after the call
    class.compile(loops);
    assert_eq!(run_the_calls(caller, of_7).0, Ok(vec![49]));
    assert_eq!(run_the_calls_by_code(caller, of_7), (Ok(vec![49]), 0));
}

#[test]
fn should_ask_an_object_that_was_found_for_no_more_than_it_has() {
    let class = Calls::new();
    let of_two_fields = layout(990_370, 32, &[("Test", &[("x", "I"), ("y", "I")])]);
    let of_one_field = layout(990_371, 24, &[("Test", &[("x", "I")])]);
    let [x, y] = ["x", "y"].map(|name| of_two_fields.field("Test", name).unwrap());
    class.refs.fields().note(9, x, false);
    class.refs.fields().note(10, y, false);
    let [two, one, another] = [of_two_fields, of_one_field, of_two_fields]
        .map(|layout| HEAP.create_instance(JavaInstance::new(layout)));
    for (object, value) in [(two, 70), (one, 80), (another, 90)] {
        HEAP.set_object_field_word(object, x.word, value).unwrap();
    }
    HEAP.set_object_field_word(two, y.word, 71).unwrap();

    //  0 aload_0, 1 getfield #9, 4 aload_0, 5 getfield #10, 8 aload_1, 9 astore_0,
    // 10 aload_0, 11 getfield #9, 14 return
    let code = [
        ALOAD_0, GETFIELD, 0, 9, ALOAD_0, GETFIELD, 0, 10, ALOAD_1, ASTORE_0, ALOAD_0, GETFIELD,
        0, 9, RETURN,
    ];
    let both_ways = BothWays::of_a_class(&code, Some(class.refs));
    let on = |object: i32| {
        move |frame: &mut StackFrame| {
            frame.set_local(0, Slot::Ref(object));
            frame.set_local(1, Slot::Ref(another));
        }
    };
    // the local is another object at the last read
    let (_, _, stack) = both_ways.run(on(two));
    assert_eq!(stack, [70, 71, 90].map(Slot::Value));
    // An object that has the first field and not the second: that it was found for the first is
    // not enough, and the code leaves at the second.
    let (pc, _, stack) = both_ways.run_the_code(on(one));
    assert_eq!((pc, stack), (5, vec![Slot::Value(80), Slot::Ref(one)]));
}

#[test]
fn should_have_only_the_small_method_inside_where_the_other_class_has_a_large_one() {
    let class = Calls::new();
    let [small, large] = [51, 52].map(object_of_a_class);
    let constant = (5, false);
    class.small_method_of_the_class_of(1, small, constant, "()I", &[ICONST_1, IRETURN]);
    // of more bytes than a small one has
    let mut long = vec![ICONST_2];
    long.extend([NOP].repeat(80));
    long.push(IRETURN);
    let method = class.small_method_of_the_class_of(1, large, constant, "()I", &long);
    class.compile(method);
    let signature = "(Ljava/lang/Object;)I";
    let caller = class.method(1, signature, &VALUE_AND_TEN, Vec::new(), Called::Static);
    class.compile(caller);

    let on_the_small = |frame: &mut StackFrame| frame.set_local(0, Slot::Ref(small));
    let (ended, entered, called) = run_the_calls(caller, on_the_small);
    assert_eq!((ended, entered, called), (Ok(vec![11]), 1, 0));
    // the large method is called
    let on_the_large = |frame: &mut StackFrame| frame.set_local(0, Slot::Ref(large));
    let (ended, entered, called) = run_the_calls(caller, on_the_large);
    assert_eq!((ended, entered, called), (Ok(vec![12]), 1, 1));
}

#[test]
fn should_read_a_field_of_the_object_by_a_method_inside_a_call_on_it() {
    let class = Calls::new();
    // a class with a field that the interpreter has found, by the constant 9
    let of_a_class = layout(990_340, 24, &[("Test", &[("number", "I")])]);
    let number = of_a_class.field("Test", "number").unwrap();
    class.refs.fields().note(9, number, false);
    let object = HEAP.create_instance(JavaInstance::new(of_a_class));
    HEAP.set_object_field_word(object, number.word, 4_321)
        .unwrap();
    //  0 aload_0, 1 getfield #9, 4 ireturn
    let getter = [ALOAD_0, GETFIELD, 0, 9, IRETURN];
    class.small_method_of_the_class_of(1, object, (5, false), "()I", &getter);

    //  0 iload_1 (below the call), 1 aload_0, 2 invokevirtual #5, 5 iadd, 6 return
    let caller = [ILOAD_1, ALOAD_0, INVOKEVIRTUAL, 0, 5, IADD, RETURN];
    let both_ways = BothWays::of_a_class(&caller, Some(class.refs));
    let (_, _, stack) = both_ways.run(|frame| {
        frame.set_local_slot(0, Slot::Ref(object));
        frame.set_local(1, 9);
    });
    assert_eq!(stack, [Slot::Value(4_330)]);
}

#[test]
fn should_hand_the_object_and_each_argument_to_its_method_as_what_it_is() {
    let class = Calls::new();
    let object = object_of_a_class(4);
    // The object, a `long`, a reference and an `int`: the method gives back the `long` and
    // the `int` as one number, if the reference is the object that it is called on.
    //  0 aload_0, aload_3, 2 if_acmpne 12
    //  5 lload_1, iload 4, i2l, ladd, lreturn
    // 12 lconst_0, lreturn
    let code = [
        ALOAD_0, ALOAD_3, IF_ACMPNE, 0, 10, LLOAD_1, ILOAD, 4, I2L, LADD, LRETURN, NOP, LCONST_0,
        LRETURN,
    ];
    let signature = "(JLjava/lang/Object;I)J";
    let adds =
        class.method_of_the_class_of(object, (5, false), signature, &code, Called::OnAnObject);
    //  0 aload_0, lload_1, aload_0, iload 4, 5 invokevirtual #5, 8 lreturn
    let code = [
        ALOAD_0,
        LLOAD_1,
        ALOAD_0,
        ILOAD,
        4,
        INVOKEVIRTUAL,
        0,
        5,
        LRETURN,
    ];
    let caller = class.method(1, signature, &code, Vec::new(), Called::OnAnObject);
    class.compile(adds);
    assert_eq!(class.compile(caller).by_a_function, 1);

    let number = 5_000_000_000i64;
    let (ended, entered, called) = run_the_calls(caller, |frame| {
        frame.set_local(0, Slot::Ref(object));
        frame.set_local(1, number);
        frame.set_local(4, 7);
    });
    let sum = number + 7;
    assert_eq!(ended, Ok(vec![(sum >> 32) as i32, sum as i32]));
    assert_eq!((entered, called), (1, 1));
}

#[test]
fn should_have_the_handler_make_the_call_on_an_object_that_the_code_cannot_make() {
    let (class, _) = class_with_three_classes_of_objects();
    let caller = class.method(
        1,
        "(Ljava/lang/Object;)I",
        &VALUE_AND_TEN,
        Vec::new(),
        Called::Static,
    );
    class.compile(caller);

    // A `synchronized` method: the handler makes its frame and enters the monitor of the
    // object. The code leaves, as a frame is on top that it did not make, and the loop
    // enters the code of the method, and that of the caller again.
    let locked = object_of_a_class(5);
    let code = [BIPUSH, 30, IRETURN];
    let method = class.method_of_the_class_of(
        locked,
        (5, false),
        "()I",
        &code,
        Called::SynchronizedOnAnObject,
    );
    class.compile(method);
    let on_the_object = |frame: &mut StackFrame| frame.set_local(0, Slot::Ref(locked));
    let (ended, entered, called) = run_the_calls(caller, on_the_object);
    assert_eq!((ended, entered, called), (Ok(vec![40]), 3, 0));

    // An object of a class that the instruction has not met: the handler looks for its
    // method, and here finds none, as the interpreter finds none.
    let stranger = object_of_a_class(6);
    let on_the_object = |frame: &mut StackFrame| frame.set_local(0, Slot::Ref(stranger));
    let (ended, entered, called) = run_the_calls(caller, on_the_object);
    assert!(ended.is_err());
    assert_eq!((entered, called), (1, 0));
}

#[test]
fn should_leave_at_a_call_on_an_object_whose_method_has_no_code() {
    let class = Calls::new();
    let object = object_of_a_class(7);
    // no code is made of this method
    class.method_of_the_class_of(
        object,
        (5, false),
        "()I",
        &[ICONST_4, IRETURN],
        Called::OnAnObject,
    );
    let caller = class.method(
        1,
        "(Ljava/lang/Object;)I",
        &VALUE_AND_TEN,
        Vec::new(),
        Called::Static,
    );
    class.compile(caller);

    let on_the_object = |frame: &mut StackFrame| frame.set_local(0, Slot::Ref(object));
    let (ended, entered, called) = run_the_calls(caller, on_the_object);
    assert_eq!((ended, entered, called), (Ok(vec![14]), 2, 0));
}

#[test]
fn should_leave_a_call_on_an_object_by_a_constant_that_does_not_fit_to_the_handler() {
    let (class, _) = class_with_three_classes_of_objects();
    let made_of = |index: u8, code: &[u8]| {
        let caller = class.method(
            index,
            "(Ljava/lang/Object;)I",
            code,
            Vec::new(),
            Called::Static,
        );
        let made = class.compile(caller);
        (made.by_a_function, made.by_the_handler)
    };
    // the constant 7 was read by no instruction
    assert_eq!(made_of(1, &[ALOAD_0, INVOKEVIRTUAL, 0, 7, IRETURN]), (0, 2));
    // `invokeinterface` by a constant that names no method of an interface
    let code = [ALOAD_0, INVOKEINTERFACE, 0, 5, 1, 0, IRETURN];
    assert_eq!(made_of(2, &code), (0, 2));
    // `invokeinterface` whose count of chunks is not that of the method, or whose last
    // byte is not zero
    for (index, count, zero) in [(3, 2, 0), (4, 1, 1)] {
        let code = [ALOAD_0, INVOKEINTERFACE, 0, 6, count, zero, IRETURN];
        assert_eq!(made_of(index, &code), (0, 2), "{count} {zero}");
    }
    // and as it has to be
    let code = [ALOAD_0, INVOKEINTERFACE, 0, 6, 1, 0, IRETURN];
    assert_eq!(made_of(8, &code), (1, 1));
}

#[test]
fn should_return_a_value_of_each_type_to_the_code_that_called_and_to_the_loop() {
    let class = Calls::new();
    let object = thrown();
    // Of each type: the descriptor of a method that gives back its argument, its code, the
    // call of it with the same argument, and what sets the argument up.
    type SetUp = fn(&mut StackFrame, i32);
    let int: SetUp = |frame, _| frame.set_local(0, -7);
    let long: SetUp = |frame, _| frame.set_local(0, -5_000_000_000i64);
    let float: SetUp = |frame, _| frame.set_local(0, 1.5f32);
    let double: SetUp = |frame, _| frame.set_local(0, -2.25f64);
    let reference: SetUp = |frame, object| frame.set_local(0, Slot::Ref(object));
    let types: [(&str, [u8; 2], u8, SetUp); 5] = [
        ("(I)I", [ILOAD_0, IRETURN], IRETURN, int),
        ("(J)J", [LLOAD_0, LRETURN], LRETURN, long),
        ("(F)F", [FLOAD_0, FRETURN], FRETURN, float),
        ("(D)D", [DLOAD_0, DRETURN], DRETURN, double),
        (
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            [ALOAD_0, ARETURN],
            ARETURN,
            reference,
        ),
    ];
    for (number, (descriptor, code, returns, set_up)) in types.into_iter().enumerate() {
        let index = number as u8 * 2 + 1;
        let gives_back = class.method(index, descriptor, &code, Vec::new(), Called::Static);
        //  0 xload_0, 1 invokestatic, 4 xreturn
        let code = [code[0], INVOKESTATIC, 0, index, returns];
        let caller = class.method(index + 1, descriptor, &code, Vec::new(), Called::Static);
        class.compile(gives_back);
        class.compile(caller);

        // To the loop: the method is the first frame of the run, and what it returns is
        // what the run ends with.
        let (to_the_loop, entered, called) =
            run_the_calls(gives_back, |frame| set_up(frame, object));
        assert_eq!((entered, called), (1, 0), "{descriptor}");
        // To the code that called: the value is on the operand stack of the caller, which
        // goes on with it, and returns it in turn.
        let (to_the_code, entered, called) = run_the_calls(caller, |frame| set_up(frame, object));
        assert_eq!((entered, called), (1, 1), "{descriptor}");
        assert_eq!(to_the_code, to_the_loop, "{descriptor}");
        assert!(to_the_code.is_ok_and(|value| !value.is_empty()));
    }

    // and a method that returns nothing
    let nothing = class.method(11, "()V", &[RETURN], Vec::new(), Called::Static);
    //  0 invokestatic #11, 3 bipush 9, ireturn
    let code = [INVOKESTATIC, 0, 11, BIPUSH, 9, IRETURN];
    let caller = class.method(12, "()I", &code, Vec::new(), Called::Static);
    class.compile(nothing);
    class.compile(caller);
    assert_eq!(run_the_calls(nothing, |_| {}), (Ok(vec![]), 0, 0));
    assert_eq!(run_the_calls(caller, |_| {}), (Ok(vec![9]), 1, 1));
}
