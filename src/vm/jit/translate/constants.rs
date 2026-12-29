//! The constants that an instruction has in itself, in machine code: `aconst_null`, the
//! `iconst`, `lconst`, `fconst` and `dconst` instructions, `bipush`, `sipush`, and `nop`. Their
//! handlers are in `execution_engine/ops_constant_processor.rs`.
//!
//! A constant goes on the operand stack as the interpreter puts it there: a `long` and a
//! `double` take two slots, the low half first. `ldc` and its kin load what the constant pool
//! has, and go by the handler.

use super::Code;
use crate::vm::execution_engine::opcode::*;

/// Writes the machine code of the instruction `op` with the operands `operands`, for an
/// operand stack of `depth` slots, if it is one of this file. Returns whether it is.
pub(super) fn translate(code: &mut Code<'_, '_>, op: u8, operands: &[u8], depth: usize) -> bool {
    let top = code.of_the_stack(depth);
    match op {
        NOP => {}
        ACONST_NULL => code.put_null(top),
        ICONST_M1..=ICONST_5 => code.put_number(top, i32::from(op) - i32::from(ICONST_0)),
        LCONST_0 | LCONST_1 => two_slots(code, top, u64::from(op - LCONST_0)),
        FCONST_0..=FCONST_2 => {
            let bits = f32::from(op - FCONST_0).to_bits();
            code.put_number(top, bits as i32);
        }
        DCONST_0 | DCONST_1 => two_slots(code, top, f64::from(op - DCONST_0).to_bits()),
        BIPUSH => code.put_number(top, i32::from(operands[0] as i8)),
        SIPUSH => {
            let number = i16::from_be_bytes([operands[0], operands[1]]);
            code.put_number(top, i32::from(number));
        }
        _ => return false,
    }
    true
}

/// Writes the 64 bits `bits` to the slot `slot` and the one after it: the low half first, as
/// the interpreter keeps a `long` and a `double`.
fn two_slots(code: &mut Code<'_, '_>, slot: usize, bits: u64) {
    code.put_number(slot, bits as u32 as i32);
    code.put_number(slot + 1, (bits >> 32) as u32 as i32);
}

#[cfg(test)]
mod tests {
    use crate::vm::execution_engine::opcode::*;
    use crate::vm::jit::both_ways::{run_both_ways, LOCALS};
    use crate::vm::stack::slot::Slot;

    /// What is on the operand stack after the instructions of `code`, run both ways from a
    /// frame whose locals are all zero. Every instruction but the return at the end has to be
    /// in machine code, and no local is touched.
    fn stack_after(code: &[u8], instructions: usize) -> Vec<Slot> {
        let ((_, locals, stack), made) = run_both_ways(code, |_| {});
        assert_eq!(
            (made.in_machine_code, made.by_the_handler),
            (instructions, 1),
            "{code:?}"
        );
        assert_eq!(locals, vec![Slot::Value(0); LOCALS]);
        stack
    }

    #[test]
    fn should_put_each_constant_of_one_slot_on_the_stack() {
        assert_eq!(stack_after(&[ACONST_NULL, RETURN], 1), [Slot::Ref(0)]);
        for (op, number) in (ICONST_M1..=ICONST_5).zip(-1..=5) {
            assert_eq!(stack_after(&[op, RETURN], 1), [Slot::Value(number)]);
        }
        for (op, number) in (FCONST_0..=FCONST_2).zip([0.0f32, 1.0, 2.0]) {
            let bits = number.to_bits() as i32;
            assert_eq!(stack_after(&[op, RETURN], 1), [Slot::Value(bits)]);
        }
    }

    #[test]
    fn should_put_a_constant_of_two_slots_with_its_low_half_first() {
        let zeros = [Slot::Value(0), Slot::Value(0)];
        assert_eq!(stack_after(&[LCONST_0, RETURN], 1), zeros);
        assert_eq!(
            stack_after(&[LCONST_1, RETURN], 1),
            [Slot::Value(1), Slot::Value(0)]
        );
        assert_eq!(stack_after(&[DCONST_0, RETURN], 1), zeros);
        // 1.0 is 0x3ff0_0000_0000_0000
        assert_eq!(
            stack_after(&[DCONST_1, RETURN], 1),
            [Slot::Value(0), Slot::Value(0x3ff0_0000)]
        );
    }

    #[test]
    fn should_put_the_number_of_a_push_with_its_sign() {
        for number in [-128i8, -1, 0, 1, 100, 127] {
            assert_eq!(
                stack_after(&[BIPUSH, number as u8, RETURN], 1),
                [Slot::Value(i32::from(number))]
            );
        }
        for number in [-32_768i16, -257, -1, 0, 255, 256, 32_767] {
            let [high, low] = number.to_be_bytes();
            assert_eq!(
                stack_after(&[SIPUSH, high, low, RETURN], 1),
                [Slot::Value(i32::from(number))]
            );
        }
    }

    #[test]
    fn should_put_each_constant_above_what_is_on_the_stack() {
        let code = [
            ICONST_3,
            ACONST_NULL,
            LCONST_1,
            BIPUSH,
            0x80,
            DCONST_1,
            NOP,
            FCONST_2,
            RETURN,
        ];
        assert_eq!(
            stack_after(&code, 7),
            [
                Slot::Value(3),
                Slot::Ref(0),
                Slot::Value(1),
                Slot::Value(0),
                Slot::Value(-128),
                Slot::Value(0),
                Slot::Value(0x3ff0_0000),
                Slot::Value(0x4000_0000),
            ]
        );
    }

    #[test]
    fn should_do_nothing_for_a_nop() {
        assert_eq!(stack_after(&[NOP, NOP, RETURN], 2), []);
    }
}
