//! The extended instructions, in machine code: the `wide` forms of the loads, the stores and
//! `iinc`, which take a local by two bytes, `ifnull` and `ifnonnull`, and `goto_w`, which goes
//! four bytes far. Their handlers are in `execution_engine/ops_extended_processor.rs`.
//!
//! A `wide` form does what its instruction does (`loads.rs`, `stores.rs`, `math.rs`).
//! `multianewarray` goes by the handler, and `jsr_w` is in no method that is compiled.

use super::{loads, math, stores, target_of, Code, Flow};
use crate::vm::execution_engine::opcode::*;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{Block, InstBuilder};

/// Writes the machine code of the instruction `op` at `pc` with the operands `operands`, for
/// an operand stack of `depth` slots, if it is one of this file. `otherwise` is where a branch
/// that is not taken goes on. Returns where the code is after it, or `None` if the
/// instruction is none of this file, or one that the code cannot follow.
pub(super) fn translate(
    code: &mut Code<'_, '_>,
    op: u8,
    operands: &[u8],
    pc: usize,
    depth: usize,
    otherwise: Option<Block>,
) -> Option<Flow> {
    match op {
        WIDE => {
            // the instruction that is made wide, and its local in two bytes
            let made_wide = operands[0];
            let local = usize::from(u16::from_be_bytes([operands[1], operands[2]]));
            let done = match made_wide {
                ILOAD..=ALOAD => loads::load(code, made_wide, local, depth),
                ISTORE..=ASTORE => stores::store(code, made_wide, local, depth),
                IINC => {
                    let by = i16::from_be_bytes([operands[3], operands[4]]);
                    math::increment(code, local, i32::from(by))
                }
                _ => false,
            };
            done.then_some(Flow::On)
        }
        IFNULL | IFNONNULL => {
            let target = target_of(operands, pc);
            let otherwise = otherwise.filter(|_| code.can_branch_to(target))?;
            // a reference to nothing is the reference 0
            let reference = code.value_of(code.of_the_stack(depth - 1));
            let holds = match op {
                IFNULL => IntCC::Equal,
                _ => IntCC::NotEqual,
            };
            let taken = code.builder.ins().icmp_imm_s(holds, reference, 0);
            code.branch_to(Some((taken, otherwise)), target, pc);
            Some(Flow::Ended)
        }
        GOTO_W => {
            let offset = i32::from_be_bytes([operands[0], operands[1], operands[2], operands[3]]);
            let target = pc.wrapping_add_signed(offset as isize);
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
    use crate::vm::jit::both_ways::{made_of, BothWays};
    use crate::vm::stack::slot::Slot;
    use crate::vm::stack::stack_frame::StackFrame;

    /// The locals of the frame of a test: numbers and references by turns.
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

    #[test]
    fn should_load_and_store_by_a_local_of_two_bytes_as_the_short_forms_do() {
        // a load of each kind to the operand stack, and a store of it to another local
        for (load, store, slots) in [
            (ILOAD, ISTORE, 1),
            (FLOAD, FSTORE, 1),
            (ALOAD, ASTORE, 1),
            (LLOAD, LSTORE, 2),
            (DLOAD, DSTORE, 2),
        ] {
            for from in 0..=(8 - slots) as u8 {
                let to = if from < 4 { 6 } else { 0 };
                let wide = BothWays::of(&[WIDE, load, 0, from, WIDE, store, 0, to, RETURN]);
                let made = wide.made;
                assert_eq!((made.in_machine_code, made.by_the_handler), (2, 1));
                let short = BothWays::of(&[load, from, store, to, RETURN]);
                // the two frames after are the same, but for where they are in their code
                let (_, wide_locals, wide_stack) = wide.run(set_up);
                let (_, short_locals, short_stack) = short.run(set_up);
                assert_eq!(wide_locals, short_locals, "{load} of {from}");
                assert_eq!((wide_stack, short_stack), (vec![], vec![]));
                assert_ne!(wide_locals, LOCALS_OF_THE_TEST, "{load} of {from}");
            }
        }
    }

    #[test]
    fn should_add_a_number_of_two_bytes_to_a_local() {
        for by in [1i16, -1, 1000, -1000, i16::MAX, i16::MIN] {
            let [high, low] = by.to_be_bytes();
            let both_ways = BothWays::of(&[WIDE, IINC, 0, 4, high, low, RETURN]);
            let made = both_ways.made;
            assert_eq!((made.in_machine_code, made.by_the_handler), (1, 1));
            let (_, locals, _) = both_ways.run(set_up);
            let expected = i32::MIN.wrapping_add(i32::from(by));
            assert_eq!(locals[4], Slot::Value(expected));
        }
    }

    #[test]
    fn should_leave_a_wide_form_of_a_local_that_the_frame_does_not_have_to_the_handler() {
        // the local 256, the second half of a `long` past the last local, and the local 8
        let made = made_of(&[WIDE, ILOAD, 1, 0, RETURN]);
        assert_eq!((made.in_machine_code, made.by_the_handler), (0, 2));
        let made = made_of(&[WIDE, LLOAD, 0, 7, RETURN]);
        assert_eq!((made.in_machine_code, made.by_the_handler), (0, 2));
        let made = made_of(&[WIDE, IINC, 0, 8, 0, 1, RETURN]);
        assert_eq!((made.in_machine_code, made.by_the_handler), (0, 2));
    }

    #[test]
    fn should_branch_by_a_reference_to_nothing() {
        for (op, for_null) in [(IFNULL, true), (IFNONNULL, false)] {
            //  0 aload_0, 1 if 6, 4 iconst_1, istore_2, 6 return
            let both_ways = BothWays::of(&[ALOAD_0, op, 0, 5, ICONST_1, ISTORE_2, RETURN]);
            let made = both_ways.made;
            assert_eq!((made.in_machine_code, made.by_the_handler), (4, 1));
            for reference in [0, 1, 77, -1] {
                let (_, locals, stack) = both_ways.run(|frame| {
                    frame.set_local(0, Slot::Ref(reference));
                    frame.set_local(2, 0);
                });
                let taken = locals[2] == Slot::Value(0);
                assert_eq!(taken, (reference == 0) == for_null, "{op} of {reference}");
                assert_eq!(stack, []);
            }
        }
    }

    #[test]
    fn should_go_four_bytes_far_forward_and_backward() {
        //  0 goto_w 7
        //  5 iconst_1, istore_0      nothing gets here
        //  7 return
        let both_ways = BothWays::of(&[GOTO_W, 0, 0, 0, 7, ICONST_1, ISTORE_0, RETURN]);
        let made = both_ways.made;
        assert_eq!((made.in_machine_code, made.by_the_handler), (1, 1));
        let (_, locals, _) = both_ways.run(|frame| frame.set_local(0, 7));
        assert_eq!(locals[0], Slot::Value(7));

        //  0 iload_0, ifle 12        ← the head of the loop
        //  4 iinc 0 -1
        //  7 goto_w 0
        // 12 return
        let code = [
            ILOAD_0, IFLE, 0, 11, IINC, 0, 0xff, GOTO_W, 0xff, 0xff, 0xff, 0xf9, RETURN,
        ];
        let both_ways = BothWays::of(&code);
        assert_eq!(both_ways.made.in_machine_code, 4);
        let set_up = |frame: &mut StackFrame| frame.set_local(0, 3);
        let (_, locals, _) = both_ways.run(set_up);
        assert_eq!(locals[0], Slot::Value(0));
        // and it polls where it goes backward, as `goto` does
        let (_, polled) = both_ways.run_the_code_asked_to_stop(set_up);
        assert_eq!(polled, 3);
    }
}
