//! The comparisons, in machine code: `lcmp`, `fcmpl`, `fcmpg`, `dcmpl` and `dcmpg`, which leave
//! -1, 0 or 1 on the operand stack, and the branches that compare, `ifeq` to `ifle`,
//! `if_icmpeq` to `if_icmple`, `if_acmpeq` and `if_acmpne`. Their handlers are in
//! `execution_engine/ops_comparison_processor.rs`.
//!
//! A comparison of `float` or `double` with NaN is none of less, equal and greater: `fcmpl`
//! and `dcmpl` answer -1 for it, and `fcmpg` and `dcmpg` 1. The code has two comparisons for
//! that, one of which holds for NaN as well.
//!
//! A branch goes to the code of the block that starts where it goes, and polls first if it
//! does not go forward (`Code::branch_to`). `ifnull` and `ifnonnull` go by the handler.

use super::{target_of, Code, Flow};
use crate::vm::execution_engine::opcode::*;
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{types, Block, InstBuilder, Value};

/// Writes the machine code of the instruction `op` at `pc` with the operands `operands`, for
/// an operand stack of `depth` slots, if it is one of this file. `otherwise` is where a branch
/// that is not taken goes on. Returns where the code is after it, or `None` if the
/// instruction is none of this file, or a branch that the code cannot follow.
pub(super) fn translate(
    code: &mut Code<'_, '_>,
    op: u8,
    operands: &[u8],
    pc: usize,
    depth: usize,
    otherwise: Option<Block>,
) -> Option<Flow> {
    match op {
        LCMP => {
            let a = code.long_of(code.of_the_stack(depth - 4));
            let b = code.long_of(code.of_the_stack(depth - 2));
            let greater = code.builder.ins().icmp(IntCC::SignedGreaterThan, a, b);
            let less = code.builder.ins().icmp(IntCC::SignedLessThan, a, b);
            put_sign(code, code.of_the_stack(depth - 4), greater, less);
            Some(Flow::On)
        }
        FCMPL | FCMPG => {
            let a = code.float_of(code.of_the_stack(depth - 2));
            let b = code.float_of(code.of_the_stack(depth - 1));
            let (greater, less) = of_floats(code, op == FCMPG, a, b);
            put_sign(code, code.of_the_stack(depth - 2), greater, less);
            Some(Flow::On)
        }
        DCMPL | DCMPG => {
            let a = code.double_of(code.of_the_stack(depth - 4));
            let b = code.double_of(code.of_the_stack(depth - 2));
            let (greater, less) = of_floats(code, op == DCMPG, a, b);
            put_sign(code, code.of_the_stack(depth - 4), greater, less);
            Some(Flow::On)
        }
        IFEQ..=IF_ACMPNE => {
            let target = target_of(operands, pc);
            let otherwise = otherwise.filter(|_| code.can_branch_to(target))?;
            let taken = match op {
                IFEQ..=IFLE => {
                    let a = code.value_of(code.of_the_stack(depth - 1));
                    let holds = condition(op - IFEQ);
                    code.builder.ins().icmp_imm_s(holds, a, 0)
                }
                _ => {
                    // two `int`s, or two references, which are the same if their words are
                    let a = code.value_of(code.of_the_stack(depth - 2));
                    let b = code.value_of(code.of_the_stack(depth - 1));
                    let holds = match op {
                        IF_ACMPEQ => IntCC::Equal,
                        IF_ACMPNE => IntCC::NotEqual,
                        _ => condition(op - IF_ICMPEQ),
                    };
                    code.builder.ins().icmp(holds, a, b)
                }
            };
            code.branch_to(Some((taken, otherwise)), target, pc);
            Some(Flow::Ended)
        }
        _ => None,
    }
}

/// The condition of a branch, by its place among the six of its kind: equal, not equal, less,
/// greater or equal, greater, less or equal.
fn condition(place: u8) -> IntCC {
    match place {
        0 => IntCC::Equal,
        1 => IntCC::NotEqual,
        2 => IntCC::SignedLessThan,
        3 => IntCC::SignedGreaterThanOrEqual,
        4 => IntCC::SignedGreaterThan,
        _ => IntCC::SignedLessThanOrEqual,
    }
}

/// Whether `a` is greater than `b`, and whether it is less, for two numbers of `float` or of
/// `double`. If one of them is NaN, it is taken for greater when `greater_for_nan` is set,
/// and for less when it is not.
fn of_floats(
    code: &mut Code<'_, '_>,
    greater_for_nan: bool,
    a: Value,
    b: Value,
) -> (Value, Value) {
    let (greater, less) = match greater_for_nan {
        true => (FloatCC::UnorderedOrGreaterThan, FloatCC::LessThan),
        false => (FloatCC::GreaterThan, FloatCC::UnorderedOrLessThan),
    };
    let greater = code.builder.ins().fcmp(greater, a, b);
    let less = code.builder.ins().fcmp(less, a, b);
    (greater, less)
}

/// Writes to the slot `slot` what a comparison leaves: 1 if `greater` is set, -1 if `less`
/// is, and 0 if neither is.
fn put_sign(code: &mut Code<'_, '_>, slot: usize, greater: Value, less: Value) {
    let greater = code.builder.ins().uextend(types::I32, greater);
    let less = code.builder.ins().uextend(types::I32, less);
    let sign = code.builder.ins().isub(greater, less);
    code.put_value(slot, sign);
}

#[cfg(test)]
mod tests {
    use crate::vm::execution_engine::opcode::*;
    use crate::vm::jit::both_ways::BothWays;
    use crate::vm::stack::slot::Slot;

    const INTS: [i32; 7] = [0, 1, -1, 2, -2, i32::MAX, i32::MIN];

    /// Whether the branch `op` is taken with the locals 0 and 1 as `set_up` leaves them, both
    /// ways. The method stores 1 to the local 2 where the branch is not taken, and goes past
    /// the store where it is. `loads` are the instructions that put on the operand stack what
    /// the branch compares.
    fn taken(both_ways: &BothWays, a: Slot, b: Slot) -> bool {
        let (_, locals, stack) = both_ways.run(|frame| {
            frame.set_local(0, a);
            frame.set_local(1, b);
        });
        assert_eq!(stack, []);
        locals[2] == Slot::Value(0)
    }

    /// A method that branches by `op` on what `loads` put on the operand stack, past a store
    /// of 1 to the local 2.
    fn branching(loads: &[u8], op: u8) -> BothWays {
        let mut code = loads.to_vec();
        code.extend_from_slice(&[op, 0, 5, ICONST_1, ISTORE_2, RETURN]);
        let both_ways = BothWays::of(&code);
        // all of it but the return
        assert_eq!(
            (
                both_ways.made.in_machine_code,
                both_ways.made.by_the_handler
            ),
            (loads.len() + 3, 1)
        );
        both_ways
    }

    #[test]
    fn should_branch_by_the_sign_of_a_number() {
        type OfOne = fn(i32) -> bool;
        let conditions: [(u8, OfOne); 6] = [
            (IFEQ, |a| a == 0),
            (IFNE, |a| a != 0),
            (IFLT, |a| a < 0),
            (IFGE, |a| a >= 0),
            (IFGT, |a| a > 0),
            (IFLE, |a| a <= 0),
        ];
        for (op, holds) in conditions {
            let both_ways = branching(&[ILOAD_0], op);
            for a in INTS {
                let is_taken = taken(&both_ways, Slot::Value(a), Slot::Value(0));
                assert_eq!(is_taken, holds(a), "{op} of {a}");
            }
        }
    }

    #[test]
    fn should_branch_by_two_numbers() {
        type OfTwo = fn(i32, i32) -> bool;
        let conditions: [(u8, OfTwo); 6] = [
            (IF_ICMPEQ, |a, b| a == b),
            (IF_ICMPNE, |a, b| a != b),
            (IF_ICMPLT, |a, b| a < b),
            (IF_ICMPGE, |a, b| a >= b),
            (IF_ICMPGT, |a, b| a > b),
            (IF_ICMPLE, |a, b| a <= b),
        ];
        for (op, holds) in conditions {
            let both_ways = branching(&[ILOAD_0, ILOAD_1], op);
            for a in INTS {
                for b in INTS {
                    let is_taken = taken(&both_ways, Slot::Value(a), Slot::Value(b));
                    // the least number is less than the largest: the numbers have a sign
                    assert_eq!(is_taken, holds(a, b), "{op} of {a} and {b}");
                }
            }
        }
    }

    #[test]
    fn should_branch_by_two_references() {
        let same = branching(&[ALOAD_0, ALOAD_1], IF_ACMPEQ);
        let other = branching(&[ALOAD_0, ALOAD_1], IF_ACMPNE);
        for (a, b) in [(7, 7), (7, 8), (0, 0), (0, 7), (-1, -1)] {
            let (a, b) = (Slot::Ref(a), Slot::Ref(b));
            assert_eq!(taken(&same, a, b), a == b, "{a:?} and {b:?}");
            assert_eq!(taken(&other, a, b), a != b, "{a:?} and {b:?}");
        }
    }

    #[test]
    fn should_compare_two_longs() {
        let both_ways = BothWays::of(&[LLOAD_0, LLOAD_2, LCMP, RETURN]);
        assert_eq!(both_ways.made.in_machine_code, 3);
        let longs = [0, 1, -1, 1 << 32, -(1 << 32), i64::MAX, i64::MIN];
        for a in longs {
            for b in longs {
                let (_, _, stack) = both_ways.run(|frame| {
                    frame.set_local(0, a);
                    frame.set_local(2, b);
                });
                // by the whole number, and not by its low half
                assert_eq!(stack, [Slot::Value(a.cmp(&b) as i32)], "{a} and {b}");
            }
        }
    }

    #[test]
    fn should_compare_two_floats_with_one_answer_for_nan_by_the_instruction() {
        let floats = [
            0.0f32,
            -0.0,
            1.5,
            -1.5,
            f32::MAX,
            f32::MIN_POSITIVE,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
        ];
        for (op, for_nan) in [(FCMPL, -1), (FCMPG, 1)] {
            let both_ways = BothWays::of(&[FLOAD_0, FLOAD_1, op, RETURN]);
            assert_eq!(both_ways.made.in_machine_code, 3);
            for a in floats {
                for b in floats {
                    let (_, _, stack) = both_ways.run(|frame| {
                        frame.set_local(0, a);
                        frame.set_local(1, b);
                    });
                    // zero is zero with either sign
                    let expected = a.partial_cmp(&b).map_or(for_nan, |order| order as i32);
                    assert_eq!(stack, [Slot::Value(expected)], "{op} of {a} and {b}");
                }
            }
        }
    }

    #[test]
    fn should_compare_two_doubles_with_one_answer_for_nan_by_the_instruction() {
        let doubles = [
            0.0f64,
            -0.0,
            1.5,
            -1.5,
            f64::MAX,
            f64::MIN_POSITIVE,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
        ];
        for (op, for_nan) in [(DCMPL, -1), (DCMPG, 1)] {
            let both_ways = BothWays::of(&[DLOAD_0, DLOAD_2, op, RETURN]);
            assert_eq!(both_ways.made.in_machine_code, 3);
            for a in doubles {
                for b in doubles {
                    let (_, _, stack) = both_ways.run(|frame| {
                        frame.set_local(0, a);
                        frame.set_local(2, b);
                    });
                    let expected = a.partial_cmp(&b).map_or(for_nan, |order| order as i32);
                    assert_eq!(stack, [Slot::Value(expected)], "{op} of {a} and {b}");
                }
            }
        }
    }
}
