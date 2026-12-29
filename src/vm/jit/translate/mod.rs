//! From the blocks of a method to the intermediate code of Cranelift, which makes the machine
//! code: with `code.rs` the one place that names Cranelift (`docs/jit.md` §5).
//!
//! This is the first compiler, and it is complete: it has machine code for no instruction, and
//! does every one by the function of the interpreter for one instruction
//! (`runtime::step`). What it makes of a method is the shape that every later step fills in:
//!
//! ```text
//!  function(context, way in)
//!      dispatch(block):  go to the block of that number, or leave if there is none
//!      a block:          for each of its instructions
//!                            gone = step(context, where the next instruction is)
//!                            on to the next instruction if the frame is there,
//!                            and to dispatch(gone) if it is not
//!      leave:            return
//! ```
//!
//! After an instruction the frame is at the next one, at the start of another block (a branch
//! was taken, or a handler of this frame caught what the instruction threw), or it is no longer
//! the one on top, and the code leaves: a call, a return, an exception that another frame
//! handles.

use super::blocks::Blocks;
use super::code::Generator;
use super::runtime::{step, Entry, LEFT, ON};
use crate::vm::execution_engine::bytecode::instruction_length;
use crate::vm::execution_engine::opcode::*;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, AbiParam, BlockArg, InstBuilder, Signature};
use cranelift_frontend::Switch;

/// What became of a method.
pub(in crate::vm::jit) struct Translated {
    /// Its machine code: a function of what `step` is handed back, and of the number of the
    /// block to start at. It returns nothing: it leaves, and the frames tell the rest.
    pub(in crate::vm::jit) entry: Entry,
    /// How many bytes of machine code it is.
    pub(in crate::vm::jit) bytes: usize,
    /// How many of its instructions are done by the handler of the interpreter.
    pub(in crate::vm::jit) by_the_handler: usize,
}

// No block has the number that tells the code to go on, or the one that tells it to leave.
const _: () = assert!(LEFT < 0 && ON < 0 && LEFT != ON);

/// What the code hands to `step` for the place of the next instruction where there is none: the
/// instruction never goes on to the one after it in the code.
const NO_NEXT: i64 = -1;

/// Generates the machine code of a method with the code `code`, cut into `blocks`. The one
/// function of the VM that the code calls is `runtime::step`, with what the code was handed
/// first, and with where the next instruction is.
pub(in crate::vm::jit) fn translate(
    generator: &Generator,
    code: &[u8],
    blocks: &Blocks,
) -> Result<Translated, String> {
    // the code calls the VM by its address: nothing is linked
    let step = step as *const () as usize;
    let mut by_the_handler = 0;
    let (entry, bytes) = generator.method(|builder, given, call_conv| {
        let (context, way_in) = (given[0], given[1]);
        let mut step_signature = Signature::new(call_conv);
        step_signature.params.push(AbiParam::new(types::I64));
        step_signature.params.push(AbiParam::new(types::I64));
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

        for (number, block) in blocks.blocks().iter().enumerate() {
            let Some(mut at) = of_blocks[number] else {
                continue;
            };
            let mut pc = block.start;
            while pc < block.end {
                builder.switch_to_block(at);
                let next = pc
                    + instruction_length(code, pc)
                        .ok_or_else(|| format!("the instruction at {pc} is cut short"))?;
                let goes_on = goes_on_to_the_next(code[pc]);
                // where the code goes on if the frame is at the next instruction
                let on = if next < block.end {
                    builder.create_block()
                } else {
                    of_blocks
                        .get(number + 1)
                        .copied()
                        .flatten()
                        .filter(|_| goes_on)
                        .unwrap_or(leave)
                };

                let step = builder.ins().iconst(types::I64, step as i64);
                let next_pc = if goes_on { next as i64 } else { NO_NEXT };
                let next_pc = builder.ins().iconst(types::I64, next_pc);
                let call = builder
                    .ins()
                    .call_indirect(step_signature, step, &[context, next_pc]);
                let gone = builder.inst_results(call)[0];
                let is_on = builder.ins().icmp_imm_s(IntCC::Equal, gone, ON);
                builder
                    .ins()
                    .brif(is_on, on, &[], dispatch, &[BlockArg::Value(gone)]);
                by_the_handler += 1;

                at = on;
                pc = next;
            }
        }
        Ok(())
    })?;
    Ok(Translated {
        entry,
        bytes,
        by_the_handler,
    })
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
