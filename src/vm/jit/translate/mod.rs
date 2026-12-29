//! From the blocks of a method to the intermediate code of Cranelift, which makes the machine
//! code: with `code.rs` the one place that names Cranelift (`docs/jit.md` §5).
//!
//! What is made of a method is one function:
//!
//! ```text
//!  function(context, slots, way in)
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
//! writes the slots of the frame where they lie, and calls nothing. Every other instruction is
//! done by the function of the interpreter for one instruction (`runtime::step`), which is
//! what makes the compiler complete.
//!
//! Machine code does not keep the pc of the frame, nor the depth of its operand stack: both
//! are known for every instruction when the method is compiled. `step` gets them with each
//! call, and writes them to the frame before the VM looks at it. After `step` the frame is at
//! the next instruction, at the start of another block (a branch was taken, or a handler of
//! this frame caught what the instruction threw), or it is no longer the one on top, and the
//! code leaves: a call, a return, an exception that another frame handles. The code leaves
//! nowhere else, so a frame that the code left is always as the interpreter has it.

mod constants;
mod loads;
mod stack;
mod stores;

use super::blocks::Blocks;
use super::code::Generator;
use super::frame::{self, Slots};
use super::log::Made;
use super::runtime::{step, Entry, LEFT, ON};
use crate::vm::execution_engine::bytecode::instruction_length;
use crate::vm::execution_engine::opcode::*;
use crate::vm::stack::slot::Slot;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{
    types, AbiParam, BlockArg, InstBuilder, MemFlagsData, Signature, Value,
};
use cranelift_frontend::{FunctionBuilder, Switch};
use std::ffi::c_void;

/// What became of a method.
pub(in crate::vm::jit) struct Translated {
    /// Its machine code: a function of what `step` is handed back, of where the slots of the
    /// frame are, and of the number of the block to start at. It returns nothing: it leaves,
    /// and the frames tell the rest.
    pub(in crate::vm::jit) entry: Entry,
    /// How many of its instructions are done each way, and how many bytes the code is.
    pub(in crate::vm::jit) made: Made,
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
/// bits: the code is then the same on a big-endian machine.
struct Code<'a, 'b> {
    builder: &'a mut FunctionBuilder<'b>,
    /// Where the first slot of the frame is.
    first_slot: Value,
    /// Which slot is which.
    slots: Slots,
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

    /// Reads the value of the slot `slot`, whatever its tag is.
    fn value_of(&mut self, slot: usize) -> Value {
        let at = frame::value_at(slot);
        self.builder
            .ins()
            .load(types::I32, Self::flags(), self.first_slot, at)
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
        let null = self.builder.ins().iconst(types::I32, 0);
        self.put(slot, Slot::TAG_OF_A_REFERENCE, null);
    }

    fn put(&mut self, slot: usize, tag: u32, value: Value) {
        let tag = self.builder.ins().iconst(types::I32, i64::from(tag));
        let (tag_at, value_at) = (frame::tag_at(slot), frame::value_at(slot));
        self.builder
            .ins()
            .store(Self::flags(), tag, self.first_slot, tag_at);
        self.builder
            .ins()
            .store(Self::flags(), value, self.first_slot, value_at);
    }

    /// Reads the slot `slot` whole: its tag and its value.
    fn whole(&mut self, slot: usize) -> Value {
        let at = frame::slot_at(slot);
        self.builder
            .ins()
            .load(types::I64, Self::flags(), self.first_slot, at)
    }

    /// Writes `whole`, the tag and the value of a slot as [`Self::whole`] read them, to the
    /// slot `slot`.
    fn put_whole(&mut self, slot: usize, whole: Value) {
        let at = frame::slot_at(slot);
        self.builder
            .ins()
            .store(Self::flags(), whole, self.first_slot, at);
    }
}

/// Writes the machine code of the instruction `op` with the operands `operands`, which the
/// method runs with an operand stack of `depth` slots, if the instruction is one that has
/// machine code. Returns whether it is.
fn in_machine_code(code: &mut Code<'_, '_>, op: u8, operands: &[u8], depth: usize) -> bool {
    constants::translate(code, op, operands, depth)
        || loads::translate(code, op, operands, depth)
        || stores::translate(code, op, operands, depth)
        || stack::translate(code, op, depth)
}

/// Generates the machine code of a method with the code `code`, cut into `blocks`, for a
/// frame whose slots are `slots`. The one function of the VM that the code calls is
/// `runtime::step`.
pub(in crate::vm::jit) fn translate(
    generator: &Generator,
    code: &[u8],
    blocks: &Blocks,
    slots: Slots,
) -> Result<Translated, String> {
    translate_to_call(generator, code, blocks, slots, step)
}

/// [`translate`] with `step` as the function that the code calls for an instruction it has
/// no machine code for: a unit test has one that stops the code where the test says.
pub(in crate::vm::jit) fn translate_to_call(
    generator: &Generator,
    code: &[u8],
    blocks: &Blocks,
    slots: Slots,
    step: extern "C" fn(*mut c_void, u64, u64, u64) -> i64,
) -> Result<Translated, String> {
    // the code calls the VM by its address: nothing is linked
    let step = step as *const () as usize;
    let mut made = Made::default();
    let (entry, bytes) = generator.method(|builder, given, call_conv| {
        let (context, first_slot, way_in) = (given[0], given[1], given[2]);
        let mut step_signature = Signature::new(call_conv);
        for _ in 0..4 {
            step_signature.params.push(AbiParam::new(types::I64));
        }
        step_signature.returns.push(AbiParam::new(types::I64));
        let step_signature = builder.import_signature(step_signature);

        let dispatch = builder.create_block();
        let gone_to = builder.append_block_param(dispatch, types::I64);
        let leave = builder.create_block();
        // a block that the method does not get to has no code
        let of_blocks: Vec<_> = blocks
            .blocks()
            .iter()
            .map(|block| block.depth.map(|_| builder.create_block()))
            .collect();

        builder.ins().jump(dispatch, &[BlockArg::Value(way_in)]);

        // Any number that is not that of a block leaves: `LEFT`, which `step` gives when the
        // frame is not the one on top, among them.
        builder.switch_to_block(dispatch);
        let mut by_number = Switch::new();
        for (number, of_block) in of_blocks.iter().enumerate() {
            if let Some(of_block) = of_block {
                by_number.set_entry(number as u128, *of_block);
            }
        }
        by_number.emit(builder, gone_to, leave);

        builder.switch_to_block(leave);
        builder.ins().return_(&[]);

        let mut code_of_the_method = Code {
            builder,
            first_slot,
            slots,
        };
        for (number, block) in blocks.blocks().iter().enumerate() {
            let Some(of_block) = of_blocks[number] else {
                continue;
            };
            // the block after this one, if the method gets to it
            let next_block = of_blocks.get(number + 1).copied().flatten();
            code_of_the_method.builder.switch_to_block(of_block);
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
                if in_machine_code(&mut code_of_the_method, op, operands, depth) {
                    made.in_machine_code += 1;
                    pc = next;
                    continue;
                }

                // by the handler
                let builder = &mut *code_of_the_method.builder;
                let goes_on = goes_on_to_the_next(op);
                // where the code goes on if the frame is at the next instruction
                let on = if next < block.end {
                    builder.create_block()
                } else {
                    next_block.filter(|_| goes_on).unwrap_or(leave)
                };
                let step = builder.ins().iconst(types::I64, step as i64);
                let at = builder.ins().iconst(types::I64, pc as i64);
                let deep = builder.ins().iconst(types::I64, depth as i64);
                let next_pc = if goes_on { next as i64 } else { NO_NEXT };
                let next_pc = builder.ins().iconst(types::I64, next_pc);
                let call = builder.ins().call_indirect(
                    step_signature,
                    step,
                    &[context, at, deep, next_pc],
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
                }
                pc = next;
            }
            if goes_on_here {
                // The block ends in machine code, which goes on to the block after it. Machine
                // code does not leave: the frame would not be at its instruction.
                let next_block = next_block
                    .ok_or_else(|| format!("the code runs off the block that ends at {pc}"))?;
                code_of_the_method.builder.ins().jump(next_block, &[]);
            }
        }
        Ok(())
    })?;
    made.bytes = bytes;
    Ok(Translated { entry, made })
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
