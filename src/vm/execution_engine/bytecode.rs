//! Reading a method's code without running it: how long an instruction is, and the numbers it
//! carries. For whoever has to walk the code of a method, like the messages of a
//! `NullPointerException` and the map of the locals that hold a reference.

use crate::vm::execution_engine::opcode::*;

/// Number of padding bytes inserting before `switch` operands so they align to a 4-byte boundary.
pub(crate) fn pad(after_opcode: usize) -> usize {
    (4 - (after_opcode % 4)) % 4
}

/// Byte length of the instruction at `pc`, including operands (`tableswitch`/`lookupswitch`/`wide`
/// are variable). Returns `None` for a truncated or unknown instruction.
pub(crate) fn instruction_length(code: &[u8], pc: usize) -> Option<usize> {
    let op = *code.get(pc)?;
    let len = match op {
        WIDE => {
            if *code.get(pc + 1)? == IINC {
                6
            } else {
                4
            }
        }
        TABLESWITCH => {
            let p = pc + 1 + pad(pc + 1);
            let low = read_i32(code, p + 4)?;
            let high = read_i32(code, p + 8)?;
            let entries = (high - low).max(-1) as usize + 1;
            (p + 12 + entries * 4) - pc
        }
        LOOKUPSWITCH => {
            let p = pc + 1 + pad(pc + 1);
            let npairs = read_i32(code, p + 4)?.max(0) as usize;
            (p + 8 + npairs * 8) - pc
        }
        // Two-byte operand.
        SIPUSH
        | LDC_W
        | LDC2_W
        | IINC
        | GETSTATIC
        | PUTSTATIC
        | GETFIELD
        | PUTFIELD
        | INVOKEVIRTUAL
        | INVOKESPECIAL
        | INVOKESTATIC
        | NEW
        | ANEWARRAY
        | CHECKCAST
        | INSTANCEOF
        | IFEQ..=JSR
        | IFNULL
        | IFNONNULL => 3,
        // Four operand bytes.
        INVOKEINTERFACE | INVOKEDYNAMIC | GOTO_W | JSR_W => 5,
        MULTIANEWARRAY => 4,
        // One operand byte.
        BIPUSH | LDC | ILOAD | LLOAD | FLOAD | DLOAD | ALOAD | ISTORE | LSTORE | FSTORE
        | DSTORE | ASTORE | RET | NEWARRAY => 2,
        // Everything else is a single byte.
        _ => 1,
    };
    if pc + len <= code.len() {
        Some(len)
    } else {
        None
    }
}

pub(crate) fn read_i16(code: &[u8], at: usize) -> Option<i16> {
    Some(((*code.get(at)? as i16) << 8) | *code.get(at + 1)? as i16)
}

pub(crate) fn read_i32(code: &[u8], at: usize) -> Option<i32> {
    Some(
        ((*code.get(at)? as i32) << 24)
            | ((*code.get(at + 1)? as i32) << 16)
            | ((*code.get(at + 2)? as i32) << 8)
            | (*code.get(at + 3)? as i32),
    )
}
