//! The loads of a local, in machine code: `iload`, `lload`, `fload`, `dload` and `aload`, each
//! with the local in its operand or in its name. Their handlers are in
//! `execution_engine/ops_load_processor.rs`.
//!
//! A load of a number takes the value of the local and puts it on the operand stack as a
//! value that is no reference, as the interpreter does. `aload` moves the slot whole, with
//! its tag. The `wide` forms, in `extended.rs`, load the same way. The loads of an array
//! element go by the handler.

use super::Code;
use crate::vm::execution_engine::opcode::*;

/// Writes the machine code of the instruction `op` with the operands `operands`, for an
/// operand stack of `depth` slots, if it is one of this file. Returns whether it is.
pub(super) fn translate(code: &mut Code<'_, '_>, op: u8, operands: &[u8], depth: usize) -> bool {
    // the local is in the operand, or in the name of the instruction: `iload_2`
    let (kind, local) = match op {
        ILOAD..=ALOAD => (op, usize::from(operands[0])),
        ILOAD_0..=ALOAD_3 => {
            let named = op - ILOAD_0;
            (ILOAD + named / 4, usize::from(named % 4))
        }
        _ => return false,
    };
    load(code, kind, local, depth)
}

/// Writes the machine code of a load of the local `local` by the instruction `kind`, one of
/// `iload`, `lload`, `fload`, `dload` and `aload`, for an operand stack of `depth` slots.
/// Returns whether it did: a load of a local that the frame does not have is left to the
/// handler.
pub(super) fn load(code: &mut Code<'_, '_>, kind: u8, local: usize, depth: usize) -> bool {
    let top = code.of_the_stack(depth);
    let two_slots = matches!(kind, LLOAD | DLOAD);
    // a load of a local that the frame does not have is left to the handler
    let Some(local) = code.locals(local, if two_slots { 2 } else { 1 }) else {
        return false;
    };
    match kind {
        ILOAD | FLOAD => {
            let value = code.value_of(local);
            code.put_value(top, value);
        }
        LLOAD | DLOAD => {
            let (low, high) = (code.value_of(local), code.value_of(local + 1));
            code.put_value(top, low);
            code.put_value(top + 1, high);
        }
        _ => {
            let reference = code.whole(local);
            code.put_whole(top, reference);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use crate::vm::execution_engine::opcode::*;
    use crate::vm::jit::both_ways::{made_of, run_both_ways};
    use crate::vm::stack::slot::Slot;
    use crate::vm::stack::stack_frame::StackFrame;

    /// The locals of the frame of a test: a number or a reference in each, all of them
    /// different, the halves of a value of two slots as well.
    const LOCALS_OF_THE_TEST: [Slot; 8] = [
        Slot::Value(10),
        Slot::Ref(11),
        Slot::Value(-12),
        Slot::Ref(13),
        Slot::Value(i32::MIN),
        Slot::Value(i32::MAX),
        Slot::Ref(16),
        Slot::Value(17),
    ];

    fn set_up(frame: &mut StackFrame) {
        for (index, local) in LOCALS_OF_THE_TEST.iter().enumerate() {
            frame.set_local(index, *local);
        }
    }

    /// What is on the operand stack after the instructions of `code`, run both ways from a
    /// frame with the locals of the test. Every instruction but the return at the end has to
    /// be in machine code, and no local is changed.
    fn stack_after(code: &[u8], instructions: usize) -> Vec<Slot> {
        let ((_, locals, stack), made) = run_both_ways(code, set_up);
        assert_eq!(
            (made.in_machine_code, made.by_the_handler),
            (instructions, 1),
            "{code:?}"
        );
        assert_eq!(locals, LOCALS_OF_THE_TEST);
        stack
    }

    /// The value of the local `index` of the test, as a value that is no reference.
    fn value(index: usize) -> Slot {
        Slot::Value(LOCALS_OF_THE_TEST[index].value())
    }

    #[test]
    fn should_load_a_number_of_one_slot_as_a_value_that_is_no_reference() {
        // each of the first four locals by the name of the instruction, whatever the tag of
        // the local is
        for (kinds, named) in [(ILOAD, ILOAD_0), (FLOAD, FLOAD_0)] {
            for index in 0..4u8 {
                let expected = [value(usize::from(index))];
                assert_eq!(stack_after(&[named + index, RETURN], 1), expected);
                assert_eq!(stack_after(&[kinds, index, RETURN], 1), expected);
            }
            // and the locals beyond, by the operand
            for index in 4..8u8 {
                let expected = [value(usize::from(index))];
                assert_eq!(stack_after(&[kinds, index, RETURN], 1), expected);
            }
        }
    }

    #[test]
    fn should_load_a_number_of_two_slots_as_its_two_halves() {
        for (kinds, named) in [(LLOAD, LLOAD_0), (DLOAD, DLOAD_0)] {
            for index in 0..4u8 {
                let at = usize::from(index);
                let expected = [value(at), value(at + 1)];
                assert_eq!(stack_after(&[named + index, RETURN], 1), expected);
                assert_eq!(stack_after(&[kinds, index, RETURN], 1), expected);
            }
            for index in 4..7u8 {
                let at = usize::from(index);
                let expected = [value(at), value(at + 1)];
                assert_eq!(stack_after(&[kinds, index, RETURN], 1), expected);
            }
        }
    }

    #[test]
    fn should_load_a_reference_as_the_slot_is() {
        for index in 0..4u8 {
            let expected = [LOCALS_OF_THE_TEST[usize::from(index)]];
            assert_eq!(stack_after(&[ALOAD_0 + index, RETURN], 1), expected);
            assert_eq!(stack_after(&[ALOAD, index, RETURN], 1), expected);
        }
        for index in 4..8u8 {
            let expected = [LOCALS_OF_THE_TEST[usize::from(index)]];
            assert_eq!(stack_after(&[ALOAD, index, RETURN], 1), expected);
        }
    }

    #[test]
    fn should_load_each_value_above_what_is_on_the_stack() {
        let code = [ALOAD_1, ILOAD_2, LLOAD, 4, ALOAD, 6, FLOAD_0, RETURN];
        assert_eq!(
            stack_after(&code, 5),
            [
                Slot::Ref(11),
                Slot::Value(-12),
                Slot::Value(i32::MIN),
                Slot::Value(i32::MAX),
                Slot::Ref(16),
                Slot::Value(10),
            ]
        );
    }

    #[test]
    fn should_leave_a_load_of_a_local_that_the_frame_does_not_have_to_the_handler() {
        // The second half of the `long` would be past the last local, and the local 8 is
        // past it. The interpreter stops the VM for such code, and so does the code: by the
        // handler.
        for code in [[LLOAD, 7, RETURN], [ILOAD, 8, RETURN], [ALOAD, 200, RETURN]] {
            let made = made_of(&code);
            assert_eq!((made.in_machine_code, made.by_the_handler), (0, 2));
        }
        // the last local that the frame has is loaded in machine code
        let made = made_of(&[LLOAD, 6, RETURN]);
        assert_eq!((made.in_machine_code, made.by_the_handler), (1, 1));
    }
}
