//! The instructions that move what is on the operand stack, in machine code: `pop`, `pop2`,
//! `dup` and its five kin, and `swap`. Their handlers are in
//! `execution_engine/ops_stack_processor.rs`.
//!
//! Each moves slots whole, tag and value, whatever is in them. `pop` and `pop2` are no code at
//! all: the depth of the operand stack is known where the method is compiled, and a slot
//! above it is nobody's.

use super::Code;
use crate::vm::execution_engine::opcode::*;

/// Writes the machine code of the instruction `op`, for an operand stack of `depth` slots, if
/// it is one of this file. Returns whether it is.
pub(super) fn translate(code: &mut Code<'_, '_>, op: u8, depth: usize) -> bool {
    // Which slot gets which, counted down from the top of the operand stack before the
    // instruction: 1 is the slot on top, 0 the first free one, and -1 the one above that.
    // The slots are read first and written after.
    let moves: &[(isize, isize)] = match op {
        POP | POP2 => &[],
        DUP => &[(0, 1)],
        DUP_X1 => &[(2, 1), (1, 2), (0, 1)],
        DUP_X2 => &[(3, 1), (2, 3), (1, 2), (0, 1)],
        DUP2 => &[(0, 2), (-1, 1)],
        DUP2_X1 => &[(3, 2), (2, 1), (1, 3), (0, 2), (-1, 1)],
        DUP2_X2 => &[(4, 2), (3, 1), (2, 4), (1, 3), (0, 2), (-1, 1)],
        SWAP => &[(2, 1), (1, 2)],
        _ => return false,
    };
    let slot = |code: &Code<'_, '_>, below_the_top: isize| {
        code.of_the_stack((depth as isize - below_the_top) as usize)
    };
    let read: Vec<_> = moves
        .iter()
        .map(|(_, from)| {
            let from = slot(code, *from);
            code.whole(from)
        })
        .collect();
    for ((to, _), whole) in moves.iter().zip(read) {
        let to = slot(code, *to);
        code.put_whole(to, whole);
    }
    true
}

#[cfg(test)]
mod tests {
    use crate::vm::execution_engine::opcode::*;
    use crate::vm::jit::both_ways::run_both_ways;
    use crate::vm::stack::slot::Slot;
    use crate::vm::stack::stack_frame::StackFrame;

    /// Four slots that the tests tell apart, numbers and references by turns: the first four
    /// locals of the frame of a test.
    const A: Slot = Slot::Value(1);
    const B: Slot = Slot::Ref(2);
    const C: Slot = Slot::Value(3);
    const D: Slot = Slot::Ref(4);

    fn set_up(frame: &mut StackFrame) {
        for (index, slot) in [A, B, C, D].into_iter().enumerate() {
            frame.set_local(index, slot);
        }
    }

    /// What is on the operand stack after the first `loaded` of the four slots went on it,
    /// each whole, and the instruction `op` ran, both ways. Every instruction but the return
    /// at the end has to be in machine code.
    fn stack_after(loaded: u8, op: u8) -> Vec<Slot> {
        let mut code: Vec<u8> = (0..loaded).map(|index| ALOAD_0 + index).collect();
        code.extend_from_slice(&[op, RETURN]);
        let ((_, _, stack), made) = run_both_ways(&code, set_up);
        assert_eq!(
            (made.in_machine_code, made.by_the_handler),
            (usize::from(loaded) + 1, 1),
            "{code:?}"
        );
        stack
    }

    #[test]
    fn should_take_one_slot_or_two_off_the_stack() {
        assert_eq!(stack_after(1, POP), []);
        assert_eq!(stack_after(3, POP), [A, B]);
        assert_eq!(stack_after(2, POP2), []);
        assert_eq!(stack_after(4, POP2), [A, B]);
    }

    #[test]
    fn should_put_the_slot_on_top_on_the_stack_again() {
        assert_eq!(stack_after(1, DUP), [A, A]);
        assert_eq!(stack_after(2, DUP), [A, B, B]);
        // below the slot under it, and below the two under it
        assert_eq!(stack_after(2, DUP_X1), [B, A, B]);
        assert_eq!(stack_after(3, DUP_X1), [A, C, B, C]);
        assert_eq!(stack_after(3, DUP_X2), [C, A, B, C]);
        assert_eq!(stack_after(4, DUP_X2), [A, D, B, C, D]);
    }

    #[test]
    fn should_put_the_two_slots_on_top_on_the_stack_again() {
        assert_eq!(stack_after(2, DUP2), [A, B, A, B]);
        assert_eq!(stack_after(3, DUP2), [A, B, C, B, C]);
        // below the slot under them, and below the two under them
        assert_eq!(stack_after(3, DUP2_X1), [B, C, A, B, C]);
        assert_eq!(stack_after(4, DUP2_X1), [A, C, D, B, C, D]);
        assert_eq!(stack_after(4, DUP2_X2), [C, D, A, B, C, D]);
    }

    #[test]
    fn should_swap_the_two_slots_on_top() {
        assert_eq!(stack_after(2, SWAP), [B, A]);
        assert_eq!(stack_after(4, SWAP), [A, B, D, C]);
    }

    #[test]
    fn should_move_the_slots_of_a_value_of_two_slots_as_they_are() {
        // a `long` above an `int`: `dup2_x1` puts the `long` below the `int` as well
        let code = [ICONST_5, LCONST_1, DUP2_X1, POP2, RETURN];
        let ((_, _, stack), made) = run_both_ways(&code, set_up);
        assert_eq!((made.in_machine_code, made.by_the_handler), (4, 1));
        assert_eq!(stack, [Slot::Value(1), Slot::Value(0), Slot::Value(5)]);
    }
}
