//! From the blocks of a method to the intermediate code of Cranelift, which makes the machine
//! code: with `code.rs` the one place that names Cranelift (`docs/jit.md` §5).
//!
//! What is made of a method is one function:
//!
//! ```text
//!  function(context, slots, the next frame, way in)
//!      go to the first block if that is the way in, and to dispatch(way in) otherwise
//!      dispatch(block):  go to the block of that number, or leave if there is none
//!      a block:          for each of its instructions, one of two
//!                            machine code that does to the slots what the interpreter does
//!                            gone = step(context, pc, depth, where the next instruction is)
//!                                on to the next instruction if the frame is there,
//!                                and to dispatch(gone) if it is not
//!      leave:            return
//! ```
//!
//! An instruction of one of the groups that have a file here is machine code: it reads and
//! writes the slots of the frame where they lie, and calls nothing. A few call a small
//! function of the VM that is no handler, as `frem` does for its remainder, and `getfield`
//! and `putfield` for a field that the interpreter has found, the array loads and stores but
//! `aastore`, `arraylength`, `new` of a class that is initialized, and `checkcast` and
//! `instanceof`. A static field that the interpreter keeps is read and written where it is.
//! The four instructions that call a method which is not that of a call site, by a constant
//! that the interpreter has read, call a function of the VM that makes the frame of the
//! method and calls its code, if it has any (`runtime::call_static` and the three beside it).
//! Every other instruction is done by the function of the interpreter for one instruction
//! (`runtime::step`), which is what makes the compiler complete. A return is done by the
//! handler of the returns alone (`runtime::return_`): it is by the handler as well, without
//! the step around it.
//!
//! Machine code does not keep the pc of the frame, nor the depth of its operand stack: both
//! are known for every instruction when the method is compiled. `step` gets them with each
//! call, and writes them to the frame before the VM looks at it. After `step` the frame is at
//! the next instruction, at the start of another block (a branch was taken, or a handler of
//! this frame caught what the instruction threw), or it is no longer the one on top, and the
//! code leaves: a call, a return, an exception that another frame handles.
//!
//! Machine code leaves by itself in one case: a check of an instruction fails, as for a
//! division by zero. It then writes the pc and the depth back by `runtime::leaves_at`, with
//! nothing of the instruction done, and the interpreter does the instruction and throws. So
//! a frame that the code left is always as the interpreter has it.

mod arrays;
mod calls;
mod comparisons;
mod constants;
mod control;
mod conversions;
mod extended;
mod fields;
pub(in crate::vm::jit) mod frames;
mod inside;
mod known;
mod lambdas;
mod loads;
mod math;
mod objects;
pub(super) mod plan;
mod registers;
mod stack;
mod static_fields;
mod stores;

use self::frames::OfTheMethod;
use self::registers::Known;
use super::blocks::Blocks;
use super::code::Generator;
use super::frame::{self, Slots};
use super::log::Made;
use super::policy;
use super::runtime::{
    call_interface, call_special, call_static, call_virtual, cast, class_of_a_cast, drem, frem,
    given_by_a_call_site, instance_if_there_is_room, layout_of_new, leaves_at, leaves_inside_at,
    new_instance, overfull_flag, poll, return_, step, step_that_waits, store_a_reference,
    waits_for_a_constant, way_to_an_object, Entry, ToldBy, WayToAnObject, GOES_ON, IS_ONE, LEFT,
    ON, WAY_TO_THE_FRAMES,
};
use crate::vm::execution_engine::bytecode::instruction_length;
use crate::vm::execution_engine::opcode::*;
use crate::vm::gc;
use crate::vm::heap::java_instance::ClassKey;
use crate::vm::heap::layout::{Kind, Layout};
use crate::vm::method_area::class_refs::ClassRef;
use crate::vm::method_area::class_refs::PLACES_OF_ANSWERS;
use crate::vm::method_area::java_class::Refs;
use crate::vm::method_area::method_refs::{Found, MethodRef, PLACES_OF_CLASSES};
use crate::vm::stack::slot::Slot;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{
    types, AbiParam, Block, BlockArg, InstBuilder, MemFlagsData, SigRef, Signature, Value,
};
use cranelift_frontend::{FunctionBuilder, Switch};
use inside::{Inside, Meeting};
use std::ffi::c_void;
use std::hash::{DefaultHasher, Hasher};
use std::ops::Deref;
use std::rc::Rc;

/// What is written to a field or to an element, for the order in which other threads see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Written {
    /// The value of a `volatile` field: all threads see it in one order with every other access to
    /// such a field.
    Volatile,
    /// A reference. Whoever finds it goes on to the object, so all that was written before it is
    /// there by then: the object, its slot in the table, and what its constructor wrote, as the JLS
    /// asks for the `final` fields (§17.5).
    Reference,
    /// Anything else, which tells nothing of what was written before it.
    Number,
}

impl Written {
    /// Of a field of the kind `kind`, which is `volatile` if `is_volatile` is set.
    fn to(kind: Kind, is_volatile: bool) -> Self {
        match kind {
            _ if is_volatile => Written::Volatile,
            Kind::Reference => Written::Reference,
            Kind::Narrow | Kind::Wide => Written::Number,
        }
    }
}

/// What became of a method.
pub(in crate::vm::jit) struct Translated {
    /// Its machine code: a function of what `step` is handed back, of where the slots of the
    /// frame are, and of the number of the block to start at. It returns nothing: it leaves,
    /// and the frames tell the rest.
    pub(in crate::vm::jit) entry: Entry,
    /// How many of its instructions are done each way, and how many bytes the code is.
    pub(in crate::vm::jit) made: Made,
    /// How many of its instructions go by the handler for want of what the interpreter has
    /// not found yet ([`waits_for_what_is_not_found`]).
    pub(in crate::vm::jit) waiting: usize,
}

/// Whether the instruction `op` with the operands `operands` goes by the handler only for
/// want of what the interpreter has not found of its constant, by `refs`: the field, the
/// class or the method that it names. Such an instruction has better code once the handler
/// has run it, and its class has what is found.
///
/// It tells no for an instruction of a class that keeps nothing, and for one whose constant
/// is found and has no better code: a call of a native method, as one. It tells no as well
/// for an `ldc` of a constant that the class has no place to keep.
pub(in crate::vm::jit) fn waits_for_what_is_not_found(
    refs: Option<&'static Refs>,
    op: u8,
    operands: &[u8],
) -> bool {
    // `ldc` has the index of its constant in one byte, and the others have theirs in two
    let index = match (op, operands) {
        (LDC, [index, ..]) => u16::from(*index),
        (_, [high, low, ..]) if op != LDC => u16::from_be_bytes([*high, *low]),
        _ => return false,
    };
    let Some(refs) = refs else {
        return false;
    };
    let called = || refs.methods().kept(index);
    match op {
        LDC | LDC_W | LDC2_W => waits_for_a_constant(refs, index),
        GETFIELD | PUTFIELD => refs.fields().get(index).is_none(),
        GETSTATIC | PUTSTATIC => refs.fields().static_at(index).is_none(),
        NEW => layout_of_new(refs, index).is_none(),
        CHECKCAST | INSTANCEOF => class_of_a_cast(refs, index).is_none(),
        INVOKESTATIC => called().is_none_or(|called| called.of_static().is_none()),
        INVOKESPECIAL => called().is_none_or(|called| called.of_special().is_none()),
        INVOKEVIRTUAL | INVOKEINTERFACE => called().is_none(),
        INVOKEDYNAMIC => given_by_a_call_site(refs, index).is_none(),
        _ => false,
    }
}

/// How many instructions of the method with the code `code`, cut into `blocks`, go by the
/// handler for want of what the interpreter has not found yet, by `refs` as it is now: what
/// [`Translated::waiting`] is of code that is made now, with no code made.
pub(in crate::vm::jit) fn waiting_in(
    code: &[u8],
    blocks: &Blocks,
    refs: Option<&'static Refs>,
) -> usize {
    instructions_with_code(code, blocks)
        .filter(|(_, op, operands)| waits_for_what_is_not_found(refs, *op, operands))
        .count()
}

/// What code that is made now has of the methods that it calls, in one number: which it has inside,
/// and which of the methods of objects it calls by itself. It is another number if a call has met
/// more since, and code that is made then goes less often by the VM. `code`, `blocks` and `refs` are
/// as for [`waiting_in`].
pub(in crate::vm::jit) fn called_in(
    code: &[u8],
    blocks: &Blocks,
    refs: Option<&'static Refs>,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    for (_, op, operands) in instructions_with_code(code, blocks) {
        let Some((call, called)) = calls::call_by(refs, op, operands) else {
            continue;
        };
        if policy::inlines() {
            if let Some(within) = inside::plan_from_the_outside(call, called) {
                within.hash(&mut hasher);
            }
        }
        if matches!(call, Call::Virtual | Call::Interface) {
            frames::hash_told_to_call(called, &mut hasher);
        }
    }
    hasher.finish()
}

/// The instructions of the method with the code `code`, cut into `blocks`, each by its place, its
/// opcode and its operands. A block that the method does not get to has no code.
fn instructions_with_code<'a>(
    code: &'a [u8],
    blocks: &'a Blocks,
) -> impl Iterator<Item = (usize, u8, &'a [u8])> {
    let with_code = blocks.blocks().iter().filter(|block| block.depth.is_some());
    with_code.flat_map(move |block| {
        let mut pc = block.start;
        std::iter::from_fn(move || {
            let at = pc;
            let length =
                instruction_length(code, at).filter(|length| at < block.end && *length > 0)?;
            pc += length;
            Some((at, code[at], code.get(at + 1..at + length)?))
        })
    })
}

// No block has the number that tells the code to go on, or the one that tells it to leave.
const _: () = assert!(LEFT < 0 && ON < 0 && LEFT != ON);

/// What the code hands to `step` for the place of the next instruction where there is none: the
/// instruction never goes on to the one after it in the code.
const NO_NEXT: i64 = -1;

/// The machine code of a method while it is written: where its instructions go, and the slots
/// of the frame it works on.
///
/// A slot is read and written as two words of 32 bits, or moved whole, tag and value, as 64
/// bits: the code is then the same on a big-endian machine. Only the value of a slot that the
/// code has whole in a register is taken out of it by the order of the bytes
/// (`frame::value_in_whole`).
struct Code<'a, 'b> {
    builder: &'a mut FunctionBuilder<'b>,
    /// Where the first slot of the frame is.
    first_slot: Value,
    /// Which slot is which.
    slots: Slots,
    /// What the code hands to each function of the VM that it calls.
    context: Value,
    /// Where the code returns: it leaves.
    leave: Block,
    /// `runtime::leaves_at` and `runtime::leaves_inside_at`, as the code calls them: their signature
    /// and where each is.
    leaves_at: (SigRef, [usize; 2]),
    /// `runtime::poll`, as the code calls it.
    poll: (SigRef, usize),
    /// Where the next frame goes: right after the newest one, which is that of the method, or the last
    /// one that the code made of those of the methods inside. The frames of a thread do not move.
    next: Value,
    /// Whether the collector runs at every poll (`-XX:+GCStressAtSafepoints`): the code then
    /// calls the VM at each of its polls, with no look at a flag.
    stress: bool,
    /// The blocks of the method.
    blocks: TheBlocks<'a>,
    /// Where the code of each block of the method is. A block that the method does not get
    /// to has none.
    of_blocks: Vec<Option<Block>>,
    /// The blocks that poll before a branch that does not go forward gets where it goes,
    /// each with the instruction that it goes to: given out, and not written yet.
    polls: Vec<(Block, usize)>,
    /// The code of the method.
    bytecode: &'a [u8],
    /// `runtime::frem` and `runtime::drem`, as the code calls them.
    remainders: [(SigRef, usize); 2],
    /// Whether the instruction that is written calls a function of the VM that is no
    /// handler: the log counts it apart from those that call nothing.
    calls_a_function: bool,
    /// What the interpreter has found of the constants of the method's class, if anything is
    /// kept of it: the code is made by what is found when the method is compiled.
    refs: Option<&'static Refs>,
    /// `runtime::new_instance` and `runtime::instance_if_there_is_room`, as the code calls them.
    of_new: (SigRef, usize),
    of_new_with_no_frame: (SigRef, usize),
    /// `runtime::cast`, as the code calls it.
    of_casts: (SigRef, usize),
    /// `runtime::store_a_reference`, as the code calls it.
    of_stores: (SigRef, usize),
    /// The functions of the VM for a call, as the code calls them: one for each [`Call`].
    of_calls: [(SigRef, usize); 4],
    /// Where the code goes by the number of a block, or leaves if the number is of none:
    /// with what a function of the VM returned that can leave the frame elsewhere.
    dispatch: Block,
    /// The way from a reference to a word of an instance, and to an element of an array.
    to_an_object: WayToAnObject,
    /// What the code has of the operand stack in registers, and the frame does not have:
    /// by the slot, counted from the bottom of the operand stack. A slot that is not here is
    /// in the frame.
    ///
    /// The code keeps what an instruction puts on the operand stack in a register until the
    /// VM can look at the frame, or the block ends (`docs/jit.md` §2): a function of the VM
    /// is called, the code leaves, or it goes to another block. There it writes the slots to
    /// the frame ([`Code::write_back`]).
    held: Vec<Option<Held>>,
    /// What the code has in registers beside that: copies of what is in the frame, and where
    /// objects are.
    known: Known,
    /// Whether the instruction that is written has put anything on the operand stack yet.
    /// An instruction that leaves does so before: the interpreter does it again from its
    /// start, with the operand stack as it was before the instruction.
    has_put: bool,
    /// The call that the instructions which are written are inside of: they are those of a
    /// method that the code has in itself, where it calls the method (`inside.rs`). `None`
    /// for the instructions of the method of the code.
    inside: Option<Inside>,
    /// How the slots of a method inside get from one of its blocks to the next.
    meeting: Meeting,
    /// How many bytes of code the code has inside by now, of all its calls.
    bytes_inside: usize,
    /// Whether something came up that has no code: none is made of the method then.
    has_failed: bool,
    /// What a return has to know of the method.
    of_the_method: OfTheMethod,
    /// The code of a method, as the code calls it: `runtime::Entry`.
    of_the_code: SigRef,
    /// `runtime::step`, as the code of a method inside calls it in a frame of the method.
    of_steps: (SigRef, usize),
    /// Not zero if the stacks have no room for the frames of methods inside
    /// (`frames::has_no_room_for_frames`).
    no_room_for_frames: Value,
}

/// The blocks of the method whose instructions are written.
enum TheBlocks<'a> {
    /// Of the method of the code.
    OfTheMethod(&'a Blocks),
    /// Of a method that the code has inside.
    OfAMethodInside(Rc<Blocks>),
}

impl Deref for TheBlocks<'_> {
    type Target = Blocks;

    fn deref(&self) -> &Blocks {
        match self {
            TheBlocks::OfTheMethod(blocks) => blocks,
            TheBlocks::OfAMethodInside(blocks) => blocks,
        }
    }
}

/// What the code has of one slot of the operand stack in a register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    /// A value of 32 bits, with a tag that is known when the method is compiled.
    Tagged { tag: u32, value: Value },
    /// One half of a value of two slots, which the code has as the 64 bits `of`: the low
    /// half, or the high one, which is in the slot after it. Each half is a value that is no
    /// reference.
    Half { of: Value, high: bool },
    /// The slot whole, 64 bits as they are in memory: its tag and its value. A slot that was
    /// moved from a local or from another slot is so, whatever its tag is.
    Whole(Value),
}

/// The instructions that call a method by a function of the VM which calls the code of the
/// method: each has a function of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Call {
    /// `invokestatic`, by `runtime::call_static`.
    Static,
    /// `invokespecial`, by `runtime::call_special`.
    Special,
    /// `invokevirtual`, by `runtime::call_virtual`.
    Virtual,
    /// `invokeinterface`, by `runtime::call_interface`.
    Interface,
}

/// Where the code is after the machine code of an instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flow {
    /// It goes on with what is written next.
    On,
    /// It went elsewhere, to the code of a block: nothing can be written after it here.
    Ended,
}

impl Code<'_, '_> {
    /// The slots of the `count` locals from the local `index` on, by the first of them, if
    /// a frame of the method has them.
    fn locals(&self, index: usize, count: usize) -> Option<usize> {
        self.slots.locals(index, count)
    }

    /// The slot of the operand stack that is `above_the_bottom` slots above its first one.
    fn of_the_stack(&self, above_the_bottom: usize) -> usize {
        self.slots.of_the_stack(above_the_bottom)
    }

    /// The slots of a frame are the frame's own, and are there for as long as the code runs
    /// on it: a read or a write of one never traps.
    fn flags() -> MemFlagsData {
        MemFlagsData::new().with_notrap()
    }

    /// What the code has of the slot `slot` in a register: of a slot of the operand stack that is
    /// not in the frame, or a copy of what the frame has.
    fn held(&self, slot: usize) -> Option<Held> {
        let above_the_bottom = self.slots.above_the_bottom(slot);
        above_the_bottom
            .and_then(|above_the_bottom| self.held.get(above_the_bottom).copied().flatten())
            .or_else(|| self.known.copy(slot))
    }

    /// Keeps `held` as what the slot `slot` holds, in a register, if it is a slot of the
    /// operand stack: nothing is written to the frame. Returns whether it is.
    fn hold(&mut self, slot: usize, held: Held) -> bool {
        let Some(above_the_bottom) = self.slots.above_the_bottom(slot) else {
            return false;
        };
        if self.held.len() <= above_the_bottom {
            self.held.resize(above_the_bottom + 1, None);
        }
        self.held[above_the_bottom] = Some(held);
        self.known.forget_the_slot(slot);
        self.has_put = true;
        true
    }

    /// Starts an instruction that the method runs with an operand stack of `depth` slots:
    /// what the code had of a slot above them is nobody's.
    fn start_an_instruction(&mut self, depth: usize) {
        self.held.truncate(depth);
        self.known.forget_from(self.slots.of_the_frame(depth));
        self.has_put = false;
    }

    /// Writes to the frame what the code has of the first `depth` slots of the operand stack
    /// in registers. After it the frame is right, and the code has nothing of the operand
    /// stack in a register: it is written before a function of the VM that looks at the
    /// frame is called, and where the code goes to another block.
    fn write_back(&mut self, depth: usize) {
        self.write_what_is_held(depth);
        for above_the_bottom in 0..depth.min(self.held.len()) {
            if let Some(held) = self.held[above_the_bottom] {
                let slot = self.slots.of_the_frame(above_the_bottom);
                self.known.note_a_copy(slot, held);
            }
        }
        self.held.clear();
    }

    /// Writes to the frame what the code has of the first `depth` slots of the operand stack
    /// in registers, and goes on having it: for a piece of code that leaves, beside the one
    /// that goes on.
    fn write_what_is_held(&mut self, depth: usize) {
        for above_the_bottom in 0..depth.min(self.held.len()) {
            if let Some(held) = self.held[above_the_bottom] {
                self.write_above_the_bottom(above_the_bottom, held);
            }
        }
    }

    /// Writes `held` to the slot of the frame that is `above_the_bottom` slots above the
    /// first one of its operand stack.
    fn write_above_the_bottom(&mut self, above_the_bottom: usize, held: Held) {
        let slot = self.slots.of_the_frame(above_the_bottom);
        self.write_slot(slot, held);
    }

    /// Writes `held`, what the code has of a slot in a register, to the slot `slot` of the
    /// frame.
    fn write_slot(&mut self, slot: usize, held: Held) {
        match held {
            Held::Tagged { tag, value } => self.write(slot, tag, value),
            Held::Half { of, high } => {
                let half = self.half_of(of, high);
                self.write(slot, Slot::TAG_OF_A_VALUE, half);
            }
            Held::Whole(whole) => self.write_whole(slot, whole),
        }
    }

    /// The low 32 bits of `whole`, a value of 64 bits, or the high ones if `high` is set.
    fn half_of(&mut self, whole: Value, high: bool) -> Value {
        let half = match high {
            true => self.builder.ins().ushr_imm_u(whole, 32),
            false => whole,
        };
        self.builder.ins().ireduce(types::I32, half)
    }

    /// Reads the value of the slot `slot`, whatever its tag is.
    fn value_of(&mut self, slot: usize) -> Value {
        match self.held(slot) {
            Some(Held::Tagged { value, .. }) => value,
            Some(Held::Half { of, high }) => self.half_of(of, high),
            Some(Held::Whole(whole)) => {
                if let Some(value) = self.known.value_of_the_whole(whole) {
                    return value;
                }
                // the half of the slot that is its value, by the order of the bytes
                let value = self
                    .builder
                    .ins()
                    .ushr_imm_u(whole, i64::from(frame::value_in_whole()));
                let value = self.builder.ins().ireduce(types::I32, value);
                self.known.note_the_value(whole, value);
                value
            }
            None => {
                let at = frame::value_at(slot);
                self.builder
                    .ins()
                    .load(types::I32, Self::flags(), self.first_slot, at)
            }
        }
    }

    /// Writes `value`, 32 bits that are no reference, to the slot `slot`.
    fn put_value(&mut self, slot: usize, value: Value) {
        self.put(slot, Slot::TAG_OF_A_VALUE, value);
    }

    /// Writes the number `number`, which is no reference, to the slot `slot`.
    fn put_number(&mut self, slot: usize, number: i32) {
        let value = self.builder.ins().iconst(types::I32, i64::from(number));
        self.put(slot, Slot::TAG_OF_A_VALUE, value);
    }

    /// Writes `null` to the slot `slot`: a reference to nothing.
    fn put_null(&mut self, slot: usize) {
        self.put_the_reference(slot, 0);
    }

    /// Writes the reference `reference`, which is known when the method is compiled, to the
    /// slot `slot`: null, or a reference to an object that the VM holds for good.
    fn put_the_reference(&mut self, slot: usize, reference: i32) {
        let reference = self.builder.ins().iconst(types::I32, i64::from(reference));
        self.put(slot, Slot::TAG_OF_A_REFERENCE, reference);
    }

    /// Writes the 64 bits `bits`, which are no reference, to the slot `slot` and the one
    /// after it: a `long`, or the bits of a `double`.
    fn put_wide_number(&mut self, slot: usize, bits: i64) {
        let value = self.builder.ins().iconst(types::I64, bits);
        self.put_long(slot, value);
    }

    /// Puts `value`, 32 bits with the tag `tag`, in the slot `slot`: in a register for a slot
    /// of the operand stack, and in the frame for a local.
    fn put(&mut self, slot: usize, tag: u32, value: Value) {
        self.put_slot(slot, Held::Tagged { tag, value });
    }

    /// Writes `value`, 32 bits with the tag `tag`, to the slot `slot` of the frame.
    fn write(&mut self, slot: usize, tag: u32, value: Value) {
        let tag = self.builder.ins().iconst(types::I32, i64::from(tag));
        let (tag_at, value_at) = (frame::tag_at(slot), frame::value_at(slot));
        self.builder
            .ins()
            .store(Self::flags(), tag, self.first_slot, tag_at);
        self.builder
            .ins()
            .store(Self::flags(), value, self.first_slot, value_at);
    }

    /// Reads the `long` that the slot `slot` and the one after it hold: the low half first, as
    /// the interpreter keeps it. It is put together by arithmetic, so the code is the same on
    /// a big-endian machine.
    fn long_of(&mut self, slot: usize) -> Value {
        // the two halves of one value that the code has as 64 bits are that value
        let halves = (self.held(slot), self.held(slot + 1));
        if let (
            Some(Held::Half { of, high: false }),
            Some(Held::Half {
                of: of_the_high,
                high: true,
            }),
        ) = halves
        {
            if of == of_the_high {
                return of;
            }
        }
        let is_in_the_frame = halves == (None, None);
        let (low, high) = (self.value_of(slot), self.value_of(slot + 1));
        let low = self.builder.ins().uextend(types::I64, low);
        let high = self.builder.ins().uextend(types::I64, high);
        let high = self.builder.ins().ishl_imm_u(high, 32);
        let of = self.builder.ins().bor(high, low);
        if is_in_the_frame {
            for (slot, high) in [(slot, false), (slot + 1, true)] {
                self.known.note_a_copy(slot, Held::Half { of, high });
            }
        }
        of
    }

    /// Puts the `long` `value` in the slot `slot` and the one after it, the low half first:
    /// as it is, in a register, for slots of the operand stack, and as its two halves in the
    /// frame for locals.
    fn put_long(&mut self, slot: usize, value: Value) {
        for (slot, high) in [(slot, false), (slot + 1, true)] {
            self.put_slot(slot, Held::Half { of: value, high });
        }
    }

    /// Has the code leave if `fails` is not zero: a check of the instruction at `pc`, which the
    /// method runs with an operand stack of `depth` slots, failed. The frame is written back
    /// as the interpreter has it before that instruction, and the interpreter does the
    /// instruction, and throws. Where the check holds, the code goes on with what is written
    /// next.
    ///
    /// Nothing that the instruction did may be in the frame yet: the interpreter does it
    /// again from the start.
    fn leave_if(&mut self, fails: Value, pc: usize, depth: usize) {
        self.leave_by(&mut None, fails, pc, depth);
    }

    /// Writes the code that leaves at the instruction at `pc`, which the method runs with an
    /// operand stack of `depth` slots: the frame gets what the code has of the operand stack
    /// in registers, and is noted to be at the instruction. The code that goes on beside
    /// this still has what it had in registers.
    ///
    fn leave_at(&mut self, pc: usize, depth: usize) {
        debug_assert!(
            !self.has_put,
            "the instruction at {pc} leaves after it put a value on the operand stack"
        );
        let is_inside = self.inside.is_some();
        match self.is_without_a_frame() {
            true => {
                // the code that goes on beside this makes no frames
                let next = self.next;
                self.make_the_frames(depth);
                self.next = next;
            }
            // with frames made, every slot is in them
            false if is_inside => {}
            false => self.write_what_is_held(depth),
        }
        let (signature, addresses) = self.leaves_at;
        let address = addresses[usize::from(is_inside)];
        let leaves_at = self.builder.ins().iconst(types::I64, address as i64);
        let at = self.builder.ins().iconst(types::I64, pc as i64);
        let deep = self.builder.ins().iconst(types::I64, depth as i64);
        self.builder
            .ins()
            .call_indirect(signature, leaves_at, &[self.context, at, deep]);
        self.builder.ins().jump(self.leave, &[]);
    }

    /// [`Self::leave_if`] for an instruction with more checks than one: all of them leave
    /// by one piece of code, `leaving`, which is written with the first.
    ///
    /// A check of a method that the code has inside does not leave before something is written: the
    /// code gives up, and makes the call of the method (`inside.rs`).
    fn leave_by(&mut self, leaving: &mut Option<Block>, fails: Value, pc: usize, depth: usize) {
        let holds = self.builder.create_block();
        match leaving.or_else(|| self.gives_up()) {
            Some(written) => {
                self.builder.ins().brif(fails, written, &[], holds, &[]);
            }
            None => {
                let block = self.builder.create_block();
                self.builder.set_cold_block(block);
                self.builder.ins().brif(fails, block, &[], holds, &[]);
                self.builder.switch_to_block(block);
                self.leave_at(pc, depth);
                *leaving = Some(block);
            }
        }
        self.builder.switch_to_block(holds);
    }

    /// The object that `reference` refers to, 32 bits that the instruction at `pc` has from
    /// its operand stack of `depth` slots, and what describes the object: where each is
    /// ([`Self::object_at`]).
    fn object_of(
        &mut self,
        reference: Value,
        leaving: &mut Option<Block>,
        pc: usize,
        depth: usize,
    ) -> (Value, Value) {
        let object = self.object_at(reference, leaving, pc, depth);
        (object, self.what_describes(object))
    }

    /// Where the object is that `reference` refers to, 32 bits that the instruction at `pc` has
    /// from its operand stack of `depth` slots. The code reads it from the slot of the reference
    /// in the table of the heap, if it did not read it for this reference before.
    ///
    /// The code leaves at the instruction by `leaving`, with nothing of the instruction
    /// done, where the heap has no object for the reference: it is null, or a number that
    /// is no reference, and its slot is empty. For a reference that is known to be that of an
    /// instance nothing of it is asked.
    fn object_at(
        &mut self,
        reference: Value,
        leaving: &mut Option<Block>,
        pc: usize,
        depth: usize,
    ) -> Value {
        if let Some(object) = self.known.object(reference) {
            return object;
        }
        let object = self.read_the_slot(reference, leaving, pc, depth);
        if self.known.words(reference).is_none() {
            let none = self.builder.ins().icmp_imm_s(IntCC::Equal, object, 0);
            self.leave_by(leaving, none, pc, depth);
        }
        self.known.note_the_object(reference, object);
        object
    }

    /// What the slot of `reference` has in the table of the heap, 64 bits: where its object is,
    /// or zero if there is none, as for null. Where a slot cannot be read that has no memory, the
    /// code leaves for a number that is no reference, as [`Self::object_at`] does.
    fn read_the_slot(
        &mut self,
        reference: Value,
        leaving: &mut Option<Block>,
        pc: usize,
        depth: usize,
    ) -> Value {
        if let Some(object) = self.known.read(reference) {
            return object;
        }
        let way = self.to_an_object;
        let number = self.builder.ins().uextend(types::I64, reference);
        let asks = self.known.words(reference).is_none();
        if let Some(made) = way.made.filter(|_| asks) {
            let made = self.builder.ins().iconst(types::I64, made as i64);
            let made = self.builder.ins().load(types::I64, Self::flags(), made, 0);
            let past = self
                .builder
                .ins()
                .icmp(IntCC::UnsignedGreaterThanOrEqual, number, made);
            self.leave_by(leaving, past, pc, depth);
        }
        // the object was there before anything had a reference to it, and what is read here
        // goes by the reference: no thread sees the slot without the object
        let slots = self.builder.ins().iconst(types::I64, way.slots as i64);
        let slot = self.builder.ins().ishl_imm_u(number, 3);
        let slot = self.builder.ins().iadd(slots, slot);
        let object = self.builder.ins().load(types::I64, Self::flags(), slot, 0);
        self.known.note_what_was_read(reference, object);
        object
    }

    /// What tells the method of a call on an object, by what describes the object, at
    /// `described_by`, and as `told_by` says: 64 bits that are what [`MethodsOfObjects`] has with
    /// the method. Nothing is asked of what describes the object: where it is tells the class, and
    /// whether the object is an instance.
    ///
    /// A place of the table leads to a class with its method (`method_refs::Found`). That is the method
    /// if the class is the one of the object. If another class has the place, or none, the code has
    /// zero, which is no method. So it is for an array: none has a place.
    ///
    /// [`MethodsOfObjects`]: crate::vm::jit::runtime::MethodsOfObjects
    fn told_of_the_method(&mut self, described_by: Value, told_by: ToldBy) -> Value {
        let ToldBy::ATable(table) = told_by else {
            return described_by;
        };
        let place = self.place_of_a_class(described_by, table, PLACES_OF_CLASSES);
        // Another thread can write the place. What is read by it was written before it, and never
        // changes: no order is asked for.
        let flags = Self::flags();
        let found = self.builder.ins().load(types::I64, flags, place, 0);
        let (class_at, method_at) = (Found::CLASS_AT as i32, Found::METHOD_AT as i32);
        let its_class = self.builder.ins().load(types::I64, flags, found, class_at);
        let method = self.builder.ins().load(types::I64, flags, found, method_at);
        let is_it = self
            .builder
            .ins()
            .icmp(IntCC::Equal, its_class, described_by);
        let none = self.builder.ins().iconst(types::I64, 0);
        self.builder.ins().select(is_it, method, none)
    }

    /// Where the place is of the class of an object, by what describes the object, at `described_by`, in
    /// the table at `table`, which has `places` places of 64 bits ([`ClassKey::place`]).
    fn place_of_a_class(&mut self, described_by: Value, table: usize, places: usize) -> Value {
        let below = i64::from(ClassKey::BITS_BELOW_A_PLACE);
        let place = self.builder.ins().ushr_imm_u(described_by, below);
        let place = self.builder.ins().band_imm_u(place, places as i64 - 1);
        let place = self.builder.ins().ishl_imm_u(place, 3);
        let table = self.builder.ins().iconst(types::I64, table as i64);
        self.builder.ins().iadd(table, place)
    }

    /// Whether what describes an object, at `described_by`, is not of the kind `kind`: not
    /// zero if it is of another.
    fn is_not_of_the_kind(&mut self, described_by: Value, kind: u8) -> Value {
        let at = self.to_an_object.kind_at;
        let its_kind = self
            .builder
            .ins()
            .load(types::I8, Self::flags(), described_by, at);
        self.builder
            .ins()
            .icmp_imm_s(IntCC::NotEqual, its_kind, i64::from(kind))
    }

    /// Where the word `word` is of the instance that `reference` refers to, 32 bits that the
    /// instruction at `pc` has from its operand stack of `depth` slots: for a field that the
    /// code reads and writes in place.
    ///
    /// The code leaves at the instruction, with nothing of it done, where the interpreter
    /// fails for the reference: the heap has no object for it ([`Self::object_of`]), the
    /// object is no instance, or the instance has no such word. The interpreter then does
    /// the instruction, and throws.
    fn word_of_an_instance(
        &mut self,
        reference: Value,
        word: usize,
        pc: usize,
        depth: usize,
    ) -> Value {
        let way = self.to_an_object;
        let at = i64::from(way.words_at) + 8 * word as i64;
        let mut leaving = None;
        let object = self.object_at(reference, &mut leaving, pc, depth);
        let known = self.known.words(reference);
        if known.is_some_and(|words| word < words) {
            return self.builder.ins().iadd_imm_s(object, at);
        }

        // what describes the object: an instance, with the word
        let described_by = self.what_describes(object);
        let words = self.builder.ins().load(
            types::I64,
            Self::flags(),
            described_by,
            way.number_of_words_at,
        );
        let short =
            self.builder
                .ins()
                .icmp_imm_u(IntCC::UnsignedLessThanOrEqual, words, word as i64);
        let fails = match known {
            Some(_) => short,
            None => {
                let other = self.is_not_of_the_kind(described_by, way.kind_of_an_instance);
                self.builder.ins().bor(other, short)
            }
        };
        self.leave_by(&mut leaving, fails, pc, depth);
        self.known.note_an_instance(reference, word + 1);
        self.builder.ins().iadd_imm_s(object, at)
    }

    /// The array that `reference` refers to, for the instruction at `pc` with an operand
    /// stack of `depth` slots: where it is, and how many bytes an element of it takes, 64
    /// bits. The code leaves at the instruction by `leaving` where the heap has no object
    /// for the reference ([`Self::object_of`]), and where the object is no array.
    fn array_of(
        &mut self,
        reference: Value,
        leaving: &mut Option<Block>,
        pc: usize,
        depth: usize,
    ) -> (Value, Value, Value) {
        let way = self.to_an_object;
        let (array, described_by) = self.object_of(reference, leaving, pc, depth);
        let other = self.is_not_of_the_kind(described_by, way.kind_of_an_array);
        self.leave_by(leaving, other, pc, depth);
        let element_bytes = self.builder.ins().load(
            types::I64,
            Self::flags(),
            described_by,
            way.element_bytes_at,
        );
        (array, described_by, element_bytes)
    }

    /// Where the element `index` is of the array that `reference` refers to, both 32 bits
    /// that the instruction at `pc` has from its operand stack of `depth` slots: for an
    /// element of `bytes` bytes that the code reads or writes in place. `unsigned` is set for
    /// an instruction that takes an element of two bytes as one with no sign or as one with
    /// a sign: `caload` and `saload`.
    ///
    /// The code leaves at the instruction, with nothing of it done, where the interpreter
    /// fails, and where it does another thing than the code: the heap has no array for the
    /// reference ([`Self::array_of`]), the array has no element at the index, or its elements
    /// are not of that size, or not of that sign. The interpreter then does the instruction.
    fn element_of_an_array(
        &mut self,
        (reference, index): (Value, Value),
        bytes: u8,
        unsigned: Option<bool>,
        pc: usize,
        depth: usize,
    ) -> Value {
        let way = self.to_an_object;
        let mut leaving = None;
        let (array, described_by, element_bytes) =
            self.array_of(reference, &mut leaving, pc, depth);

        // elements of the size, and of the sign, that the instruction takes
        let mut other =
            self.builder
                .ins()
                .icmp_imm_s(IntCC::NotEqual, element_bytes, i64::from(bytes));
        if let Some(unsigned) = unsigned {
            let has_no_sign =
                self.builder
                    .ins()
                    .load(types::I8, Self::flags(), described_by, way.unsigned_at);
            let of_another_sign =
                self.builder
                    .ins()
                    .icmp_imm_s(IntCC::NotEqual, has_no_sign, i64::from(unsigned));
            other = self.builder.ins().bor(other, of_another_sign);
        }
        // An element at the index: a negative index is a large number with no sign, past
        // the bytes of every array.
        let index = self.builder.ins().uextend(types::I64, index);
        let offset = self.builder.ins().imul_imm_s(index, i64::from(bytes));
        let all = self
            .builder
            .ins()
            .load(types::I64, Self::flags(), array, way.bytes_at);
        let past = self
            .builder
            .ins()
            .icmp(IntCC::UnsignedGreaterThanOrEqual, offset, all);
        let fails = self.builder.ins().bor(other, past);
        self.leave_by(&mut leaving, fails, pc, depth);

        let first = self
            .builder
            .ins()
            .iadd_imm_s(array, i64::from(way.elements_at));
        self.builder.ins().iadd(first, offset)
    }

    /// How many elements the array has that `reference` refers to, 32 bits that the
    /// instruction at `pc` has from its operand stack of `depth` slots: 32 bits. The code
    /// leaves at the instruction where the heap has no array for the reference
    /// ([`Self::array_of`]).
    fn length_of_an_array(&mut self, reference: Value, pc: usize, depth: usize) -> Value {
        let mut leaving = None;
        let (array, _, element_bytes) = self.array_of(reference, &mut leaving, pc, depth);
        let at = self.to_an_object.bytes_at;
        let all = self
            .builder
            .ins()
            .load(types::I64, Self::flags(), array, at);
        // an element takes one, two, four or eight bytes: a shift, and no division
        let shift = self.builder.ins().ctz(element_bytes);
        let length = self.builder.ins().ushr(all, shift);
        self.builder.ins().ireduce(types::I32, length)
    }

    /// Reads the `float` of the slot `slot`.
    fn float_of(&mut self, slot: usize) -> Value {
        let bits = self.value_of(slot);
        self.builder
            .ins()
            .bitcast(types::F32, MemFlagsData::new(), bits)
    }

    /// Reads the `double` that the slot `slot` and the one after it hold.
    fn double_of(&mut self, slot: usize) -> Value {
        let bits = self.long_of(slot);
        self.builder
            .ins()
            .bitcast(types::F64, MemFlagsData::new(), bits)
    }

    /// Where the code of the block is that starts at the instruction at `pc`, if the method
    /// gets to one there.
    fn block_at(&self, pc: usize) -> Option<Block> {
        let number = self.blocks.number_of_block_at(pc)?;
        self.of_blocks[number]
    }

    /// Whether a branch of the instruction at `from` to the instruction at `target` has
    /// machine code: the method has a block that starts there.
    fn can_branch_to(&self, target: usize) -> bool {
        self.block_at(target).is_some() && self.blocks.depth_at(target).is_some()
    }

    /// Writes a branch of the instruction at `from` to the instruction at `target`, which
    /// [`Self::can_branch_to`] said yes to. With `taken`, the branch is taken if that is not
    /// zero, and the code goes on at `otherwise` if it is. With no `taken` it is always taken.
    ///
    /// A branch that does not go forward polls first (`docs/jit.md` §4.5): a loop of machine
    /// code that never asks could not be stopped, and a collection would wait for it for
    /// good.
    fn branch_to(&mut self, taken: Option<(Value, Block)>, target: usize, from: usize) {
        // the block ends here: the operand stack is in the frame for whichever comes next
        let depth = self.blocks.depth_at(target).expect("a depth at the target");
        self.end_a_block(depth);
        let first = self.way_to(target, from);
        match taken {
            Some((taken, otherwise)) => self.builder.ins().brif(taken, first, &[], otherwise, &[]),
            None => self.builder.ins().jump(first, &[]),
        };
        self.write_the_polls();
    }

    /// Where a branch of the instruction at `from` to the instruction at `target` goes in the
    /// code: the code of the block that starts at `target`, or, for a branch that does not go
    /// forward, a block that polls first. Such a block is written by
    /// [`Self::write_the_polls`], which whoever asks calls when the branch itself is written.
    fn way_to(&mut self, target: usize, from: usize) -> Block {
        let to = self.block_at(target).expect("a block starts at the target");
        if target > from {
            self.goes_to_inside(target);
            return to;
        }
        if let Some((polls, _)) = self.polls.iter().find(|(_, of)| *of == target) {
            return *polls;
        }
        let polls = self.builder.create_block();
        self.polls.push((polls, target));
        polls
    }

    /// Writes the blocks that [`Self::way_to`] gave out for branches that do not go forward:
    /// each polls, and goes on to the code of the block that its branch goes to.
    ///
    /// The code looks at two flags, that of the thread and that of the heap, and calls the
    /// VM only when one is set. With a collection at every poll, it calls with no look.
    fn write_the_polls(&mut self) {
        for (polls, target) in std::mem::take(&mut self.polls) {
            let to = self.block_at(target).expect("a block starts at the target");
            self.builder.switch_to_block(polls);
            if !self.stress {
                let flags = Self::flags();
                let safepoint = self.safepoint();
                let requested = WAY_TO_THE_FRAMES.requested_at;
                let asked = self
                    .builder
                    .ins()
                    .load(types::I8, flags, safepoint, requested);
                let overfull_flag = overfull_flag() as usize;
                let overfull_flag = self.builder.ins().iconst(types::I64, overfull_flag as i64);
                let overfull = self.builder.ins().load(types::I8, flags, overfull_flag, 0);
                let either = self.builder.ins().bor(asked, overfull);
                let calls = self.builder.create_block();
                self.builder.set_cold_block(calls);
                self.builder.ins().brif(either, calls, &[], to, &[]);
                self.builder.switch_to_block(calls);
            }
            let depth = self.blocks.depth_at(target).expect("a depth at the target");
            let (signature, address) = self.poll;
            let poll = self.builder.ins().iconst(types::I64, address as i64);
            let at = self.builder.ins().iconst(types::I64, target as i64);
            let deep = self.builder.ins().iconst(types::I64, depth as i64);
            let call =
                self.builder
                    .ins()
                    .call_indirect(signature, poll, &[self.context, at, deep]);
            let polled = self.builder.inst_results(call)[0];
            let goes_on = self.builder.ins().icmp_imm_s(IntCC::Equal, polled, GOES_ON);
            self.builder.ins().brif(goes_on, to, &[], self.leave, &[]);
        }
    }

    /// Writes the `float` `value` to the slot `slot`.
    fn put_float(&mut self, slot: usize, value: Value) {
        let bits = self
            .builder
            .ins()
            .bitcast(types::I32, MemFlagsData::new(), value);
        self.put_value(slot, bits);
    }

    /// Writes the `double` `value` to the slot `slot` and the one after it.
    fn put_double(&mut self, slot: usize, value: Value) {
        let bits = self
            .builder
            .ins()
            .bitcast(types::I64, MemFlagsData::new(), value);
        self.put_long(slot, bits);
    }

    /// The remainder of `a` by `b`, two numbers of `float`, or of `double` if `double` is
    /// set: a call of the function of the VM that has it, as the machine has no instruction
    /// for it.
    fn remainder(&mut self, double: bool, a: Value, b: Value) -> Value {
        let (signature, address) = self.remainders[usize::from(double)];
        let function = self.builder.ins().iconst(types::I64, address as i64);
        let call = self
            .builder
            .ins()
            .call_indirect(signature, function, &[a, b]);
        self.calls_a_function = true;
        self.builder.inst_results(call)[0]
    }

    /// Writes the reference `reference`, 32 bits, to the slot `slot`.
    fn put_reference(&mut self, slot: usize, reference: Value) {
        self.put(slot, Slot::TAG_OF_A_REFERENCE, reference);
    }

    /// Reads a field or an element of the type `of` at `place`, in one step that no other thread
    /// gets into. A `volatile` one is seen in one order by all threads, and nothing that comes
    /// after it is read before it (JLS §17.4). For any other there is no such order, and the code
    /// is free to read it once for two reads.
    fn read_from_the_heap(&mut self, of: types::Type, place: Value, is_volatile: bool) -> Value {
        let write = self.builder.ins();
        match is_volatile {
            true => write.atomic_load(of, MemFlagsData::new(), place),
            false => write.load(of, Self::flags(), place, 0),
        }
    }

    /// Writes `value` to a field or an element at `place`, as [`Self::read_from_the_heap`] reads it:
    /// what `written` tells is in order.
    fn write_to_the_heap(&mut self, value: Value, place: Value, written: Written) {
        let is_in_order = match written {
            Written::Volatile => false,
            // the machine has all writes of a thread in their order, or has to be told
            Written::Reference => cfg!(any(target_arch = "x86_64", target_arch = "s390x")),
            Written::Number => true,
        };
        let write = self.builder.ins();
        match is_in_order {
            true => write.store(Self::flags(), value, place, 0),
            false => write.atomic_store(MemFlagsData::new(), value, place),
        };
    }

    /// Has the function of the VM for `new` make an instance by `layout` for the instruction
    /// at `pc`, which the method runs with an operand stack of `depth` slots, and put the
    /// reference to it on the operand stack of the frame. Returns what the function returns:
    /// zero if it did, and another number if the code has to leave.
    fn instance(&mut self, layout: &'static Layout, pc: usize, depth: usize) -> Value {
        // the function can collect the heap: every reference of the frame is in the frame
        self.write_back(depth);
        let (signature, address) = self.of_new;
        let function = self.builder.ins().iconst(types::I64, address as i64);
        let at = self.builder.ins().iconst(types::I64, pc as i64);
        let deep = self.builder.ins().iconst(types::I64, depth as i64);
        let layout = std::ptr::from_ref(layout) as i64;
        let layout = self.builder.ins().iconst(types::I64, layout);
        let call = self.builder.ins().call_indirect(
            signature,
            function,
            &[self.context, at, deep, layout],
        );
        self.calls_a_function = true;
        self.builder.inst_results(call)[0]
    }

    /// Whether the object that `reference` refers to, 32 bits that the instruction at `pc` has from
    /// its operand stack of `depth` slots, is one of the class `class`: 64 bits, [`IS_ONE`],
    /// [`IS_NONE`] or [`NOT_TOLD`]. For null it is what `null_is_one` tells.
    ///
    /// The code looks into the answers of the class by what describes the object. For a class of
    /// object that has no place there it asks a function of the VM (`runtime::cast`), which writes
    /// the place.
    ///
    /// [`IS_ONE`]: crate::vm::jit::runtime::IS_ONE
    /// [`IS_NONE`]: crate::vm::jit::runtime::IS_NONE
    /// [`NOT_TOLD`]: crate::vm::jit::runtime::NOT_TOLD
    fn is_one_of(
        &mut self,
        reference: Value,
        class: &'static ClassRef,
        null_is_one: bool,
        (pc, depth): (usize, usize),
    ) -> Value {
        let done = self.builder.create_block();
        let answer = self.builder.append_block_param(done, types::I64);
        let object = self.read_the_slot(reference, &mut None, pc, depth);
        let known = self.known.clone();
        if self.known.object(reference).is_none() {
            let for_null = self
                .builder
                .ins()
                .iconst(types::I64, i64::from(null_is_one));
            let is_an_object = self.builder.create_block();
            let is_null = self.builder.ins().icmp_imm_s(IntCC::Equal, object, 0);
            self.builder.ins().brif(
                is_null,
                done,
                &[BlockArg::Value(for_null)],
                is_an_object,
                &[],
            );
            self.builder.switch_to_block(is_an_object);
        }

        // the place of what describes the object, and what is there: that, with the answer in its
        // last bit, or something else
        let described_by = self.what_describes(object);
        let places = class.answers().places() as usize;
        let place = self.place_of_a_class(described_by, places, PLACES_OF_ANSWERS);
        let there = self.builder.ins().load(types::I64, Self::flags(), place, 0);
        let answered = self.builder.ins().bxor(there, described_by);
        let is_another =
            self.builder
                .ins()
                .icmp_imm_u(IntCC::UnsignedGreaterThan, answered, IS_ONE);
        let asks = self.builder.create_block();
        self.builder.set_cold_block(asks);
        self.builder
            .ins()
            .brif(is_another, asks, &[], done, &[BlockArg::Value(answered)]);

        self.builder.switch_to_block(asks);
        let (signature, address) = self.of_casts;
        let function = self.builder.ins().iconst(types::I64, address as i64);
        let reference = self.builder.ins().uextend(types::I64, reference);
        let class = std::ptr::from_ref(class) as i64;
        let class = self.builder.ins().iconst(types::I64, class);
        let null_is_one = self
            .builder
            .ins()
            .iconst(types::I64, i64::from(null_is_one));
        let call = self.builder.ins().call_indirect(
            signature,
            function,
            &[reference, class, null_is_one],
        );
        self.calls_a_function = true;
        let told = self.builder.inst_results(call)[0];
        self.builder.ins().jump(done, &[BlockArg::Value(told)]);

        self.builder.switch_to_block(done);
        self.known = known;
        answer
    }

    /// Has the function of the VM for the call `call` make the call of the instruction at
    /// `pc`, which the method runs with an operand stack of `depth` slots, by the constant
    /// `called`. The function makes the frame of the method, and calls its code if it has
    /// any.
    ///
    /// The code goes on with what is written next if the method returned: what it returned
    /// is on the operand stack then. If the frame is elsewhere in the method, as at a handler
    /// of what the call threw, the code goes on at the block that starts there. It leaves
    /// otherwise, with the frames as they are: the loop goes on from them.
    fn call(&mut self, call: Call, called: &'static MethodRef, pc: usize, depth: usize) {
        // the function takes the arguments off the frame, and the VM can look at the frame
        // for as long as the method that is called runs
        self.write_back(depth);
        let (signature, address) = self.of_calls[call as usize];
        let function = self.builder.ins().iconst(types::I64, address as i64);
        let at = self.builder.ins().iconst(types::I64, pc as i64);
        let deep = self.builder.ins().iconst(types::I64, depth as i64);
        let called = std::ptr::from_ref(called) as i64;
        let called = self.builder.ins().iconst(types::I64, called);
        let call = self.builder.ins().call_indirect(
            signature,
            function,
            &[self.context, at, deep, called],
        );
        self.calls_a_function = true;
        // what the method returned is on the operand stack
        self.forget_the_stack();
        let gone = self.builder.inst_results(call)[0];
        self.goes_on_if_it_is_on(gone);
    }

    /// Has the handler do the instruction of a method inside at `pc`, which has its frame, with an
    /// operand stack of `depth` slots. The code goes on with what is written next if the frame is at
    /// `next` then.
    fn step_in_a_frame(&mut self, pc: usize, depth: usize, next: usize) {
        let (signature, address) = self.of_steps;
        let function = self.builder.ins().iconst(types::I64, address as i64);
        let [at, deep, next] =
            [pc, depth, next].map(|number| self.builder.ins().iconst(types::I64, number as i64));
        let arguments = [self.context, at, deep, next];
        let call = self
            .builder
            .ins()
            .call_indirect(signature, function, &arguments);
        self.calls_a_function = true;
        self.forget_the_stack();
        let gone = self.builder.inst_results(call)[0];
        self.goes_on_if_it_is_on(gone);
    }

    /// Goes on with what is written next if `gone`, what a function of the VM returned, is [`ON`].
    /// The code goes to the block with the number `gone` otherwise, or leaves if that is none. A
    /// method inside has no such numbers here: its frame is there, and the code leaves.
    fn goes_on_if_it_is_on(&mut self, gone: Value) {
        let is_on = self.builder.ins().icmp_imm_s(IntCC::Equal, gone, ON);
        let on = self.builder.create_block();
        let (elsewhere, with) = match self.inside {
            Some(_) => (self.leave, None),
            None => (self.dispatch, Some(BlockArg::Value(gone))),
        };
        let with = with.as_slice();
        self.builder.ins().brif(is_on, on, &[], elsewhere, with);
        self.builder.switch_to_block(on);
    }

    /// What the slot `slot` holds, its tag and its value, to put in another slot
    /// ([`Self::put_slot`]): what the code has of it in a register, or the slot read whole
    /// from the frame.
    fn slot(&mut self, slot: usize) -> Held {
        self.held(slot).unwrap_or_else(|| {
            let at = frame::slot_at(slot);
            let whole = self
                .builder
                .ins()
                .load(types::I64, Self::flags(), self.first_slot, at);
            let held = Held::Whole(whole);
            self.known.note_a_copy(slot, held);
            held
        })
    }

    /// Puts `held`, the tag and the value of a slot as [`Self::slot`] gave them, in the slot
    /// `slot`: in a register for a slot of the operand stack, and in the frame for a local.
    fn put_slot(&mut self, slot: usize, held: Held) {
        if !self.hold(slot, held) {
            self.write_slot(slot, held);
            self.known.note_a_copy(slot, held);
        }
    }

    /// Writes `whole`, the tag and the value of a slot as 64 bits, to the slot `slot` of the
    /// frame.
    fn write_whole(&mut self, slot: usize, whole: Value) {
        let at = frame::slot_at(slot);
        self.builder
            .ins()
            .store(Self::flags(), whole, self.first_slot, at);
    }
}

#[cfg(test)]
thread_local! {
    /// For a unit test: whether the code that this thread makes calls the VM at each of its
    /// polls, as it does with a collection at every poll.
    pub(in crate::vm::jit) static CALLS_AT_EVERY_POLL: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// Whether the code calls the VM at each of its polls, with no look at a flag: with a
/// collection at every poll (`-XX:+GCStressAtSafepoints`).
fn calls_at_every_poll() -> bool {
    #[cfg(test)]
    if CALLS_AT_EVERY_POLL.with(std::cell::Cell::get) {
        return true;
    }
    gc::stress()
}

/// Writes the machine code of the instruction `op` at `pc` with the operands `operands`,
/// which the method runs with an operand stack of `depth` slots, if the instruction is one
/// that has machine code. `otherwise` is the code of the block after the instruction, where a
/// branch that is not taken goes on. Returns where the code is after it, or `None` if the
/// instruction has no machine code.
fn in_machine_code(
    code: &mut Code<'_, '_>,
    op: u8,
    operands: &[u8],
    pc: usize,
    depth: usize,
    otherwise: Option<Block>,
) -> Option<Flow> {
    let goes_on = constants::translate(code, op, operands, depth)
        || loads::translate(code, op, operands, depth)
        || stores::translate(code, op, operands, depth)
        || stack::translate(code, op, depth)
        || math::translate(code, op, operands, pc, depth)
        || conversions::translate(code, op, depth)
        || fields::translate(code, op, operands, pc, depth)
        || static_fields::translate(code, op, operands, depth)
        || arrays::translate(code, op, pc, depth)
        || objects::translate(code, op, operands, pc, depth)
        || lambdas::translate(code, op, operands, pc, depth)
        || calls::translate(code, op, operands, pc, depth);
    if goes_on {
        return Some(Flow::On);
    }
    comparisons::translate(code, op, operands, pc, depth, otherwise)
        .or_else(|| control::translate(code, op, operands, pc, depth))
        .or_else(|| extended::translate(code, op, operands, pc, depth, otherwise))
}

/// Where a branch of the instruction at `pc` goes, whose operand is two bytes: so far from
/// the instruction, forward or backward.
fn target_of(operands: &[u8], pc: usize) -> usize {
    let offset = i16::from_be_bytes([operands[0], operands[1]]);
    pc.wrapping_add_signed(isize::from(offset))
}

/// Generates the machine code of a method with the code `code`, cut into `blocks`, for a
/// frame whose slots are `slots`. `refs` is what the interpreter has found of the constants
/// of the method's class, if anything is kept of it. An instruction that has no machine code
/// is a call of `runtime::step`.
pub(in crate::vm::jit) fn translate(
    generator: &Generator,
    code: &[u8],
    blocks: &Blocks,
    slots: Slots,
    refs: Option<&'static Refs>,
    of_the_method: OfTheMethod,
) -> Result<Translated, String> {
    translate_to_call(
        generator,
        code,
        blocks,
        slots,
        refs,
        of_the_method,
        [step, step_that_waits],
    )
}

/// [`translate`] with `steps` as the functions that the code calls for an instruction it has
/// no machine code for, and for one that waits for what the interpreter has not found: a unit
/// test has one that stops the code where the test says.
pub(in crate::vm::jit) fn translate_to_call(
    generator: &Generator,
    code: &[u8],
    blocks: &Blocks,
    slots: Slots,
    refs: Option<&'static Refs>,
    of_the_method: OfTheMethod,
    steps: [extern "C" fn(*mut c_void, u64, u64, u64) -> i64; 2],
) -> Result<Translated, String> {
    // the code calls the VM by its address: nothing is linked
    let [step, step_that_waits] = steps.map(|step| step as *const () as usize);
    let mut made = Made::default();
    let mut waiting = 0;
    let (entry, bytes) = generator.method(|builder, given, call_conv| {
        let (context, first_slot, next, way_in) = (given[0], given[1], given[2], given[3]);
        let mut step_signature = Signature::new(call_conv);
        for _ in 0..4 {
            step_signature.params.push(AbiParam::new(types::I64));
        }
        step_signature.returns.push(AbiParam::new(types::I64));
        let step_signature = builder.import_signature(step_signature);
        let mut leaves_at_signature = Signature::new(call_conv);
        for _ in 0..3 {
            leaves_at_signature.params.push(AbiParam::new(types::I64));
        }
        let leaves_at_signature = builder.import_signature(leaves_at_signature);
        let mut poll_signature = Signature::new(call_conv);
        for _ in 0..3 {
            poll_signature.params.push(AbiParam::new(types::I64));
        }
        poll_signature.returns.push(AbiParam::new(types::I64));
        let poll_signature = builder.import_signature(poll_signature);
        // the remainder of two numbers of `float`, and of two of `double`
        let remainders = [
            (types::F32, frem as *const () as usize),
            (types::F64, drem as *const () as usize),
        ]
        .map(|(of, address)| {
            let mut signature = Signature::new(call_conv);
            signature.params.push(AbiParam::new(of));
            signature.params.push(AbiParam::new(of));
            signature.returns.push(AbiParam::new(of));
            (builder.import_signature(signature), address)
        });
        // a field of an instance, read and written: the place of the operands, the word of
        // the field and what it holds
        let mut field_signature = Signature::new(call_conv);
        for _ in 0..3 {
            field_signature.params.push(AbiParam::new(types::I64));
        }
        field_signature.returns.push(AbiParam::new(types::I64));
        let field_signature = builder.import_signature(field_signature);
        // `new`: what `step` gets, with the layout of the class where `step` has the next pc
        let of_new = (step_signature, new_instance as *const () as usize);
        let with_no_frame = instance_if_there_is_room as *const () as usize;
        let of_new_with_no_frame = (field_signature, with_no_frame);
        // a cast: the place of the reference, the class, and which of the two it is
        let of_casts = (field_signature, cast as *const () as usize);
        // a store of a reference in an array: the array, the index and the reference
        let of_stores = (field_signature, store_a_reference as *const () as usize);
        // a call: what `step` gets, with the constant of the method where `step` has the
        // next pc. In the order of `Call`.
        let of_calls = [
            (step_signature, call_static as *const () as usize),
            (step_signature, call_special as *const () as usize),
            (step_signature, call_virtual as *const () as usize),
            (step_signature, call_interface as *const () as usize),
        ];

        let dispatch = builder.create_block();
        let gone_to = builder.append_block_param(dispatch, types::I64);
        let leave = builder.create_block();
        // a block that the method does not get to has no code
        let of_blocks: Vec<_> = blocks
            .blocks()
            .iter()
            .map(|block| block.depth.map(|_| builder.create_block()))
            .collect();

        let given = [context, first_slot, next];
        let no_room_for_frames = frames::has_no_room_for_frames(builder, given);
        let mut code_of_the_method = Code {
            builder,
            first_slot,
            slots,
            context,
            leave,
            leaves_at: (
                leaves_at_signature,
                [
                    leaves_at as *const () as usize,
                    leaves_inside_at as *const () as usize,
                ],
            ),
            poll: (poll_signature, poll as *const () as usize),
            next,
            stress: calls_at_every_poll(),
            blocks: TheBlocks::OfTheMethod(blocks),
            of_blocks,
            polls: Vec::new(),
            bytecode: code,
            remainders,
            calls_a_function: false,
            refs,
            of_new,
            of_new_with_no_frame,
            of_casts,
            of_stores,
            of_calls,
            dispatch,
            to_an_object: way_to_an_object(),
            held: Vec::new(),
            known: Known::default(),
            has_put: false,
            inside: None,
            meeting: Meeting::default(),
            bytes_inside: 0,
            has_failed: false,
            of_the_method,
            of_the_code: step_signature,
            of_steps: (step_signature, step),
            no_room_for_frames,
        };
        if let Some(words) = of_the_method.words_of_this {
            if reads_fields_of_this(code) {
                code_of_the_method.find_this(words);
            }
        }
        let known_where_entered = std::mem::take(&mut code_of_the_method.known);
        // a call enters the method at its start, which is its first block
        let first_block = code_of_the_method.of_blocks.first().copied().flatten();
        let builder = &mut *code_of_the_method.builder;
        let to = [BlockArg::Value(way_in)];
        match first_block {
            Some(first) => builder.ins().brif(way_in, dispatch, &to, first, &[]),
            None => builder.ins().jump(dispatch, &to),
        };

        // Any number that is not that of a block leaves: `LEFT`, which `step` gives when the
        // frame is not the one on top, among them.
        builder.switch_to_block(dispatch);
        let mut by_number = Switch::new();
        for (number, of_block) in code_of_the_method.of_blocks.iter().enumerate() {
            if let Some(of_block) = of_block {
                by_number.set_entry(number as u128, *of_block);
            }
        }
        let builder = &mut *code_of_the_method.builder;
        by_number.emit(builder, gone_to, leave);

        builder.switch_to_block(leave);
        let left = builder.ins().iconst(types::I64, LEFT);
        builder.ins().return_(&[left]);

        for (number, block) in blocks.blocks().iter().enumerate() {
            let Some(of_block) = code_of_the_method.of_blocks[number] else {
                continue;
            };
            // the block after this one, if the method gets to it
            let next_block = code_of_the_method
                .of_blocks
                .get(number + 1)
                .copied()
                .flatten();
            code_of_the_method.builder.switch_to_block(of_block);
            // whichever way the code got here, the operand stack is in the frame
            code_of_the_method.held.clear();
            code_of_the_method.known = known_where_entered.clone();
            // whether the code written last goes on to what is written next
            let mut goes_on_here = true;
            let mut pc = block.start;
            while pc < block.end {
                let length = instruction_length(code, pc)
                    .ok_or_else(|| format!("the instruction at {pc} is cut short"))?;
                let next = pc + length;
                let op = code[pc];
                let depth = blocks
                    .depth_at(pc)
                    .ok_or_else(|| format!("no depth of the operand stack at {pc}"))?;
                let operands = &code[pc + 1..next];
                // a branch that is not taken goes on at the block after its own
                let otherwise = next_block.filter(|_| next == block.end);
                code_of_the_method.start_an_instruction(depth);
                let flow =
                    in_machine_code(&mut code_of_the_method, op, operands, pc, depth, otherwise);
                if let Some(flow) = flow {
                    match std::mem::take(&mut code_of_the_method.calls_a_function) {
                        true => made.by_a_function += 1,
                        false => made.in_machine_code += 1,
                    }
                    goes_on_here = flow == Flow::On;
                    pc = next;
                    if flow == Flow::Ended && pc < block.end {
                        return Err(format!("the branch at {} is not the last of its block", pc));
                    }
                    continue;
                }

                if matches!(op, IRETURN..=RETURN) {
                    frames::return_(&mut code_of_the_method, op, depth);
                }
                // by the handler, which reads the frame and writes it
                code_of_the_method.write_back(depth);
                let builder = &mut *code_of_the_method.builder;
                let goes_on = goes_on_to_the_next(op);
                // where the code goes on if the frame is at the next instruction
                let on = if next < block.end {
                    builder.create_block()
                } else {
                    next_block.filter(|_| goes_on).unwrap_or(leave)
                };
                // A return has the handler of the returns by a function of its own, which
                // gets the instruction where the step gets the next pc: the step would read
                // the instruction, and look for its handler among all.
                // An instruction that waits for what the interpreter has not found is
                // counted by its step: its method is compiled again when it has waited long.
                let waits = waits_for_what_is_not_found(refs, op, operands);
                waiting += usize::from(waits);
                let step = if waits { step_that_waits } else { step };
                let (function, last) = match op {
                    IRETURN..=RETURN => (return_ as *const () as usize, i64::from(op)),
                    _ if goes_on => (step, next as i64),
                    _ => (step, NO_NEXT),
                };
                let function = builder.ins().iconst(types::I64, function as i64);
                let at = builder.ins().iconst(types::I64, pc as i64);
                let deep = builder.ins().iconst(types::I64, depth as i64);
                let last = builder.ins().iconst(types::I64, last);
                let call = builder.ins().call_indirect(
                    step_signature,
                    function,
                    &[context, at, deep, last],
                );
                let gone = builder.inst_results(call)[0];
                let is_on = builder.ins().icmp_imm_s(IntCC::Equal, gone, ON);
                builder
                    .ins()
                    .brif(is_on, on, &[], dispatch, &[BlockArg::Value(gone)]);
                made.by_the_handler += 1;

                goes_on_here = next < block.end;
                if goes_on_here {
                    builder.switch_to_block(on);
                    // the handler wrote the frame
                    code_of_the_method.forget_the_stack();
                }
                pc = next;
            }
            if goes_on_here {
                // The block ends in machine code, which goes on to the block after it. Machine
                // code does not leave: the frame would not be at its instruction.
                let next_block = next_block
                    .ok_or_else(|| format!("the code runs off the block that ends at {pc}"))?;
                let depth = blocks
                    .depth_at(pc)
                    .ok_or_else(|| format!("no depth of the operand stack at {pc}"))?;
                code_of_the_method.write_back(depth);
                code_of_the_method.builder.ins().jump(next_block, &[]);
            }
        }
        match code_of_the_method.has_failed {
            true => Err("an instruction of a method inside has no machine code".to_string()),
            false => Ok(()),
        }
    })?;
    made.bytes = bytes;
    Ok(Translated {
        entry,
        made,
        waiting,
    })
}

/// Whether the method with the code `bytecode`, which is called on an object, reads or writes a
/// field right after it had that object from its first local, and never writes that local.
fn reads_fields_of_this(bytecode: &[u8]) -> bool {
    let (mut pc, mut reads, mut has_this) = (0, false, false);
    while let Some(length) = instruction_length(bytecode, pc).filter(|length| *length > 0) {
        let op = bytecode[pc];
        reads |= has_this && op == GETFIELD;
        // the value that is written comes between the two
        reads |= op == PUTFIELD;
        has_this = op == ALOAD_0;
        if plan::stores_to(bytecode, pc, 0) {
            return false;
        }
        pc += length;
    }
    reads
}

/// Whether a method goes on from the instruction `op` to the one after it in the code, on one
/// way at the least: every instruction but an unconditional branch, a switch, a return and
/// `athrow`.
fn goes_on_to_the_next(op: u8) -> bool {
    !matches!(
        op,
        GOTO | GOTO_W | TABLESWITCH | LOOKUPSWITCH | IRETURN..=RETURN | ATHROW
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::heap::layout::testing::layout;
    use crate::vm::jit::both_ways::{run_both_ways, BothWays};
    use crate::vm::method_area::class_refs::ClassRef;
    use crate::vm::method_area::constant_refs::Loaded;
    use crate::vm::method_area::java_method::JavaMethod;
    use crate::vm::method_area::method_refs::{MethodRef, Target};
    use crate::vm::stack::slot::Slot;
    use crate::vm::stack::stack_frame::StackFrame;
    use std::collections::HashSet;
    use std::sync::Arc;

    /// A method with no code, for a constant that names one.
    fn a_method(name: &str) -> Arc<JavaMethod> {
        Arc::new(JavaMethod::new(
            "()V".parse().unwrap(),
            "Waits",
            &format!("{name}:()V"),
            None,
            false,
            Vec::new(),
            0,
            name,
            None,
            None,
            HashSet::new(),
            None,
            0,
        ))
    }

    #[test]
    fn should_tell_an_instruction_that_waits_for_what_the_interpreter_has_not_found() {
        let refs = Refs::for_a_test(16);
        let waits = |op: u8, index: u8| waits_for_what_is_not_found(Some(refs), op, &[0, index]);
        // nothing is found yet: every instruction that names a field, a class or a method
        // waits
        let all = [
            GETFIELD,
            PUTFIELD,
            GETSTATIC,
            PUTSTATIC,
            NEW,
            CHECKCAST,
            INSTANCEOF,
            INVOKESTATIC,
            INVOKESPECIAL,
            INVOKEVIRTUAL,
            INVOKEINTERFACE,
        ];
        for op in all {
            assert!(waits(op, 1), "{op}");
            // and none of a class that keeps nothing has anything to wait for
            assert!(!waits_for_what_is_not_found(None, op, &[0, 1]), "{op}");
        }
        // an instruction that names no such thing does not wait, nor one that is cut short
        for op in [NOP, IADD, LDC, GOTO, IRETURN, ANEWARRAY] {
            assert!(!waits(op, 1), "{op}");
        }
        assert!(!waits_for_what_is_not_found(Some(refs), GETFIELD, &[0]));

        // a field of an instance that is found
        let of_a_class = layout(990_600, 16, &[("Waits", &[("number", "I")])]);
        refs.fields()
            .note(2, of_a_class.field("Waits", "number").unwrap(), false);
        assert!(!waits(GETFIELD, 2) && !waits(PUTFIELD, 2));
        // which is no static field
        assert!(waits(GETSTATIC, 2));

        // a class that is read: a cast has it, and `new` waits for its layout
        let class = refs
            .classes()
            .get_or_read(3, || Ok(ClassRef::new("Waits".to_string())))
            .unwrap();
        assert!(!waits(CHECKCAST, 3) && !waits(INSTANCEOF, 3));
        assert!(waits(NEW, 3));
        class.keep_of_new(of_a_class);
        assert!(!waits(NEW, 3));

        // A constant of a method that is read: a call on an object has what it goes by. A
        // call of the one method that the constant names waits for that method, each
        // instruction for its own.
        let called = refs
            .methods()
            .get_or_read(4, || MethodRef::new("Waits".to_string(), "m", "()V", false))
            .unwrap();
        assert!(!waits(INVOKEVIRTUAL, 4) && !waits(INVOKEINTERFACE, 4));
        assert!(waits(INVOKESTATIC, 4) && waits(INVOKESPECIAL, 4));
        called.keep_of_static(Target::new(a_method("m")).unwrap());
        assert!(!waits(INVOKESTATIC, 4));
        assert!(waits(INVOKESPECIAL, 4));
        called.keep_of_special(Target::new(a_method("m")).unwrap());
        assert!(!waits(INVOKESPECIAL, 4));
    }

    #[test]
    fn should_tell_that_a_load_of_a_constant_waits_until_the_constant_is_loaded() {
        let refs = Refs::for_a_test_that_loads(8, [(1, false), (2, true)]);
        let waits =
            |op: u8, operands: &[u8]| waits_for_what_is_not_found(Some(refs), op, operands);
        // `ldc` has its constant in one byte, and the other two have theirs in two
        assert!(waits(LDC, &[1]) && waits(LDC_W, &[0, 1]) && waits(LDC2_W, &[0, 2]));
        // a constant that the class has no place for is never kept: its load waits for
        // nothing
        assert!(!waits(LDC, &[4]) && !waits(LDC_W, &[0, 4]) && !waits(LDC2_W, &[0, 4]));
        // nor does an instruction that is cut short, or one of a class that keeps nothing
        assert!(!waits(LDC, &[]) && !waits(LDC_W, &[0]));
        assert!(!waits_for_what_is_not_found(None, LDC, &[1]));

        refs.constants().keep(1, Loaded::Value(7));
        assert!(!waits(LDC, &[1]) && !waits(LDC_W, &[0, 1]));
        assert!(waits(LDC2_W, &[0, 2]));
        refs.constants().keep(2, Loaded::Wide(7));
        assert!(!waits(LDC2_W, &[0, 2]));
    }

    /// The locals of the tests of the operand stack: a number, a reference, a `long` in two
    /// slots, a number, and a reference.
    fn set_up(frame: &mut StackFrame) {
        let locals = [
            Slot::Value(40),
            Slot::Ref(21),
            Slot::Value(5),
            Slot::Value(6),
            Slot::Value(9),
            Slot::Ref(77),
        ];
        for (index, slot) in locals.into_iter().enumerate() {
            frame.set_local_slot(index, slot);
        }
    }

    #[test]
    fn should_have_the_operand_stack_in_the_frame_where_a_block_ends() {
        //  0 aload 5, 2 iload_0, 3 iload 6, 5 ifeq 12, 8 iconst_1, 9 goto 13, 12 iconst_2,
        // 13 iadd, 14 return: a reference and a number are on the operand stack where three
        // blocks end, by a branch that is taken, by one that is not, and with no branch
        let bytecode = [
            ALOAD, 5, ILOAD_0, ILOAD, 6, IFEQ, 0, 7, ICONST_1, GOTO, 0, 4, ICONST_2, IADD, RETURN,
        ];
        for (chooses, sum) in [(0, 42), (1, 41), (-5, 41)] {
            let ((_, _, stack), made) = run_both_ways(&bytecode, |frame| {
                set_up(frame);
                frame.set_local_slot(6, Slot::Value(chooses));
            });
            // the frame is the interpreter's, tags and all
            assert_eq!(stack, [Slot::Ref(77), Slot::Value(sum)], "{chooses}");
            // every instruction but the return is machine code
            assert_eq!(made.by_the_handler, 1);
        }
    }

    #[test]
    fn should_have_the_operand_stack_in_the_frame_at_a_switch() {
        //  0 lload_2, 1 aload_1, 2 iload 6, 4 tableswitch (to 28 by default and for 0, to 31
        // for 1), 28 pop, 29 aload 5, 31 dup, 32 return: a `long` and a reference are below
        // the key, and the reference is another one on one of the two ways
        #[rustfmt::skip]
        let bytecode = [
            LLOAD_2, ALOAD_1, ILOAD, 6,
            TABLESWITCH, 0, 0, 0,
            0, 0, 0, 24,
            0, 0, 0, 0,
            0, 0, 0, 1,
            0, 0, 0, 24,
            0, 0, 0, 27,
            POP, ALOAD, 5,
            DUP, RETURN,
        ];
        for (key, reference) in [(0, 77), (1, 21), (7, 77), (-1, 77)] {
            let ((_, _, stack), _) = run_both_ways(&bytecode, |frame| {
                set_up(frame);
                frame.set_local_slot(6, Slot::Value(key));
            });
            let expected = [
                Slot::Value(5),
                Slot::Value(6),
                Slot::Ref(reference),
                Slot::Ref(reference),
            ];
            assert_eq!(stack, expected, "{key}");
        }
    }

    #[test]
    fn should_write_the_operand_stack_to_the_frame_when_the_code_leaves() {
        //  0 iload_0, 1 aload_1, 2 dup, 3 lload_2, 4 iload 4, 6 iconst_0, 7 idiv, 8 return:
        // the division by zero leaves, with five slots below its two operands
        let both_ways = BothWays::of(&[
            ILOAD_0, ALOAD_1, DUP, LLOAD_2, ILOAD, 4, ICONST_0, IDIV, RETURN,
        ]);
        let (pc, _, stack) = both_ways.run_the_code(set_up);
        // The frame is at the division, as it is before the interpreter does it: what the
        // code had in registers is in it, each slot with its tag.
        assert_eq!(pc, 7);
        assert_eq!(
            stack,
            [
                Slot::Value(40),
                Slot::Ref(21),
                Slot::Ref(21),
                Slot::Value(5),
                Slot::Value(6),
                Slot::Value(9),
                Slot::Value(0),
            ]
        );
    }

    #[test]
    fn should_read_a_slot_that_was_moved_whole_as_its_value() {
        //  0 aload_1, 1 dup, 2 if_acmpne 9, 5 iload_0, 6 goto 10, 9 iconst_m1, 10 aload 5,
        // 12 ifnull 17, 15 iconst_3, 16 iadd, 17 return: references that the code has
        // whole, in registers, are compared by their values
        let bytecode = [
            ALOAD_1, DUP, IF_ACMPNE, 0, 7, ILOAD_0, GOTO, 0, 4, ICONST_M1, ALOAD, 5, IFNULL, 0, 5,
            ICONST_3, IADD, RETURN,
        ];
        let ((_, _, stack), made) = run_both_ways(&bytecode, set_up);
        assert_eq!(stack, [Slot::Value(43)]);
        assert_eq!(made.by_the_handler, 1);
        // and null for the second of them
        let ((_, _, stack), _) = run_both_ways(&bytecode, |frame| {
            set_up(frame);
            frame.set_local_slot(5, Slot::Ref(0));
        });
        assert_eq!(stack, [Slot::Value(40)]);
    }

    #[rstest::rstest]
    #[case::reads_one(&[ALOAD_0, GETFIELD, 0, 1, IRETURN], true)]
    #[case::writes_one(&[ALOAD_0, ILOAD_1, PUTFIELD, 0, 1, RETURN], true)]
    #[case::of_another_object(&[ALOAD_1, GETFIELD, 0, 1, IRETURN], false)]
    #[case::hands_itself_on(&[ALOAD_0, ARETURN], false)]
    #[case::writes_its_first_local(
        &[ALOAD_0, GETFIELD, 0, 1, ALOAD_1, ASTORE_0, IRETURN], false)]
    #[case::writes_it_by_wide(
        &[ALOAD_0, GETFIELD, 0, 1, ALOAD_1, WIDE, ASTORE, 0, 0, IRETURN], false)]
    fn should_tell_whether_a_method_reads_fields_of_its_object(
        #[case] bytecode: &[u8],
        #[case] reads: bool,
    ) {
        assert_eq!(reads_fields_of_this(bytecode), reads);
    }

    #[test]
    fn should_tell_the_instructions_that_never_go_on_to_the_next() {
        for op in [
            GOTO,
            GOTO_W,
            TABLESWITCH,
            LOOKUPSWITCH,
            IRETURN,
            ARETURN,
            RETURN,
            ATHROW,
        ] {
            assert!(!goes_on_to_the_next(op), "{op}");
        }
        for op in [
            NOP,
            ILOAD_0,
            IADD,
            IFEQ,
            IF_ICMPGE,
            IFNULL,
            INVOKESTATIC,
            GETFIELD,
            NEW,
        ] {
            assert!(goes_on_to_the_next(op), "{op}");
        }
    }
}
