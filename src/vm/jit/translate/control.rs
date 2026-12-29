//! The instructions that say where a method goes on, in machine code: `goto` so far. Their
//! handlers are in `execution_engine/ops_control_processor.rs`.
//!
//! `goto` goes to the code of the block that starts where it goes, and polls first if it does
//! not go forward (`Code::branch_to`). The switches and the returns go by the handler, and
//! `jsr` and `ret` are in no method that is compiled.

use super::{target_of, Code, Flow};
use crate::vm::execution_engine::opcode::*;

/// Writes the machine code of the instruction `op` at `pc` with the operands `operands`, if
/// it is one of this file. Returns where the code is after it, or `None` if the instruction
/// is none of this file, or a branch that the code cannot follow.
pub(super) fn translate(
    code: &mut Code<'_, '_>,
    op: u8,
    operands: &[u8],
    pc: usize,
) -> Option<Flow> {
    match op {
        GOTO => {
            let target = target_of(operands, pc);
            if !code.can_branch_to(target) {
                return None;
            }
            code.branch_to(None, target, pc);
            Some(Flow::Ended)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::vm::execution_engine::opcode::*;
    use crate::vm::jit::both_ways::BothWays;
    use crate::vm::stack::slot::Slot;

    ///  0 iconst_0, istore_1         sum = 0
    ///  2 iload_0, ifle 16           ← the head of the loop: while (n > 0)
    ///  6 iload_1, iload_0, iadd, istore_1
    /// 10 iinc 0 -1                  by the handler
    /// 13 goto 2
    /// 16 return
    const SUM_DOWN: [u8; 17] = [
        ICONST_0, ISTORE_1, ILOAD_0, IFLE, 0, 13, ILOAD_1, ILOAD_0, IADD, ISTORE_1, IINC, 0, 0xff,
        GOTO, 0xff, 0xf5, RETURN,
    ];

    #[test]
    fn should_go_forward_past_what_is_between() {
        //  0 goto 5
        //  3 iconst_1, istore_0      nothing gets here
        //  5 return
        let both_ways = BothWays::of(&[GOTO, 0, 5, ICONST_1, ISTORE_0, RETURN]);
        assert_eq!(
            (
                both_ways.made.in_machine_code,
                both_ways.made.by_the_handler
            ),
            (1, 1)
        );
        let (_, locals, _) = both_ways.run(|frame| frame.set_local(0, 7));
        assert_eq!(locals[0], Slot::Value(7));
    }

    #[test]
    fn should_go_round_a_loop_as_the_interpreter_does() {
        let both_ways = BothWays::of(&SUM_DOWN);
        // all of the loop but its `iinc`, and the return
        assert_eq!(
            (
                both_ways.made.in_machine_code,
                both_ways.made.by_the_handler
            ),
            (9, 2)
        );
        for n in [0, 1, 2, 10, 300] {
            let (_, locals, stack) = both_ways.run(|frame| frame.set_local(0, n));
            assert_eq!(locals[1], Slot::Value(n * (n + 1) / 2), "{n}");
            assert_eq!(stack, []);
        }
    }

    #[test]
    fn should_call_the_vm_at_a_branch_backward_only_when_a_flag_is_set() {
        let both_ways = BothWays::of(&SUM_DOWN);
        // Nobody asks the thread to stop, and the heap is not overfull: the code looks at
        // the two flags at each of its five branches backward, and calls nothing.
        let set_up = |frame: &mut crate::vm::stack::stack_frame::StackFrame| frame.set_local(0, 5);
        let (unasked, polled) = both_ways.run_the_code_with(
            set_up,
            &crate::vm::jni::java_thread::JavaThread::safepoint(),
        );
        assert_eq!(polled, 0);
        assert_eq!(unasked.1[1], Slot::Value(15));

        // With the flag of its thread set, it calls the VM for a poll at each of them, and
        // goes on after it with what it had: the frame was written back, and read again.
        let (asked, polled) = both_ways.run_the_code_asked_to_stop(set_up);
        assert_eq!(polled, 5);
        assert_eq!(asked, unasked);
    }

    #[test]
    fn should_not_poll_at_a_branch_forward() {
        //  0 iload_0
        //  1 ifeq 4        taken, to the instruction after it
        //  4 return
        let both_ways = BothWays::of(&[ILOAD_0, IFEQ, 0, 3, RETURN]);
        // a branch forward ends no loop: the code does not look at a flag there
        let (_, polled) = both_ways.run_the_code_asked_to_stop(|frame| frame.set_local(0, 0));
        assert_eq!(polled, 0);
    }
}
