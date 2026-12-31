//! The instructions that say where a method goes on, in machine code: `goto`, `tableswitch`
//! and `lookupswitch`. Their handlers are in `execution_engine/ops_control_processor.rs`.
//!
//! Each goes to the code of the block that starts where it goes, and polls first if it does
//! not go forward (`Code::way_to`). A switch is the switch of the code generator, which
//! makes a table of jumps or comparisons by halves, by what its keys are. The returns go by
//! the handler, and `jsr` and `ret` are in no method that is compiled.

use super::{target_of, Code, Flow};
use crate::vm::execution_engine::bytecode::{pad, read_i32};
use crate::vm::execution_engine::opcode::*;
use cranelift_frontend::Switch;
use std::collections::HashSet;

/// Writes the machine code of the instruction `op` at `pc` with the operands `operands`, for
/// an operand stack of `depth` slots, if it is one of this file. Returns where the code is
/// after it, or `None` if the instruction is none of this file, or one that the code cannot
/// follow.
pub(super) fn translate(
    code: &mut Code<'_, '_>,
    op: u8,
    operands: &[u8],
    pc: usize,
    depth: usize,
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
        TABLESWITCH | LOOKUPSWITCH => {
            let (default, cases) = switch_cases(code.bytecode, pc)?;
            let target = |offset: i32| pc.wrapping_add_signed(offset as isize);
            // each key once, and a block of the method wherever the switch goes
            let mut keys = HashSet::new();
            let follows = cases
                .iter()
                .all(|(key, offset)| keys.insert(*key) && code.can_branch_to(target(*offset)));
            if !follows || !code.can_branch_to(target(default)) {
                return None;
            }

            let key = code.value_of(code.of_the_stack(depth - 1));
            // the block ends here: the operand stack is in the frame for whichever comes next
            code.end_a_block(depth - 1);
            let mut switch = Switch::new();
            for (case, offset) in cases {
                let to = code.way_to(target(offset), pc);
                // the switch of the code generator takes a key as the bits it is
                switch.set_entry(u128::from(case as u32), to);
            }
            let otherwise = code.way_to(target(default), pc);
            switch.emit(code.builder, key, otherwise);
            code.write_the_polls();
            Some(Flow::Ended)
        }
        _ => None,
    }
}

/// What the switch at `pc` of `code` goes by, a `tableswitch` or a `lookupswitch`: its
/// default, and each of its keys with where the method goes on for it, in the order of the
/// keys. Where is the number of bytes from `pc`. `None` for another instruction, and for a
/// switch that the code ends in the middle of.
///
/// The interpreter reads of a switch only what its key needs
/// (`bytecode::table_switch_offset`). The compiler reads all of it, once, to make the switch
/// of machine code.
fn switch_cases(code: &[u8], pc: usize) -> Option<(i32, Vec<(i32, i32)>)> {
    let operands = pc + 1 + pad(pc + 1);
    let default = read_i32(code, operands)?;
    let cases = match *code.get(pc)? {
        TABLESWITCH => {
            let low = read_i32(code, operands + 4)?;
            let high = read_i32(code, operands + 8)?;
            // a table that is larger than the code is no table of this code
            let keys = usize::try_from(i64::from(high) - i64::from(low) + 1).ok()?;
            if keys > code.len() / 4 {
                return None;
            }
            (0..keys)
                .map(|place| {
                    let offset = read_i32(code, operands + 12 + 4 * place)?;
                    Some((low.wrapping_add(place as i32), offset))
                })
                .collect::<Option<Vec<_>>>()?
        }
        LOOKUPSWITCH => {
            let pairs = usize::try_from(read_i32(code, operands + 4)?).ok()?;
            if pairs > code.len() / 8 {
                return None;
            }
            (0..pairs)
                .map(|pair| {
                    let at = operands + 8 + 8 * pair;
                    Some((read_i32(code, at)?, read_i32(code, at + 4)?))
                })
                .collect::<Option<Vec<_>>>()?
        }
        _ => return None,
    };
    Some((default, cases))
}

#[cfg(test)]
mod tests {
    use crate::vm::execution_engine::opcode::*;
    use crate::vm::jit::both_ways::BothWays;
    use crate::vm::stack::slot::Slot;

    ///  0 iconst_0, istore_1         sum = 0
    ///  2 iload_0, ifle 16           ← the head of the loop: while (n > 0)
    ///  6 iload_1, iload_0, iadd, istore_1
    /// 10 iinc 0 -1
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
        // all of the loop is machine code
        assert!(both_ways.made.in_machine_code >= 10);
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
    fn should_count_the_calls_for_a_poll_of_a_thread_that_is_not_asked_to_stop() {
        use crate::vm::execution_engine::engine::POLLS_DONE;
        use crate::vm::jit::translate::CALLS_AT_EVERY_POLL;
        use crate::vm::jni::java_thread::JavaThread;
        use crate::vm::stack::stack_frame::StackFrame;

        // code that calls the VM at each of its branches backward, as with a collection at
        // every poll, and as code does while the heap is overfull
        CALLS_AT_EVERY_POLL.with(|calls| calls.set(true));
        let both_ways = BothWays::of(&SUM_DOWN);
        CALLS_AT_EVERY_POLL.with(|calls| calls.set(false));
        let polls_done = || POLLS_DONE.with(|done| done.get());
        let rounds = |rounds: i32| move |frame: &mut StackFrame| frame.set_local(0, rounds);

        // Nobody asks the thread to stop: each call is counted as an instruction of the
        // interpreter is, and the thread polls at the 4,096th, once in 5,000 rounds.
        let before = polls_done();
        let (frame, called) = both_ways.run_the_code_with(rounds(5_000), &JavaThread::safepoint());
        assert_eq!(called, 5_000);
        assert_eq!(polls_done() - before, 1);
        assert_eq!(frame.1[1], Slot::Value(5_000 * 5_001 / 2));

        // A thread that is asked to stop polls at each call: at once.
        let before = polls_done();
        let (_, called) = both_ways.run_the_code_asked_to_stop(rounds(50));
        assert_eq!(called, 50);
        assert_eq!(polls_done() - before, 50);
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

    /// `iload_0` and a switch on it, a `tableswitch` for the keys from `low` on or a
    /// `lookupswitch` for `keys`. Each case stores its place among the keys to the local 1,
    /// and the default the number of the keys, and all of them go on to the return at the
    /// end.
    fn switching(table_from: Option<i32>, keys: &[i32]) -> Vec<u8> {
        let mut code = vec![ILOAD_0];
        code.push(match table_from {
            Some(_) => TABLESWITCH,
            None => LOOKUPSWITCH,
        });
        code.resize(4, 0);
        let table = match table_from {
            Some(_) => 12 + 4 * keys.len(),
            None => 8 + 8 * keys.len(),
        };
        // a case is `bipush`, `istore_1` and `goto`: six bytes
        let body = |place: usize| (4 + table + 6 * place) as i32 - 1;
        code.extend_from_slice(&body(keys.len()).to_be_bytes());
        match table_from {
            Some(low) => {
                code.extend_from_slice(&low.to_be_bytes());
                code.extend_from_slice(&(low + (keys.len() as i32 - 1)).to_be_bytes());
                for place in 0..keys.len() {
                    code.extend_from_slice(&body(place).to_be_bytes());
                }
            }
            None => {
                code.extend_from_slice(&(keys.len() as i32).to_be_bytes());
                for (place, key) in keys.iter().enumerate() {
                    code.extend_from_slice(&key.to_be_bytes());
                    code.extend_from_slice(&body(place).to_be_bytes());
                }
            }
        }
        let end = 4 + table + 6 * (keys.len() + 1);
        for place in 0..=keys.len() {
            let goto = code.len() + 3;
            let to_the_end = (end - goto) as i16;
            code.extend_from_slice(&[BIPUSH, place as u8, ISTORE_1, GOTO]);
            code.extend_from_slice(&to_the_end.to_be_bytes());
        }
        code.push(RETURN);
        code
    }

    /// Which case the switch of `both_ways` takes for `key`, both ways: its place among the
    /// keys, or the number of the keys for the default.
    fn case_of(both_ways: &BothWays, key: i32) -> usize {
        let (_, locals, stack) = both_ways.run(|frame| {
            frame.set_local(0, key);
            frame.set_local(1, -1);
        });
        assert_eq!(stack, []);
        locals[1].value() as usize
    }

    #[test]
    fn should_read_every_case_of_a_switch_with_its_default() {
        // a table for the keys -1 to 1: after `iload_0`, the switch is at 1
        let code = switching(Some(-1), &[-1, 0, 1]);
        assert_eq!(
            super::switch_cases(&code, 1),
            Some((45, vec![(-1, 27), (0, 33), (1, 39)]))
        );
        // pairs, in the order of their keys
        let code = switching(None, &[i32::MIN, 7, i32::MAX]);
        assert_eq!(
            super::switch_cases(&code, 1),
            Some((53, vec![(i32::MIN, 35), (7, 41), (i32::MAX, 47)]))
        );
        // no case at all
        let code = switching(None, &[]);
        assert_eq!(super::switch_cases(&code, 1), Some((11, Vec::new())));

        // another instruction, a switch that the code ends in, and one whose table would be
        // larger than the code
        assert_eq!(super::switch_cases(&code, 0), None);
        let code = switching(Some(0), &[0, 1]);
        assert_eq!(super::switch_cases(&code[..19], 1), None);
        let mut far = code.clone();
        far[8..12].copy_from_slice(&i32::MIN.to_be_bytes());
        assert_eq!(super::switch_cases(&far, 1), None);
        let mut many = switching(None, &[1]);
        many[8..12].copy_from_slice(&i32::MAX.to_be_bytes());
        assert_eq!(super::switch_cases(&many, 1), None);
    }

    #[test]
    fn should_go_to_each_case_of_a_table_and_to_the_default() {
        for low in [0, 1, -2, i32::MAX - 3] {
            let keys: Vec<i32> = (0..4).map(|place| low + place).collect();
            let both_ways = BothWays::of(&switching(Some(low), &keys));
            // the load, the switch, and three instructions of each of the five cases
            let made = both_ways.made;
            assert_eq!((made.in_machine_code, made.by_the_handler), (2 + 3 * 5, 1));
            for (place, key) in keys.iter().enumerate() {
                assert_eq!(case_of(&both_ways, *key), place, "{key} from {low}");
            }
            // below the table and above it, and the least number
            for key in [low.wrapping_sub(1), low.wrapping_add(4), i32::MIN] {
                assert_eq!(case_of(&both_ways, key), 4, "{key} from {low}");
            }
        }
    }

    #[test]
    fn should_go_to_each_case_of_a_lookup_and_to_the_default() {
        let keys = [i32::MIN, -1000, -1, 0, 7, 1 << 20, i32::MAX];
        let both_ways = BothWays::of(&switching(None, &keys));
        let made = both_ways.made;
        assert_eq!((made.in_machine_code, made.by_the_handler), (2 + 3 * 8, 1));
        for (place, key) in keys.iter().enumerate() {
            assert_eq!(case_of(&both_ways, *key), place, "{key}");
        }
        for key in [1, -2, 6, 8, 1 << 21, i32::MIN + 1] {
            assert_eq!(case_of(&both_ways, key), keys.len(), "{key}");
        }
        // a switch with no case has its default alone
        let both_ways = BothWays::of(&switching(None, &[]));
        assert_eq!(case_of(&both_ways, 5), 0);
    }

    #[test]
    fn should_poll_where_a_switch_does_not_go_forward() {
        //  0 iinc 0 -1          ← the head of the loop
        //  3 iload_0
        //  4 tableswitch        0: 24, default: 0
        // 24 return
        let mut code = vec![IINC, 0, 0xff, ILOAD_0, TABLESWITCH, 0, 0, 0];
        for number in [-4i32, 0, 0, 20] {
            code.extend_from_slice(&number.to_be_bytes());
        }
        code.push(RETURN);
        let both_ways = BothWays::of(&code);
        assert_eq!(both_ways.made.in_machine_code, 3);
        let set_up = |frame: &mut crate::vm::stack::stack_frame::StackFrame| frame.set_local(0, 5);
        let (_, locals, _) = both_ways.run(set_up);
        assert_eq!(locals[0], Slot::Value(0));
        // the default goes back to the head four times, and the code asks at each
        let (frame, polled) = both_ways.run_the_code_asked_to_stop(set_up);
        assert_eq!(polled, 4);
        assert_eq!(frame.1[0], Slot::Value(0));
    }

    #[test]
    fn should_leave_a_switch_with_a_key_twice_to_the_handler() {
        // no compiler of Java writes one, and the code generator takes a key once
        let mut code = switching(None, &[3, 3]);
        let made = crate::vm::jit::both_ways::made_of(&code);
        assert_eq!(made.by_the_handler, 2);
        // with the keys apart it is machine code
        code[20..24].copy_from_slice(&4i32.to_be_bytes());
        let made = crate::vm::jit::both_ways::made_of(&code);
        assert_eq!(made.by_the_handler, 1);
    }
}
