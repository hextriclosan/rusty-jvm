//! Reading a method's code without running it: how long an instruction is, and the numbers it
//! carries. For whoever has to walk the code of a method, like the messages of a
//! `NullPointerException` and the map of the locals that hold a reference.

use crate::vm::execution_engine::opcode::*;
use std::cmp::Ordering;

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

/// Where the `tableswitch` at `pc` of `code` goes on for `key`, as the number of bytes from
/// `pc`: what its table has at the place of the key, and its default for a key the table has
/// no place for. `None` for an instruction the code ends in the middle of.
///
/// The table is read where it is, in the code. The offset is a number of four bytes: a
/// method has up to 65,535 bytes of code, and a case can be further from its switch than a
/// number of two bytes tells.
#[cfg_attr(optimized, inline(always))]
pub(crate) fn table_switch_offset(code: &[u8], pc: usize, key: i32) -> Option<i32> {
    let operands = pc + 1 + pad(pc + 1);
    let low = read_i32(code, operands + 4)?;
    let high = read_i32(code, operands + 8)?;
    if key < low || key > high {
        return read_i32(code, operands);
    }
    // from the lowest key to the highest can be more than an `i32` holds
    let place = usize::try_from(i64::from(key) - i64::from(low)).ok()?;
    read_i32(code, operands + 12 + 4 * place)
}

/// Where the `lookupswitch` at `pc` of `code` goes on for `key`, as the number of bytes from
/// `pc`: what the pair of the key has, and its default if no pair has the key. `None` for an
/// instruction the code ends in the middle of.
///
/// The pairs are in the order of their keys (JVMS §6.5 `lookupswitch`), so the key is looked
/// for by halves: ten looks for a switch of a thousand cases.
#[cfg_attr(optimized, inline(always))]
pub(crate) fn lookup_switch_offset(code: &[u8], pc: usize, key: i32) -> Option<i32> {
    let operands = pc + 1 + pad(pc + 1);
    let pairs = usize::try_from(read_i32(code, operands + 4)?).unwrap_or(0);
    let (mut from, mut to) = (0, pairs);
    while from < to {
        let middle = from + (to - from) / 2;
        let pair = operands + 8 + 8 * middle;
        match key.cmp(&read_i32(code, pair)?) {
            Ordering::Equal => return read_i32(code, pair + 4),
            Ordering::Less => to = middle,
            Ordering::Greater => from = middle + 1,
        }
    }
    read_i32(code, operands)
}

pub(crate) fn read_i16(code: &[u8], at: usize) -> Option<i16> {
    Some(((*code.get(at)? as i16) << 8) | *code.get(at + 1)? as i16)
}

pub(crate) fn read_i32(code: &[u8], at: usize) -> Option<i32> {
    let bytes = code.get(at..at.checked_add(4)?)?;
    Some(i32::from_be_bytes(bytes.try_into().ok()?))
}

/// Marks a byte of the code that is inside an instruction, in the place of the number of the
/// instruction that starts there.
const NO_INSTRUCTION: u32 = u32::MAX;

/// Where the instructions of a method start.
#[derive(Debug)]
pub(crate) struct Instructions {
    /// In the order of the code.
    starts: Vec<usize>,
    /// For every byte of the code, which of `starts` it is, or [`NO_INSTRUCTION`] for one
    /// inside an instruction.
    indexes: Vec<u32>,
}

impl Instructions {
    /// Those of `code`. `None` if the last of them is cut short.
    pub(crate) fn of(code: &[u8]) -> Option<Self> {
        let mut instructions = Instructions {
            starts: Vec::new(),
            indexes: vec![NO_INSTRUCTION; code.len()],
        };
        let mut pc = 0;
        while pc < code.len() {
            instructions.indexes[pc] = u32::try_from(instructions.starts.len()).ok()?;
            instructions.starts.push(pc);
            pc += instruction_length(code, pc)?;
        }
        Some(instructions)
    }

    /// Where each instruction starts, in the order of the code.
    pub(crate) fn starts(&self) -> &[usize] {
        &self.starts
    }

    /// Which instruction starts at `pc`, `None` if none does.
    pub(crate) fn index_of(&self, pc: usize) -> Option<usize> {
        let index = *self.indexes.get(pc)?;
        (index != NO_INSTRUCTION).then_some(index as usize)
    }
}

/// How a method gets from one instruction to another by itself, with nothing thrown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    /// To the instruction after it in the code.
    On,
    /// By a branch or a switch, to wherever in the code that goes.
    Branch,
}

/// Calls `to` with where each instruction starts that the method can go on to by itself after
/// the one at `pc`, and with how it gets there: the instruction after it, and those it
/// branches to. A return and `athrow` go on to none. An exception that is thrown at the
/// instruction is not a way of this kind: whoever follows the code takes the handlers around
/// the instruction for it.
///
/// `None` for an instruction that cannot be followed: one that is cut short or branches to
/// before the code, or one of a subroutine, `jsr` and `ret`, which no compiler has emitted
/// since Java 6. `None` as well, at once, when `to` gives it back.
pub(crate) fn go_on_from(
    code: &[u8],
    pc: usize,
    mut to: impl FnMut(usize, Way) -> Option<()>,
) -> Option<()> {
    let op = *code.get(pc)?;
    let next = pc + instruction_length(code, pc)?;
    let target = |offset: i32| usize::try_from(pc as i64 + i64::from(offset)).ok();
    match op {
        JSR | JSR_W | RET => return None,
        WIDE if code.get(pc + 1) == Some(&RET) => return None,
        IFEQ..=IF_ACMPNE | IFNULL | IFNONNULL => {
            to(target(i32::from(read_i16(code, pc + 1)?))?, Way::Branch)?;
            to(next, Way::On)?;
        }
        GOTO => to(target(i32::from(read_i16(code, pc + 1)?))?, Way::Branch)?,
        GOTO_W => to(target(read_i32(code, pc + 1)?)?, Way::Branch)?,
        TABLESWITCH => {
            let operands = pc + 1 + pad(pc + 1);
            to(target(read_i32(code, operands)?)?, Way::Branch)?;
            let low = read_i32(code, operands + 4)?;
            let high = read_i32(code, operands + 8)?;
            for case in 0..=i64::from(high) - i64::from(low) {
                let offset = read_i32(code, operands + 12 + case as usize * 4)?;
                to(target(offset)?, Way::Branch)?;
            }
        }
        LOOKUPSWITCH => {
            let operands = pc + 1 + pad(pc + 1);
            to(target(read_i32(code, operands)?)?, Way::Branch)?;
            let pairs = read_i32(code, operands + 4)?.max(0) as usize;
            for pair in 0..pairs {
                let offset = read_i32(code, operands + 8 + pair * 8 + 4)?;
                to(target(offset)?, Way::Branch)?;
            }
        }
        IRETURN..=RETURN | ATHROW => {}
        _ => to(next, Way::On)?,
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `tableswitch` at `pc`, after `pc` bytes of `nop`, with `offsets` for the keys from
    /// `low` on.
    fn table_switch(pc: usize, default: i32, low: i32, offsets: &[i32]) -> Vec<u8> {
        let mut code = vec![NOP; pc];
        code.push(TABLESWITCH);
        code.resize(pc + 1 + pad(pc + 1), 0);
        let high = low.wrapping_add(offsets.len() as i32).wrapping_sub(1);
        for number in [default, low, high].iter().chain(offsets) {
            code.extend_from_slice(&number.to_be_bytes());
        }
        code
    }

    /// A `lookupswitch` at `pc`, after `pc` bytes of `nop`, with `pairs` of a key and an offset.
    fn lookup_switch(pc: usize, default: i32, pairs: &[(i32, i32)]) -> Vec<u8> {
        let mut code = vec![NOP; pc];
        code.push(LOOKUPSWITCH);
        code.resize(pc + 1 + pad(pc + 1), 0);
        code.extend_from_slice(&default.to_be_bytes());
        code.extend_from_slice(&(pairs.len() as i32).to_be_bytes());
        for (key, offset) in pairs {
            code.extend_from_slice(&key.to_be_bytes());
            code.extend_from_slice(&offset.to_be_bytes());
        }
        code
    }

    #[test]
    fn should_read_a_number_of_four_bytes_with_its_sign() {
        let code = [0x00, 0x00, 0x01, 0x02, 0xff, 0xff, 0xff, 0xfe, 0x80];
        assert_eq!(read_i32(&code, 0), Some(0x0102));
        assert_eq!(read_i32(&code, 4), Some(-2));
        assert_eq!(read_i32(&code, 1), Some(0x0001_02ff));
        // not four bytes left
        assert_eq!(read_i32(&code, 6), None);
        assert_eq!(read_i32(&code, 9), None);
        assert_eq!(read_i32(&code, usize::MAX), None);
    }

    #[test]
    fn should_go_by_the_place_of_a_key_in_a_table() {
        // at each place the opcode can have before a boundary of four bytes
        for pc in 0..8 {
            let code = table_switch(pc, 99, 3, &[30, 40, 50]);
            assert_eq!(table_switch_offset(&code, pc, 3), Some(30), "pc {pc}");
            assert_eq!(table_switch_offset(&code, pc, 4), Some(40), "pc {pc}");
            assert_eq!(table_switch_offset(&code, pc, 5), Some(50), "pc {pc}");
            // no place for these: the default
            assert_eq!(table_switch_offset(&code, pc, 2), Some(99), "pc {pc}");
            assert_eq!(table_switch_offset(&code, pc, 6), Some(99), "pc {pc}");
            assert_eq!(instruction_length(&code, pc), Some(code.len() - pc));
        }
    }

    #[test]
    fn should_take_the_default_of_a_table_for_a_key_far_from_it() {
        // a key less the lowest key is more than an `i32` holds
        let code = table_switch(0, -7, 1, &[10, 20]);
        assert_eq!(table_switch_offset(&code, 0, i32::MIN), Some(-7));
        assert_eq!(table_switch_offset(&code, 0, i32::MAX), Some(-7));
        assert_eq!(table_switch_offset(&code, 0, 0), Some(-7));
        assert_eq!(table_switch_offset(&code, 0, -1), Some(-7));

        let of_negative_keys = table_switch(0, 5, i32::MIN, &[10, 20, 30]);
        assert_eq!(
            table_switch_offset(&of_negative_keys, 0, i32::MIN),
            Some(10)
        );
        assert_eq!(
            table_switch_offset(&of_negative_keys, 0, i32::MIN + 2),
            Some(30)
        );
        assert_eq!(
            table_switch_offset(&of_negative_keys, 0, i32::MIN + 3),
            Some(5)
        );
        assert_eq!(table_switch_offset(&of_negative_keys, 0, i32::MAX), Some(5));

        let up_to_the_highest = table_switch(0, 5, i32::MAX - 1, &[10, 20]);
        assert_eq!(
            table_switch_offset(&up_to_the_highest, 0, i32::MAX),
            Some(20)
        );
        assert_eq!(
            table_switch_offset(&up_to_the_highest, 0, i32::MIN),
            Some(5)
        );
    }

    #[test]
    fn should_keep_an_offset_that_two_bytes_do_not_hold() {
        let code = table_switch(0, 60_000, 0, &[40_000, -40_000]);
        assert_eq!(table_switch_offset(&code, 0, 0), Some(40_000));
        assert_eq!(table_switch_offset(&code, 0, 1), Some(-40_000));
        assert_eq!(table_switch_offset(&code, 0, 2), Some(60_000));

        let code = lookup_switch(0, -60_000, &[(7, 50_000)]);
        assert_eq!(lookup_switch_offset(&code, 0, 7), Some(50_000));
        assert_eq!(lookup_switch_offset(&code, 0, 8), Some(-60_000));
    }

    #[test]
    fn should_find_the_pair_of_a_key() {
        let pairs = [
            (i32::MIN, 1),
            (-40, 2),
            (-1, 3),
            (0, 4),
            (7, 5),
            (1000, 6),
            (i32::MAX, 7),
        ];
        for pc in 0..8 {
            let code = lookup_switch(pc, 99, &pairs);
            for (key, offset) in pairs {
                assert_eq!(
                    lookup_switch_offset(&code, pc, key),
                    Some(offset),
                    "key {key} at pc {pc}"
                );
            }
            for absent in [i32::MIN + 1, -41, -2, 1, 6, 8, 999, 1001, i32::MAX - 1] {
                assert_eq!(
                    lookup_switch_offset(&code, pc, absent),
                    Some(99),
                    "key {absent} at pc {pc}"
                );
            }
            assert_eq!(instruction_length(&code, pc), Some(code.len() - pc));
        }
    }

    #[test]
    fn should_find_each_key_of_a_switch_of_any_size() {
        for size in 0..40 {
            let pairs: Vec<(i32, i32)> = (0..size).map(|n| (n * 3 - 20, 100 + n)).collect();
            let code = lookup_switch(1, -1, &pairs);
            for (key, offset) in &pairs {
                assert_eq!(lookup_switch_offset(&code, 1, *key), Some(*offset));
                // the keys next to it are of no pair
                assert_eq!(lookup_switch_offset(&code, 1, key + 1), Some(-1));
                assert_eq!(lookup_switch_offset(&code, 1, key - 1), Some(-1));
            }
        }
    }

    #[test]
    fn should_tell_a_switch_that_the_code_ends_in() {
        let code = table_switch(2, 99, 0, &[10, 20, 30]);
        // the last place of the table is cut off: the keys before it are still there
        let cut = &code[..code.len() - 1];
        assert_eq!(table_switch_offset(cut, 2, 1), Some(20));
        assert_eq!(table_switch_offset(cut, 2, 2), None);
        assert_eq!(table_switch_offset(&code[..8], 2, 0), None);

        let code = lookup_switch(2, 99, &[(1, 10), (2, 20), (3, 30)]);
        let cut = &code[..code.len() - 1];
        assert_eq!(lookup_switch_offset(cut, 2, 1), Some(10));
        assert_eq!(lookup_switch_offset(cut, 2, 3), None);
        assert_eq!(lookup_switch_offset(&code[..6], 2, 1), None);
    }
}
