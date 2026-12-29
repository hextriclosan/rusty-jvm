//! Arithmetic, in machine code. Of `int` and `long`: `iadd`, `isub`, `imul`, `idiv`, `irem`,
//! `ineg`, the shifts and `iand`, `ior`, `ixor`, the same of `long`, and `iinc`. Their handlers are in
//! `execution_engine/ops_math_processor.rs`.
//!
//! Where Java and the machine differ, the code is told (`docs/jit.md`, phase 1):
//!
//! - A division by zero is an `ArithmeticException` in Java, and a trap of the machine. The
//!   code checks the divisor, and leaves for zero: the interpreter does the instruction, and
//!   throws.
//! - The least number by -1 is the least number in Java, with no error, and its remainder is
//!   zero. Some machines trap for it, so the code gives the answer by itself.
//! - A shift takes its count by its low five bits, six for a `long`. So does the shift of the
//!   code generator.
//!
//! `iinc` adds a number that the instruction has in itself to a local. Its `wide` form is in
//! `extended.rs`.
//!
//! The arithmetic of `float` and `double` is here as well: `fadd`, `fsub`, `fmul`, `fdiv`,
//! `fneg` and the same of `double`, which the machine does as Java has them, and `frem` and
//! `drem`, which call the function of the VM that the handler of the interpreter goes by
//! (`runtime::frem`, `runtime::drem`).

use super::Code;
use crate::vm::execution_engine::opcode::*;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, BlockArg, InstBuilder, Type, Value};

/// Writes the machine code of the instruction `op` at `pc` with the operands `operands`, for
/// an operand stack of `depth` slots, if it is one of this file. Returns whether it is.
pub(super) fn translate(
    code: &mut Code<'_, '_>,
    op: u8,
    operands: &[u8],
    pc: usize,
    depth: usize,
) -> bool {
    match op {
        IINC => {
            let (local, by) = (usize::from(operands[0]), i32::from(operands[1] as i8));
            return increment(code, local, by);
        }
        IADD | ISUB | IMUL | IAND | IOR | IXOR | ISHL | ISHR | IUSHR => {
            let (a, b) = two_ints(code, depth);
            let result = of_two(code, op, a, b);
            code.put_value(code.of_the_stack(depth - 2), result);
        }
        LADD | LSUB | LMUL | LAND | LOR | LXOR => {
            let (a, b) = two_longs(code, depth);
            let result = of_two(code, op, a, b);
            code.put_long(code.of_the_stack(depth - 4), result);
        }
        LSHL | LSHR | LUSHR => {
            // a `long`, and above it the count, which is an `int`
            let a = code.long_of(code.of_the_stack(depth - 3));
            let count = code.value_of(code.of_the_stack(depth - 1));
            let result = of_two(code, op, a, count);
            code.put_long(code.of_the_stack(depth - 3), result);
        }
        INEG => {
            let a = code.value_of(code.of_the_stack(depth - 1));
            let result = code.builder.ins().ineg(a);
            code.put_value(code.of_the_stack(depth - 1), result);
        }
        LNEG => {
            let a = code.long_of(code.of_the_stack(depth - 2));
            let result = code.builder.ins().ineg(a);
            code.put_long(code.of_the_stack(depth - 2), result);
        }
        FADD | FSUB | FMUL | FDIV | FREM => {
            let a = code.float_of(code.of_the_stack(depth - 2));
            let b = code.float_of(code.of_the_stack(depth - 1));
            let result = of_two_floats(code, op, a, b);
            code.put_float(code.of_the_stack(depth - 2), result);
        }
        DADD | DSUB | DMUL | DDIV | DREM => {
            let a = code.double_of(code.of_the_stack(depth - 4));
            let b = code.double_of(code.of_the_stack(depth - 2));
            let result = of_two_floats(code, op, a, b);
            code.put_double(code.of_the_stack(depth - 4), result);
        }
        FNEG => {
            let a = code.float_of(code.of_the_stack(depth - 1));
            let result = code.builder.ins().fneg(a);
            code.put_float(code.of_the_stack(depth - 1), result);
        }
        DNEG => {
            let a = code.double_of(code.of_the_stack(depth - 2));
            let result = code.builder.ins().fneg(a);
            code.put_double(code.of_the_stack(depth - 2), result);
        }
        IDIV | IREM => {
            let (a, b) = two_ints(code, depth);
            let result = divided(code, op == IDIV, types::I32, a, b, pc, depth);
            code.put_value(code.of_the_stack(depth - 2), result);
        }
        LDIV | LREM => {
            let (a, b) = two_longs(code, depth);
            let result = divided(code, op == LDIV, types::I64, a, b, pc, depth);
            code.put_long(code.of_the_stack(depth - 4), result);
        }
        _ => return false,
    }
    true
}

/// Writes the machine code that adds `by` to the `int` in the local `local`, as `iinc` and its
/// `wide` form do: the sum wraps, and the local holds a value that is no reference after it.
/// Returns whether it did: an `iinc` of a local that the frame does not have is left to the
/// handler.
pub(super) fn increment(code: &mut Code<'_, '_>, local: usize, by: i32) -> bool {
    let Some(local) = code.locals(local, 1) else {
        return false;
    };
    let value = code.value_of(local);
    let sum = code.builder.ins().iadd_imm_s(value, i64::from(by));
    code.put_value(local, sum);
    true
}

/// The two `int`s on top of an operand stack of `depth` slots: the lower one first.
fn two_ints(code: &mut Code<'_, '_>, depth: usize) -> (Value, Value) {
    let a = code.value_of(code.of_the_stack(depth - 2));
    let b = code.value_of(code.of_the_stack(depth - 1));
    (a, b)
}

/// The two `long`s on top of an operand stack of `depth` slots: the lower one first.
fn two_longs(code: &mut Code<'_, '_>, depth: usize) -> (Value, Value) {
    let a = code.long_of(code.of_the_stack(depth - 4));
    let b = code.long_of(code.of_the_stack(depth - 2));
    (a, b)
}

/// What the instruction `op` makes of `a` and `b`, for the instructions of two numbers that
/// no check goes with. A sum, a difference and a product wrap, and a shift takes its count by
/// the low bits that the type of `a` has room for: as in Java.
fn of_two(code: &mut Code<'_, '_>, op: u8, a: Value, b: Value) -> Value {
    let ins = code.builder.ins();
    match op {
        IADD | LADD => ins.iadd(a, b),
        ISUB | LSUB => ins.isub(a, b),
        IMUL | LMUL => ins.imul(a, b),
        IAND | LAND => ins.band(a, b),
        IOR | LOR => ins.bor(a, b),
        IXOR | LXOR => ins.bxor(a, b),
        ISHL | LSHL => ins.ishl(a, b),
        ISHR | LSHR => ins.sshr(a, b),
        IUSHR | LUSHR => ins.ushr(a, b),
        _ => unreachable!("no instruction of two numbers: {op}"),
    }
}

/// What the instruction `op` makes of `a` and `b`, two numbers of `float` or two of `double`.
/// The machine does the sum, the difference, the product and the quotient as Java has them,
/// with the infinities, NaN and the two zeros, and no check goes with any: a division by zero
/// is an infinity or NaN. The remainder is a call.
fn of_two_floats(code: &mut Code<'_, '_>, op: u8, a: Value, b: Value) -> Value {
    match op {
        FADD | DADD => code.builder.ins().fadd(a, b),
        FSUB | DSUB => code.builder.ins().fsub(a, b),
        FMUL | DMUL => code.builder.ins().fmul(a, b),
        FDIV | DDIV => code.builder.ins().fdiv(a, b),
        FREM | DREM => code.remainder(op == DREM, a, b),
        _ => unreachable!("no instruction of two floating point numbers: {op}"),
    }
}

/// The quotient of `a` by `b`, or the remainder if `quotient` is not set, both numbers of the
/// type `of`. For the instruction at `pc`, which the method runs with an operand stack of
/// `depth` slots.
///
/// A divisor of zero makes the code leave, before anything of the instruction is done. A
/// divisor of -1 is answered with no division: the quotient is the dividend with its sign
/// turned, which for the least number is the least number, and the remainder is zero.
fn divided(
    code: &mut Code<'_, '_>,
    quotient: bool,
    of: Type,
    a: Value,
    b: Value,
    pc: usize,
    depth: usize,
) -> Value {
    let by_zero = code.builder.ins().icmp_imm_s(IntCC::Equal, b, 0);
    code.leave_if(by_zero, pc, depth);

    let by_minus_one = code.builder.create_block();
    let by_another = code.builder.create_block();
    let done = code.builder.create_block();
    let result = code.builder.append_block_param(done, of);
    let is_minus_one = code.builder.ins().icmp_imm_s(IntCC::Equal, b, -1);
    code.builder
        .ins()
        .brif(is_minus_one, by_minus_one, &[], by_another, &[]);

    code.builder.switch_to_block(by_minus_one);
    let answer = match quotient {
        true => code.builder.ins().ineg(a),
        false => code.builder.ins().iconst(of, 0),
    };
    code.builder.ins().jump(done, &[BlockArg::Value(answer)]);

    code.builder.switch_to_block(by_another);
    let answer = match quotient {
        true => code.builder.ins().sdiv(a, b),
        false => code.builder.ins().srem(a, b),
    };
    code.builder.ins().jump(done, &[BlockArg::Value(answer)]);

    code.builder.switch_to_block(done);
    result
}

#[cfg(test)]
mod tests {
    use crate::vm::execution_engine::opcode::*;
    use crate::vm::jit::both_ways::BothWays;
    use crate::vm::stack::slot::Slot;

    /// Numbers that arithmetic goes wrong with, if it does: the least and the largest, those
    /// around zero, and some that a shift takes for its count.
    const INTS: [i32; 13] = [
        0,
        1,
        -1,
        2,
        -2,
        7,
        -7,
        31,
        32,
        33,
        0x1234_5678,
        i32::MAX,
        i32::MIN,
    ];
    const LONGS: [i64; 14] = [
        0,
        1,
        -1,
        2,
        -7,
        63,
        64,
        65,
        0x1234_5678_9abc_def0,
        1 << 32,
        -(1 << 32),
        i32::MIN as i64,
        i64::MAX,
        i64::MIN,
    ];

    /// The two slots of the `long` `number`, as the interpreter keeps it: the low half first.
    fn slots_of(number: i64) -> [Slot; 2] {
        [
            Slot::Value(number as i32),
            Slot::Value((number >> 32) as i32),
        ]
    }

    /// Runs the instruction `op` on every pair of [`INTS`] both ways, and compares what it
    /// leaves on the operand stack with what `expected` tells for the pair.
    fn of_two_ints(op: u8, expected: impl Fn(i32, i32) -> i32) {
        let both_ways = BothWays::of(&[ILOAD_0, ILOAD_1, op, RETURN]);
        assert_eq!(
            (
                both_ways.made.in_machine_code,
                both_ways.made.by_the_handler
            ),
            (3, 1)
        );
        for a in INTS {
            for b in INTS {
                let (_, _, stack) = both_ways.run(|frame| {
                    frame.set_local(0, a);
                    frame.set_local(1, b);
                });
                assert_eq!(stack, [Slot::Value(expected(a, b))], "{op}: {a} and {b}");
            }
        }
    }

    /// [`of_two_ints`] for an instruction of two `long`s.
    fn of_two_longs(op: u8, expected: impl Fn(i64, i64) -> i64) {
        let both_ways = BothWays::of(&[LLOAD_0, LLOAD_2, op, RETURN]);
        assert_eq!(
            (
                both_ways.made.in_machine_code,
                both_ways.made.by_the_handler
            ),
            (3, 1)
        );
        for a in LONGS {
            for b in LONGS {
                let (_, _, stack) = both_ways.run(|frame| {
                    frame.set_local(0, a);
                    frame.set_local(2, b);
                });
                assert_eq!(stack, slots_of(expected(a, b)), "{op}: {a} and {b}");
            }
        }
    }

    /// [`of_two_ints`] for a shift of a `long`, whose count is an `int`.
    fn of_a_long_and_a_count(op: u8, expected: impl Fn(i64, i32) -> i64) {
        let both_ways = BothWays::of(&[LLOAD_0, ILOAD_2, op, RETURN]);
        assert_eq!(
            (
                both_ways.made.in_machine_code,
                both_ways.made.by_the_handler
            ),
            (3, 1)
        );
        for a in LONGS {
            for count in INTS.into_iter().chain([63, 64, 65, -64]) {
                let (_, _, stack) = both_ways.run(|frame| {
                    frame.set_local(0, a);
                    frame.set_local(2, count);
                });
                assert_eq!(stack, slots_of(expected(a, count)), "{op}: {a} by {count}");
            }
        }
    }

    #[test]
    fn should_add_subtract_and_multiply_with_no_error_for_a_number_too_large() {
        of_two_ints(IADD, i32::wrapping_add);
        of_two_ints(ISUB, i32::wrapping_sub);
        of_two_ints(IMUL, i32::wrapping_mul);
        of_two_longs(LADD, i64::wrapping_add);
        of_two_longs(LSUB, i64::wrapping_sub);
        of_two_longs(LMUL, i64::wrapping_mul);
    }

    #[test]
    fn should_do_and_or_and_xor_bit_by_bit() {
        of_two_ints(IAND, |a, b| a & b);
        of_two_ints(IOR, |a, b| a | b);
        of_two_ints(IXOR, |a, b| a ^ b);
        of_two_longs(LAND, |a, b| a & b);
        of_two_longs(LOR, |a, b| a | b);
        of_two_longs(LXOR, |a, b| a ^ b);
    }

    #[test]
    fn should_shift_by_the_low_bits_of_the_count() {
        // a shift of an `int` by 33 is a shift by 1, and one by -1 a shift by 31
        of_two_ints(ISHL, |a, count| a.wrapping_shl(count as u32));
        of_two_ints(ISHR, |a, count| a.wrapping_shr(count as u32));
        of_two_ints(IUSHR, |a, count| {
            (a as u32).wrapping_shr(count as u32) as i32
        });
        // and a shift of a `long` by 65 a shift by 1
        of_a_long_and_a_count(LSHL, |a, count| a.wrapping_shl(count as u32));
        of_a_long_and_a_count(LSHR, |a, count| a.wrapping_shr(count as u32));
        of_a_long_and_a_count(LUSHR, |a, count| {
            (a as u64).wrapping_shr(count as u32) as i64
        });
    }

    #[test]
    fn should_turn_the_sign_of_a_number() {
        let both_ways = BothWays::of(&[ILOAD_0, INEG, RETURN]);
        assert_eq!(both_ways.made.in_machine_code, 2);
        for a in INTS {
            let (_, _, stack) = both_ways.run(|frame| frame.set_local(0, a));
            // the least number stays the least number
            assert_eq!(stack, [Slot::Value(a.wrapping_neg())], "{a}");
        }
        let both_ways = BothWays::of(&[LLOAD_0, LNEG, RETURN]);
        assert_eq!(both_ways.made.in_machine_code, 2);
        for a in LONGS {
            let (_, _, stack) = both_ways.run(|frame| frame.set_local(0, a));
            assert_eq!(stack, slots_of(a.wrapping_neg()), "{a}");
        }
    }

    #[test]
    fn should_divide_by_every_number_but_zero() {
        let quotient = BothWays::of(&[ILOAD_0, ILOAD_1, IDIV, RETURN]);
        let remainder = BothWays::of(&[ILOAD_0, ILOAD_1, IREM, RETURN]);
        assert_eq!(quotient.made.in_machine_code, 3);
        assert_eq!(remainder.made.in_machine_code, 3);
        for a in INTS {
            for b in INTS.into_iter().filter(|b| *b != 0) {
                let set_up = |frame: &mut crate::vm::stack::stack_frame::StackFrame| {
                    frame.set_local(0, a);
                    frame.set_local(1, b);
                };
                // the least number by -1 is the least number, and nothing is left of it
                let (_, _, stack) = quotient.run(set_up);
                assert_eq!(stack, [Slot::Value(a.wrapping_div(b))], "{a} by {b}");
                let (_, _, stack) = remainder.run(set_up);
                assert_eq!(stack, [Slot::Value(a.wrapping_rem(b))], "{a} by {b}");
            }
        }

        let quotient = BothWays::of(&[LLOAD_0, LLOAD_2, LDIV, RETURN]);
        let remainder = BothWays::of(&[LLOAD_0, LLOAD_2, LREM, RETURN]);
        assert_eq!(quotient.made.in_machine_code, 3);
        assert_eq!(remainder.made.in_machine_code, 3);
        for a in LONGS {
            for b in LONGS.into_iter().filter(|b| *b != 0) {
                let set_up = |frame: &mut crate::vm::stack::stack_frame::StackFrame| {
                    frame.set_local(0, a);
                    frame.set_local(2, b);
                };
                let (_, _, stack) = quotient.run(set_up);
                assert_eq!(stack, slots_of(a.wrapping_div(b)), "{a} by {b}");
                let (_, _, stack) = remainder.run(set_up);
                assert_eq!(stack, slots_of(a.wrapping_rem(b)), "{a} by {b}");
            }
        }
    }

    #[test]
    fn should_leave_at_a_division_by_zero_with_the_frame_as_it_was_before() {
        // The interpreter throws an `ArithmeticException` for it. The code leaves with the
        // frame at the division, the two numbers on its operand stack, and nothing of the
        // instructions after it done: the interpreter goes on from there.
        for (op, pc) in [(IDIV, 3), (IREM, 3)] {
            let both_ways = BothWays::of(&[ICONST_4, ILOAD_0, ILOAD_1, op, ISTORE_2, RETURN]);
            let (at, locals, stack) = both_ways.run_the_code(|frame| {
                frame.set_local(0, 9);
                frame.set_local(1, 0);
                frame.set_local(2, 77);
            });
            assert_eq!(at, pc);
            assert_eq!(stack, [Slot::Value(4), Slot::Value(9), Slot::Value(0)]);
            assert_eq!(locals[2], Slot::Value(77));
        }
        for (op, pc) in [(LDIV, 3), (LREM, 3)] {
            let both_ways = BothWays::of(&[ICONST_4, LLOAD_0, LLOAD_2, op, LSTORE, 4, RETURN]);
            let (at, locals, stack) = both_ways.run_the_code(|frame| {
                frame.set_local(0, i64::MIN);
                frame.set_local(2, 0i64);
                frame.set_local(4, 77i64);
            });
            assert_eq!(at, pc);
            let [low, high] = slots_of(i64::MIN);
            let zero = Slot::Value(0);
            assert_eq!(stack, [Slot::Value(4), low, high, zero, zero]);
            assert_eq!(locals[4..6], slots_of(77));
        }
        // a `long` whose low half alone is zero is no zero
        let both_ways = BothWays::of(&[LLOAD_0, LLOAD_2, LDIV, RETURN]);
        let (at, _, stack) = both_ways.run(|frame| {
            frame.set_local(0, 1i64 << 40);
            frame.set_local(2, 1i64 << 32);
        });
        assert_eq!(at, 3);
        assert_eq!(stack, slots_of(1 << 8));
    }
}

#[cfg(test)]
mod tests_of_iinc {
    use crate::vm::execution_engine::opcode::*;
    use crate::vm::jit::both_ways::{made_of, BothWays};
    use crate::vm::stack::slot::Slot;

    #[test]
    fn should_add_the_number_of_the_instruction_to_a_local() {
        for by in [1i8, -1, 5, 127, -128] {
            let both_ways = BothWays::of(&[IINC, 3, by as u8, RETURN]);
            let made = both_ways.made;
            assert_eq!((made.in_machine_code, made.by_the_handler), (1, 1));
            for start in [0, 7, -7, i32::MAX, i32::MIN] {
                let (_, locals, stack) = both_ways.run(|frame| frame.set_local(3, start));
                // the sum wraps, as a sum of `iadd` does
                let expected = start.wrapping_add(i32::from(by));
                assert_eq!(locals[3], Slot::Value(expected), "{start} by {by}");
                assert_eq!(stack, []);
            }
        }
    }

    #[test]
    fn should_leave_a_value_that_is_no_reference_in_the_local() {
        // code that no compiler of Java writes: the interpreter takes the bits of whatever
        // the local holds, and so does the code
        let both_ways = BothWays::of(&[IINC, 0, 2, RETURN]);
        let (_, locals, _) = both_ways.run(|frame| frame.set_local(0, Slot::Ref(40)));
        assert_eq!(locals[0], Slot::Value(42));
    }

    #[test]
    fn should_leave_an_iinc_of_a_local_that_the_frame_does_not_have_to_the_handler() {
        let made = made_of(&[IINC, 8, 1, RETURN]);
        assert_eq!((made.in_machine_code, made.by_the_handler), (0, 2));
        let made = made_of(&[IINC, 7, 1, RETURN]);
        assert_eq!((made.in_machine_code, made.by_the_handler), (1, 1));
    }
}

#[cfg(test)]
mod tests_of_floats {
    use crate::vm::execution_engine::opcode::*;
    use crate::vm::jit::both_ways::BothWays;
    use crate::vm::stack::slot::Slot;

    /// Numbers that floating point arithmetic has rules of its own for: the two zeros, the
    /// infinities, NaN, the largest number and the smallest ones.
    const FLOATS: [f32; 13] = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        1.5,
        -2.75,
        f32::MAX,
        f32::MIN,
        f32::MIN_POSITIVE,
        1.0e-45,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
    ];
    const DOUBLES: [f64; 13] = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        1.5,
        -2.75,
        f64::MAX,
        f64::MIN,
        f64::MIN_POSITIVE,
        5.0e-324,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ];

    /// The two slots of the `double` `number`, as the interpreter keeps it.
    fn slots_of(number: f64) -> [Slot; 2] {
        let bits = number.to_bits();
        [Slot::Value(bits as i32), Slot::Value((bits >> 32) as i32)]
    }

    /// Runs the instruction `op` on every pair of [`FLOATS`] both ways, and compares the bits
    /// that it leaves on the operand stack with those of what `expected` tells for the pair.
    /// `by_a_function` is whether the instruction calls a function of the VM.
    fn of_two_floats(op: u8, by_a_function: bool, expected: impl Fn(f32, f32) -> f32) {
        let both_ways = BothWays::of(&[FLOAD_0, FLOAD_1, op, RETURN]);
        let made = both_ways.made;
        let instructions = (
            made.in_machine_code,
            made.by_a_function,
            made.by_the_handler,
        );
        assert_eq!(
            instructions,
            (
                3 - usize::from(by_a_function),
                usize::from(by_a_function),
                1
            )
        );
        for a in FLOATS {
            for b in FLOATS {
                let (_, _, stack) = both_ways.run(|frame| {
                    frame.set_local(0, a);
                    frame.set_local(1, b);
                });
                let bits = expected(a, b).to_bits() as i32;
                assert_eq!(stack, [Slot::Value(bits)], "{op}: {a} and {b}");
            }
        }
    }

    /// [`of_two_floats`] for an instruction of two `double`s.
    fn of_two_doubles(op: u8, by_a_function: bool, expected: impl Fn(f64, f64) -> f64) {
        let both_ways = BothWays::of(&[DLOAD_0, DLOAD_2, op, RETURN]);
        let made = both_ways.made;
        let instructions = (
            made.in_machine_code,
            made.by_a_function,
            made.by_the_handler,
        );
        assert_eq!(
            instructions,
            (
                3 - usize::from(by_a_function),
                usize::from(by_a_function),
                1
            )
        );
        for a in DOUBLES {
            for b in DOUBLES {
                let (_, _, stack) = both_ways.run(|frame| {
                    frame.set_local(0, a);
                    frame.set_local(2, b);
                });
                assert_eq!(stack, slots_of(expected(a, b)), "{op}: {a} and {b}");
            }
        }
    }

    #[test]
    fn should_add_subtract_multiply_and_divide_with_infinities_nan_and_two_zeros() {
        of_two_floats(FADD, false, |a, b| a + b);
        of_two_floats(FSUB, false, |a, b| a - b);
        of_two_floats(FMUL, false, |a, b| a * b);
        // a division by zero is an infinity, or NaN for zero by zero: no error
        of_two_floats(FDIV, false, |a, b| a / b);
        of_two_doubles(DADD, false, |a, b| a + b);
        of_two_doubles(DSUB, false, |a, b| a - b);
        of_two_doubles(DMUL, false, |a, b| a * b);
        of_two_doubles(DDIV, false, |a, b| a / b);
    }

    #[test]
    fn should_take_the_remainder_by_the_function_of_the_vm() {
        // with the sign of the dividend, also for zero, and NaN for an infinity or by zero
        of_two_floats(FREM, true, |a, b| a % b);
        of_two_doubles(DREM, true, |a, b| a % b);
    }

    #[test]
    fn should_turn_the_sign_of_a_floating_point_number() {
        let both_ways = BothWays::of(&[FLOAD_0, FNEG, RETURN]);
        assert_eq!(both_ways.made.in_machine_code, 2);
        for a in FLOATS {
            let (_, _, stack) = both_ways.run(|frame| frame.set_local(0, a));
            // the sign alone: of zero and of NaN as well
            assert_eq!(stack, [Slot::Value((-a).to_bits() as i32)], "{a}");
        }
        let both_ways = BothWays::of(&[DLOAD_0, DNEG, RETURN]);
        assert_eq!(both_ways.made.in_machine_code, 2);
        for a in DOUBLES {
            let (_, _, stack) = both_ways.run(|frame| frame.set_local(0, a));
            assert_eq!(stack, slots_of(-a), "{a}");
        }
    }
}
