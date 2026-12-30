//! The constants, in machine code: those that an instruction has in itself, which are
//! `aconst_null`, the `iconst`, `lconst`, `fconst` and `dconst` instructions, `bipush`,
//! `sipush`, and `nop`, and those of the constant pool that `ldc`, `ldc_w` and `ldc2_w` load.
//! Their handlers are in `execution_engine/ops_constant_processor.rs`.
//!
//! A constant goes on the operand stack as the interpreter puts it there: a `long` and a
//! `double` take two slots, the low half first.
//!
//! What `ldc` and its kin load is what the interpreter keeps for the constant, once it has
//! loaded it (`ConstantRefs`): a number, or a reference to a string, a class, a method type
//! or a method handle, which is one object for as long as the VM runs and which the VM holds
//! for good. So the code has the number or the reference in itself. A constant that was not
//! loaded yet goes by the handler, which finds it and keeps it.

use super::Code;
use crate::vm::execution_engine::opcode::*;
use crate::vm::jit::runtime::loaded_constant;
use crate::vm::method_area::constant_refs::Loaded;

/// Writes the machine code of the instruction `op` with the operands `operands`, for an
/// operand stack of `depth` slots, if it is one of this file. Returns whether it is.
pub(super) fn translate(code: &mut Code<'_, '_>, op: u8, operands: &[u8], depth: usize) -> bool {
    let top = code.of_the_stack(depth);
    match op {
        NOP => {}
        ACONST_NULL => code.put_null(top),
        ICONST_M1..=ICONST_5 => code.put_number(top, i32::from(op) - i32::from(ICONST_0)),
        LCONST_0 | LCONST_1 => code.put_wide_number(top, i64::from(op - LCONST_0)),
        FCONST_0..=FCONST_2 => {
            let bits = f32::from(op - FCONST_0).to_bits();
            code.put_number(top, bits as i32);
        }
        DCONST_0 | DCONST_1 => {
            let bits = f64::from(op - DCONST_0).to_bits();
            code.put_wide_number(top, bits as i64);
        }
        BIPUSH => code.put_number(top, i32::from(operands[0] as i8)),
        SIPUSH => {
            let number = i16::from_be_bytes([operands[0], operands[1]]);
            code.put_number(top, i32::from(number));
        }
        LDC | LDC_W | LDC2_W => {
            // `ldc` has the index of its constant in one byte
            let index = match op {
                LDC => u16::from(operands[0]),
                _ => u16::from_be_bytes([operands[0], operands[1]]),
            };
            let kept = code.refs.and_then(|refs| loaded_constant(refs, index));
            // `ldc2_w` loads a constant of two slots, and the other two one of one slot:
            // an instruction that names a constant of the other size is left to the handler
            match (kept, op == LDC2_W) {
                (Some(Loaded::Value(number)), false) => code.put_number(top, number),
                (Some(Loaded::Reference(reference)), false) => {
                    code.put_the_reference(top, reference);
                }
                (Some(Loaded::Wide(bits)), true) => code.put_wide_number(top, bits),
                _ => return false,
            }
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use crate::vm::execution_engine::opcode::*;
    use crate::vm::jit::both_ways::{run_both_ways, BothWays, LOCALS};
    use crate::vm::method_area::constant_refs::Loaded;
    use crate::vm::method_area::java_class::Refs;
    use crate::vm::stack::slot::Slot;

    /// What the interpreter keeps of the class of the tests of `ldc`: an `int` at the
    /// constant 1, the bits of a `float` at 2, a reference at 3, a `long` at 4 and the bits
    /// of a `double` at 6. The constants 8 and 9, the second of two slots, are not loaded
    /// yet, and the class has no place for the constant 11.
    fn of_the_loads() -> &'static Refs {
        let loads = [
            (1, false),
            (2, false),
            (3, false),
            (4, true),
            (6, true),
            (8, false),
            (9, true),
        ];
        let refs = Refs::for_a_test_that_loads(12, loads);
        let constants = refs.constants();
        constants.keep(1, Loaded::Value(-1_234_567));
        constants.keep(2, Loaded::Value(2.5f32.to_bits() as i32));
        constants.keep(3, Loaded::Reference(77));
        constants.keep(4, Loaded::Wide(0x0123_4567_89ab_cdef));
        constants.keep(6, Loaded::Wide(1.5f64.to_bits() as i64));
        refs
    }

    #[test]
    fn should_put_a_constant_that_the_interpreter_has_loaded_on_the_stack() {
        //  0 ldc #1, 2 ldc_w #2, 5 ldc #3, 7 ldc2_w #4, 10 ldc2_w #6, 13 return
        let code = [
            LDC, 1, LDC_W, 0, 2, LDC, 3, LDC2_W, 0, 4, LDC2_W, 0, 6, RETURN,
        ];
        let both_ways = BothWays::of_a_class(&code, Some(of_the_loads()));
        assert_eq!(
            (
                both_ways.made.in_machine_code,
                both_ways.made.by_the_handler
            ),
            (5, 1)
        );
        let (_, _, stack) = both_ways.run(|_| {});
        // a number as its bits, a reference with its tag, and the low half of two slots first
        assert_eq!(
            stack,
            [
                Slot::Value(-1_234_567),
                Slot::Value(0x4020_0000),
                Slot::Ref(77),
                Slot::Value(0x89ab_cdef_u32 as i32),
                Slot::Value(0x0123_4567),
                Slot::Value(0),
                Slot::Value(0x3ff8_0000),
            ]
        );
    }

    #[test]
    fn should_leave_a_constant_that_is_not_loaded_yet_to_the_handler() {
        let refs = of_the_loads();
        let codes: [&[u8]; 6] = [
            // not loaded yet, by each of the three
            &[LDC, 8, RETURN],
            &[LDC_W, 0, 8, RETURN],
            &[LDC2_W, 0, 9, RETURN],
            // of the other size than the instruction loads
            &[LDC2_W, 0, 1, RETURN],
            &[LDC, 4, RETURN],
            // one that the class has no place for
            &[LDC, 11, RETURN],
        ];
        for code in codes {
            let made = BothWays::of_a_class(code, Some(refs)).made;
            assert_eq!(
                (made.in_machine_code, made.by_the_handler),
                (0, 2),
                "{code:?}"
            );
        }
        // and every constant of a class that keeps nothing
        let made = BothWays::of(&[LDC, 1, RETURN]).made;
        assert_eq!((made.in_machine_code, made.by_the_handler), (0, 2));
    }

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
