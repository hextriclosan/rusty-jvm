//! The stores to a local, in machine code: `istore`, `lstore`, `fstore`, `dstore` and `astore`,
//! each with the local in its operand or in its name. Their handlers are in
//! `execution_engine/ops_store_processor.rs`.
//!
//! A store of a number takes the value off the operand stack and puts it in the local as a
//! value that is no reference, as the interpreter does. `astore` moves the slot whole, with
//! its tag. The `wide` forms, in `extended.rs`, store the same way. The stores to an array
//! element go by the handler.

use super::Code;
use crate::vm::execution_engine::opcode::*;

/// Writes the machine code of the instruction `op` with the operands `operands`, for an
/// operand stack of `depth` slots, if it is one of this file. Returns whether it is.
pub(super) fn translate(code: &mut Code<'_, '_>, op: u8, operands: &[u8], depth: usize) -> bool {
    // the local is in the operand, or in the name of the instruction: `istore_2`
    let (kind, local) = match op {
        ISTORE..=ASTORE => (op, usize::from(operands[0])),
        ISTORE_0..=ASTORE_3 => {
            let named = op - ISTORE_0;
            (ISTORE + named / 4, usize::from(named % 4))
        }
        _ => return false,
    };
    store(code, kind, local, depth)
}

/// Writes the machine code of a store to the local `local` by the instruction `kind`, one of
/// `istore`, `lstore`, `fstore`, `dstore` and `astore`, for an operand stack of `depth`
/// slots. Returns whether it did: a store to a local that the frame does not have is left to
/// the handler.
pub(super) fn store(code: &mut Code<'_, '_>, kind: u8, local: usize, depth: usize) -> bool {
    let two_slots = matches!(kind, LSTORE | DSTORE);
    // a store to a local that the frame does not have is left to the handler
    let Some(local) = code.locals(local, if two_slots { 2 } else { 1 }) else {
        return false;
    };
    match kind {
        ISTORE | FSTORE => {
            let value = code.value_of(code.of_the_stack(depth - 1));
            code.put_value(local, value);
        }
        LSTORE | DSTORE => {
            let low = code.value_of(code.of_the_stack(depth - 2));
            let high = code.value_of(code.of_the_stack(depth - 1));
            code.put_value(local, low);
            code.put_value(local + 1, high);
        }
        _ => {
            let reference = code.whole(code.of_the_stack(depth - 1));
            code.put_whole(local, reference);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use crate::vm::execution_engine::opcode::*;
    use crate::vm::jit::both_ways::{made_of, run_both_ways, LOCALS};
    use crate::vm::stack::slot::Slot;
    use crate::vm::stack::stack_frame::StackFrame;

    /// The locals of the frame of a test: references in the first three, to be loaded and to
    /// be stored over, and numbers in the others.
    fn set_up(frame: &mut StackFrame) {
        for index in 0..3 {
            frame.set_local(index, Slot::Ref(100 + index as i32));
        }
        for index in 3..LOCALS {
            frame.set_local(index, 200 + index as i32);
        }
    }

    /// The locals after the instructions of `code`, run both ways from the frame of the test.
    /// Every instruction but the return at the end has to be in machine code, and nothing is
    /// left on the operand stack.
    fn locals_after(code: &[u8], instructions: usize) -> Vec<Slot> {
        let ((_, locals, stack), made) = run_both_ways(code, set_up);
        assert_eq!(
            (made.in_machine_code, made.by_the_handler),
            (instructions, 1),
            "{code:?}"
        );
        assert_eq!(stack, []);
        locals
    }

    /// The locals of the frame of the test, with `changed` in place of those it names.
    fn locals_with(changed: &[(usize, Slot)]) -> Vec<Slot> {
        let mut frame = StackFrame::for_test(LOCALS, 0);
        set_up(&mut frame);
        for (index, slot) in changed {
            frame.set_local(*index, *slot);
        }
        frame.slots_for_a_test().0.to_vec()
    }

    #[test]
    fn should_store_a_number_of_one_slot_as_a_value_that_is_no_reference() {
        for (kinds, named) in [(ISTORE, ISTORE_0), (FSTORE, FSTORE_0)] {
            // over a reference and over a number, in each of the first four locals
            for index in 0..4u8 {
                let expected = locals_with(&[(usize::from(index), Slot::Value(-7))]);
                assert_eq!(
                    locals_after(&[BIPUSH, 0xf9, named + index, RETURN], 2),
                    expected
                );
                assert_eq!(
                    locals_after(&[BIPUSH, 0xf9, kinds, index, RETURN], 2),
                    expected
                );
            }
            for index in 4..8u8 {
                let expected = locals_with(&[(usize::from(index), Slot::Value(-7))]);
                assert_eq!(
                    locals_after(&[BIPUSH, 0xf9, kinds, index, RETURN], 2),
                    expected
                );
            }
        }
    }

    #[test]
    fn should_store_a_number_of_two_slots_as_its_two_halves() {
        // 1.0 is 0x3ff0_0000_0000_0000, and its low half comes first
        let halves = [Slot::Value(0), Slot::Value(0x3ff0_0000)];
        for (kinds, named) in [(LSTORE, LSTORE_0), (DSTORE, DSTORE_0)] {
            for index in 0..4u8 {
                let at = usize::from(index);
                let expected = locals_with(&[(at, halves[0]), (at + 1, halves[1])]);
                assert_eq!(
                    locals_after(&[DCONST_1, named + index, RETURN], 2),
                    expected
                );
                assert_eq!(locals_after(&[DCONST_1, kinds, index, RETURN], 2), expected);
            }
            for index in 4..7u8 {
                let at = usize::from(index);
                let expected = locals_with(&[(at, halves[0]), (at + 1, halves[1])]);
                assert_eq!(locals_after(&[DCONST_1, kinds, index, RETURN], 2), expected);
            }
        }
    }

    #[test]
    fn should_store_a_reference_as_the_slot_is() {
        // the reference of the local 2, over a reference and over a number
        for index in 0..4u8 {
            let expected = locals_with(&[(usize::from(index), Slot::Ref(102))]);
            assert_eq!(
                locals_after(&[ALOAD_2, ASTORE_0 + index, RETURN], 2),
                expected
            );
            assert_eq!(locals_after(&[ALOAD_2, ASTORE, index, RETURN], 2), expected);
        }
        for index in 4..8u8 {
            let expected = locals_with(&[(usize::from(index), Slot::Ref(102))]);
            assert_eq!(locals_after(&[ALOAD_2, ASTORE, index, RETURN], 2), expected);
        }
        // and `null`
        let expected = locals_with(&[(5, Slot::Ref(0))]);
        assert_eq!(locals_after(&[ACONST_NULL, ASTORE, 5, RETURN], 2), expected);
    }

    #[test]
    fn should_store_what_is_on_top_and_leave_what_is_below() {
        // three values go on, and come off from the top: the last one first
        let code = [
            ICONST_1, LCONST_1, ALOAD_0, ASTORE, 7, LSTORE_3, ISTORE, 6, RETURN,
        ];
        let expected = locals_with(&[
            (7, Slot::Ref(100)),
            (3, Slot::Value(1)),
            (4, Slot::Value(0)),
            (6, Slot::Value(1)),
        ]);
        assert_eq!(locals_after(&code, 6), expected);
    }

    #[test]
    fn should_leave_a_store_to_a_local_that_the_frame_does_not_have_to_the_handler() {
        // The second half of the `long` would be past the last local, and the local 8 is
        // past it. The interpreter stops the VM for such code, and so does the code: by the
        // handler. The constant before the store is machine code all the same.
        let made = made_of(&[LCONST_1, LSTORE, 7, RETURN]);
        assert_eq!((made.in_machine_code, made.by_the_handler), (1, 2));
        let made = made_of(&[ICONST_1, ISTORE, 8, RETURN]);
        assert_eq!((made.in_machine_code, made.by_the_handler), (1, 2));
        // the last local that the frame has is stored to in machine code
        let made = made_of(&[LCONST_1, LSTORE, 6, RETURN]);
        assert_eq!((made.in_machine_code, made.by_the_handler), (2, 1));
    }
}
