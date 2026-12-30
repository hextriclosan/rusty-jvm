//! A call of a small method as the instructions of the method, in the code that calls it:
//! of a method that the VM never looks into.
//!
//! A call makes a frame, runs the method in it, and takes the frame away: some 540 machine
//! instructions for a method that reads a field. Most of what Java calls is that small. So
//! where the code of a method calls such a one, it has the instructions of the method in
//! itself, and no frame is made (`docs/jit.md` §4.4).
//!
//! That is right only for a method with no place where the VM can look at its frame
//! (`docs/jit.md` §2), as there is no frame to look at. So the method:
//!
//! - **is one that the code can tell**: that of an `invokestatic` or of an `invokespecial`,
//!   which the interpreter keeps for the constant, or the method of a class of object that
//!   an `invokevirtual` or an `invokeinterface` has met, if it has met one class or two
//!   ([`translate_on_an_object`]). It is no native method and no `synchronized` one.
//! - **is short, and one run of instructions**: no branch, so no loop and no poll, no handler
//!   of an exception, and no local but its arguments.
//! - **calls nothing, and makes no object**: its instructions are loads and stores of its
//!   locals, constants, arithmetic, conversions, and reads of fields and of elements. Each of
//!   them is machine code that calls no function of the VM which looks at a frame.
//! - **writes at the most once, last**: one store to a field or to an element, as the last
//!   thing before its return.
//!
//! **Its locals are the arguments, where they are.** The arguments of the call are on the
//! operand stack of the frame of the caller, in registers mostly. The instructions of the
//! method count their slots from there ([`Slots::inside`](crate::vm::jit::frame::Slots)): its
//! locals are those slots, and its operand stack is above them. So they are written by the
//! functions that write every instruction, and what they put is in registers.
//!
//! **A check that fails leaves at the call.** A null reference, an index with no element, a
//! division by zero: the instruction of the method that finds it leaves with the operand
//! stack of the caller as it was before the call, and the interpreter makes the call. The
//! method then runs in a frame of its own, and throws there, with that frame in the stack
//! trace. Nothing that the method does is done by then, as it writes last.
//!
//! The constructor of `Object` is such a method. Where it returns, the interpreter notes an
//! object of a class with a finalizer. No object has one until a class that declares a
//! finalizer is loaded, which a flag tells: the code leaves at the call if the flag is set.

use super::{in_machine_code, Call, Code, Flow, Inside};
use crate::vm::execution_engine::bytecode::instruction_length;
use crate::vm::execution_engine::opcode::*;
use crate::vm::heap::layout::Kind;
use crate::vm::jit::blocks::{Blocks, Constants};
use crate::vm::jit::runtime::{
    finalizer_declared_flag, method_to_have_inside, methods_of_the_classes_at_hand,
    notes_a_finalizer,
};
use crate::vm::method_area::java_class::Refs;
use crate::vm::method_area::method_refs::MethodRef;
use crate::vm::stack::stack_frame::FrameMethod;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, BlockArg, InstBuilder, Value};

/// How many bytes of code a method has at the most for the code of its callers to have its
/// instructions. A method that reads a field and returns it has five.
const MOST_BYTES: usize = 32;

/// Writes the instructions of the method that the call `call` at `pc` calls by `called`, in
/// place of the call, if the method is one that the code can have in itself. The method that
/// calls runs the instruction with an operand stack of `depth` slots. Returns whether it did:
/// if not, nothing is changed, and the call is to be made as any other.
pub(super) fn translate(
    code: &mut Code<'_, '_>,
    call: Call,
    called: &'static MethodRef,
    pc: usize,
    depth: usize,
) -> bool {
    let special = match call {
        Call::Static => false,
        Call::Special => true,
        // which method a call on an object runs is told by the object
        Call::Virtual | Call::Interface => return false,
    };
    // a method inside another has nothing inside itself: it calls nothing
    if code.inside.is_some() {
        return false;
    }
    let Some((method, chunks)) = method_to_have_inside(called, special) else {
        return false;
    };
    let Some(arguments_at) = depth.checked_sub(chunks) else {
        return false;
    };
    let Some(blocks) = blocks_of_a_method_to_have_inside(method, chunks) else {
        return false;
    };

    let of_the_caller = (code.slots, code.refs, code.held.clone());
    code.inside = Some(Inside {
        pc,
        depth,
        held: code.held.clone(),
        leaving: None,
    });
    code.slots = code.slots.inside(arguments_at, method.locals());
    code.refs = method.refs();
    let returned = write(code, special, method, &blocks, arguments_at);
    (code.slots, code.refs) = (of_the_caller.0, of_the_caller.1);
    code.inside = None;

    let Some(returned) = returned else {
        // An instruction of the method has no machine code: a field that the interpreter
        // has not found, as one. What is written of the method reads only, and nothing
        // takes what it read: the code has of the operand stack what it had, and calls.
        code.held = of_the_caller.2;
        return false;
    };
    // the arguments are gone, and what the method returns is where the first of them was
    code.held.truncate(arguments_at);
    let top = code.of_the_stack(arguments_at);
    match returned {
        Returned::Nothing => {}
        Returned::Value(value) => code.put_value(top, value),
        Returned::Reference(reference) => code.put_reference(top, reference),
        Returned::Wide(value) => code.put_long(top, value),
    }
    true
}

/// [`translate`] for a call on an object, by `invokevirtual` or by `invokeinterface`: the
/// method that runs is told by the class of the object, at each call. An instruction that has
/// met objects of one class or of two mostly meets no other, and the constant `called` keeps
/// the method of each of those classes at hand.
///
/// So the code asks the object for its class. For an object of a class that the constant
/// has at hand, the code has the instructions of the method of that class, if the method is
/// one to have inside. For any other object it makes the call, as it does where it has no
/// method inside: by the function of the VM, which goes by the class of the object. The
/// ways come together after the call, with what the method returned in a register.
///
/// A call on null leaves at the call, and the interpreter throws.
///
/// Returns whether it wrote the call. If not, nothing is changed.
pub(super) fn translate_on_an_object(
    code: &mut Code<'_, '_>,
    call: Call,
    called: &'static MethodRef,
    pc: usize,
    depth: usize,
) -> bool {
    if code.inside.is_some() || !matches!(call, Call::Virtual | Call::Interface) {
        return false;
    }
    let Some((at_hand, chunks)) = methods_of_the_classes_at_hand(called) else {
        return false;
    };
    let Some(arguments_at) = depth.checked_sub(chunks) else {
        return false;
    };
    // the classes whose method is one to have inside, each with the blocks of the method
    let to_have_inside: Vec<_> = at_hand
        .into_iter()
        .filter_map(|(class, method)| {
            let blocks = blocks_of_a_method_to_have_inside(method, chunks)?;
            Some((class, method, blocks))
        })
        .collect();
    let (false, Some(returns)) = (to_have_inside.is_empty(), Returns::by(called.signature()))
    else {
        return false;
    };

    // what the code has of the operand stack before the call, the arguments among it
    let before = code.held.clone();
    let calls = code.builder.create_block();
    let after = code.builder.create_block();
    let returned = returns
        .bits()
        .map(|bits| code.builder.append_block_param(after, bits));

    // The object is below the arguments. Where the heap has no object for the reference,
    // as for null, the code leaves at the call, and the interpreter throws. That is how an
    // instruction of a method inside leaves as well: they all do by one piece of code.
    code.inside = Some(Inside {
        pc,
        depth,
        held: before.clone(),
        leaving: None,
    });
    let reference = code.value_of(code.of_the_stack(arguments_at));
    let (_, described_by) = code.object_of(reference, &mut None, pc, depth);
    let instance = code.to_an_object.kind_of_an_instance;
    let is_no_instance = code.is_not_of_the_kind(described_by, instance);
    let asks_its_class = code.builder.create_block();
    code.builder
        .ins()
        .brif(is_no_instance, calls, &[], asks_its_class, &[]);
    code.builder.switch_to_block(asks_its_class);
    let its_class = code.class_of_an_instance(described_by);

    let of_the_caller = (code.slots, code.refs);
    for (class, method, blocks) in to_have_inside {
        // an object of this class goes on with the instructions of its method, and any
        // other with the next class, or with the call
        let has_inside = code.builder.create_block();
        let is_of_another = code.builder.create_block();
        let is_of_the_class = code
            .builder
            .ins()
            .icmp_imm_s(IntCC::Equal, its_class, class as i64);
        code.builder
            .ins()
            .brif(is_of_the_class, has_inside, &[], is_of_another, &[]);

        code.builder.switch_to_block(has_inside);
        code.held = before.clone();
        code.slots = code.slots.inside(arguments_at, method.locals());
        code.refs = method.refs();
        let written = write(code, false, method, &blocks, arguments_at);
        (code.slots, code.refs) = of_the_caller;
        match written.and_then(|written| returns.value_of(written)) {
            Some(value) => {
                let value: Vec<BlockArg> = value.into_iter().map(BlockArg::Value).collect();
                code.builder.ins().jump(after, &value);
            }
            // An instruction of the method has no machine code. What is written of the
            // method only reads, and nothing takes what it read: the call is made.
            None => {
                code.builder.ins().jump(calls, &[]);
            }
        }
        code.builder.switch_to_block(is_of_another);
    }
    code.inside = None;
    code.builder.ins().jump(calls, &[]);

    // any other object: the call, by the function of the VM, which writes the operand stack
    // to the frame for it. What the method returns is on the operand stack of the frame.
    code.builder.switch_to_block(calls);
    code.held = before.clone();
    code.call(call, called, pc, depth);
    let top = code.of_the_stack(arguments_at);
    let from_the_frame = match returns {
        Returns::Nothing => None,
        Returns::Value | Returns::Reference => Some(code.value_of(top)),
        Returns::Wide => Some(code.long_of(top)),
    };
    let from_the_frame: Vec<BlockArg> = from_the_frame.into_iter().map(BlockArg::Value).collect();
    code.builder.ins().jump(after, &from_the_frame);

    // After the call, whichever way it was made: the code has of the operand stack below the
    // arguments what it had before, and what the method returned. The call that was made
    // wrote what is below to the frame as well, which changes nothing of it.
    code.builder.switch_to_block(after);
    code.held = before;
    code.held.truncate(arguments_at);
    match (returns, returned) {
        (Returns::Value, Some(value)) => code.put_value(top, value),
        (Returns::Reference, Some(reference)) => code.put_reference(top, reference),
        (Returns::Wide, Some(value)) => code.put_long(top, value),
        _ => {}
    }
    true
}

/// What a method returns, by its descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Returns {
    /// Nothing: it is `void`.
    Nothing,
    /// A value of one slot that is no reference.
    Value,
    /// A reference.
    Reference,
    /// A `long` or a `double`.
    Wide,
}

impl Returns {
    /// What a method with the name and the descriptor `signature` returns, as `sum:(I)J`
    /// has them. `None` if that is no name with a descriptor.
    fn by(signature: &str) -> Option<Self> {
        let (_, returned) = signature.rsplit_once(')')?;
        Some(match returned.as_bytes().first()? {
            b'V' => Returns::Nothing,
            b'J' | b'D' => Returns::Wide,
            b'L' | b'[' => Returns::Reference,
            b'Z' | b'B' | b'C' | b'S' | b'I' | b'F' => Returns::Value,
            _ => return None,
        })
    }

    /// The type of the value that the code has what is returned as, if anything is returned.
    fn bits(self) -> Option<types::Type> {
        match self {
            Returns::Nothing => None,
            Returns::Value | Returns::Reference => Some(types::I32),
            Returns::Wide => Some(types::I64),
        }
    }

    /// The value that the instructions of a method returned, `written`, if it is of this
    /// kind: nothing for a method that returns nothing. `None` if the method returned another
    /// kind of value than its descriptor says.
    fn value_of(self, written: Returned) -> Option<Option<Value>> {
        match (self, written) {
            (Returns::Nothing, Returned::Nothing) => Some(None),
            (Returns::Value, Returned::Value(value))
            | (Returns::Reference, Returned::Reference(value))
            | (Returns::Wide, Returned::Wide(value)) => Some(Some(value)),
            _ => None,
        }
    }
}

/// What a method returns to the code that has its instructions.
enum Returned {
    /// Nothing: it is `void`.
    Nothing,
    /// An `int`, or the bits of a `float`.
    Value(Value),
    /// A reference.
    Reference(Value),
    /// A `long`, or the bits of a `double`: 64 bits.
    Wide(Value),
}

/// The blocks of `method`, which a call gives `chunks` chunks of arguments, if the code of a
/// caller can have its instructions: one block, of instructions that
/// [`can_be_inside`] says yes to, in a method with no handler and no local but its arguments.
fn blocks_of_a_method_to_have_inside(method: &FrameMethod, chunks: usize) -> Option<Blocks> {
    let bytecode = method.code();
    let fits = method.locals() == chunks
        && method.exception_table().records().is_empty()
        && can_be_inside(bytecode);
    if !fits {
        return None;
    }
    let found = Found(method.refs());
    let blocks = Blocks::of(bytecode, &[], method.operand_stack_slots(), &found).ok()?;
    (blocks.blocks().len() == 1).then_some(blocks)
}

/// Whether the instructions `bytecode` of a method are such that the code of a caller can
/// have them: few, in one run that ends in a return, each of them a read
/// ([`reads`]), but for one that writes ([`writes`]), which is the last before the return.
fn can_be_inside(bytecode: &[u8]) -> bool {
    if bytecode.len() > MOST_BYTES {
        return false;
    }
    let mut pc = 0;
    let mut wrote = false;
    while let Some(length) = instruction_length(bytecode, pc) {
        let op = bytecode[pc];
        let next = pc + length;
        if matches!(op, IRETURN..=RETURN) {
            return next == bytecode.len();
        }
        // nothing comes after the one write but the return
        if wrote || !(reads(op) || writes(op)) {
            return false;
        }
        wrote = writes(op);
        pc = next;
    }
    false
}

/// Whether the instruction `op` changes nothing but the operand stack and the locals of its
/// method, and is machine code that calls no function of the VM which looks at a frame: a
/// constant, a load or a store of a local, an instruction of the operand stack, arithmetic, a
/// conversion, a comparison that branches nowhere, and a read of a field, of an element or of
/// the length of an array.
fn reads(op: u8) -> bool {
    matches!(
        op,
        NOP..=SIPUSH
            | LDC
            | LDC_W
            | LDC2_W
            | ILOAD..=SALOAD
            | ISTORE..=ASTORE_3
            | POP..=SWAP
            | IADD..=LXOR
            | IINC
            | I2L..=I2S
            | LCMP..=DCMPG
            | GETSTATIC
            | GETFIELD
            | ARRAYLENGTH
    )
}

/// Whether the instruction `op` writes what the program has, by machine code: a field, or an
/// element of an array that is no reference. The store of a reference to an array goes by
/// the handler.
fn writes(op: u8) -> bool {
    matches!(
        op,
        IASTORE | LASTORE | FASTORE | DASTORE | BASTORE | CASTORE | SASTORE | PUTSTATIC | PUTFIELD
    )
}

/// What the blocks of a method ask of the constants of its class, by what the interpreter
/// has found of them (`refs`): a field takes the slots that it was found to take. A field
/// that is not found has no code yet, and a method that calls is not one to have inside
/// another.
struct Found(Option<&'static Refs>);

impl Constants for Found {
    fn field_slots(&self, index: u16) -> Option<usize> {
        let fields = self.0?.fields();
        let of_an_instance = fields.get(index).map(|field| field.kind);
        let kind = of_an_instance.or_else(|| fields.static_at(index).map(|field| field.kind()))?;
        Some(match kind {
            Kind::Wide => 2,
            _ => 1,
        })
    }

    fn call_slots(&self, _: u16) -> Option<(usize, usize)> {
        None
    }

    fn dynamic_call_slots(&self, _: u16) -> Option<(usize, usize)> {
        None
    }
}

/// Writes the instructions of `method`, whose code is the one block of `blocks`, for a call
/// with its arguments from the slot `arguments_at` of the operand stack of the frame on: an
/// `invokespecial` if `special` is set. Returns what the method returns, or `None` if an
/// instruction has no machine code: what is written by then only reads.
fn write(
    code: &mut Code<'_, '_>,
    special: bool,
    method: &FrameMethod,
    blocks: &Blocks,
    arguments_at: usize,
) -> Option<Returned> {
    if special {
        // a call on null throws before the method runs: the interpreter makes that call
        let object = code.value_of(code.locals(0, 1)?);
        let is_null = code.builder.ins().icmp_imm_s(IntCC::Equal, object, 0);
        code.leave_if(is_null, 0, 0);
    }
    if notes_a_finalizer(method) {
        // the interpreter notes an object of a class with a finalizer where this returns
        let flag = finalizer_declared_flag() as usize;
        let flag = code.builder.ins().iconst(types::I64, flag as i64);
        let declared = code.builder.ins().load(types::I8, Code::flags(), flag, 0);
        code.leave_if(declared, 0, 0);
    }

    let bytecode = method.code();
    let mut pc = 0;
    while pc < bytecode.len() {
        let length = instruction_length(bytecode, pc)?;
        let op = bytecode[pc];
        let depth = blocks.depth_at(pc)?;
        let top = |slots: usize| depth.checked_sub(slots).map(|at| code.of_the_stack(at));
        match op {
            IRETURN | FRETURN => return Some(Returned::Value(code.value_of(top(1)?))),
            ARETURN => return Some(Returned::Reference(code.value_of(top(1)?))),
            LRETURN | DRETURN => return Some(Returned::Wide(code.long_of(top(2)?))),
            RETURN => return Some(Returned::Nothing),
            _ => {}
        }
        // as the frame of the caller counts its operand stack: the locals of the method are
        // slots of it, and the operand stack of the method is above them
        code.start_an_instruction(arguments_at + method.locals() + depth);
        let operands = &bytecode[pc + 1..pc + length];
        if in_machine_code(code, op, operands, pc, depth, None) != Some(Flow::On) {
            return None;
        }
        pc += length;
    }
    None
}
