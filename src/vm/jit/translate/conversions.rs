//! The conversions of one type of number to another, in machine code: the fifteen from `i2l`
//! to `i2s`. Their handlers are in `execution_engine/ops_conversion_processor.rs`.
//!
//! Where Java and the machine differ, the code is told (`docs/jit.md`, phase 1). A `float` or
//! a `double` that is too large for an `int` or a `long` becomes the largest number of that
//! type, one that is too small the least, and NaN becomes zero: the conversion of the code
//! generator that saturates does that, where the plain one of some machines traps or gives
//! another number. A whole number that a `float` or a `double` has no room for becomes the
//! nearest one it has.

use super::Code;
use crate::vm::execution_engine::opcode::*;
use cranelift_codegen::ir::{types, InstBuilder};

/// Writes the machine code of the instruction `op`, for an operand stack of `depth` slots, if
/// it is one of this file. Returns whether it is.
pub(super) fn translate(code: &mut Code<'_, '_>, op: u8, depth: usize) -> bool {
    match op {
        I2L | I2F | I2D | I2B | I2C | I2S => {
            let slot = code.of_the_stack(depth - 1);
            let number = code.value_of(slot);
            match op {
                I2L => {
                    let converted = code.builder.ins().sextend(types::I64, number);
                    code.put_long(slot, converted);
                }
                I2F => {
                    let converted = code.builder.ins().fcvt_from_sint(types::F32, number);
                    code.put_float(slot, converted);
                }
                I2D => {
                    let converted = code.builder.ins().fcvt_from_sint(types::F64, number);
                    code.put_double(slot, converted);
                }
                _ => {
                    // the low bits of the number, with the sign of a `byte` or of a `short`,
                    // or with none for a `char`
                    let narrow = match op {
                        I2B => types::I8,
                        _ => types::I16,
                    };
                    let low = code.builder.ins().ireduce(narrow, number);
                    let converted = match op {
                        I2C => code.builder.ins().uextend(types::I32, low),
                        _ => code.builder.ins().sextend(types::I32, low),
                    };
                    code.put_value(slot, converted);
                }
            }
        }
        L2I | L2F | L2D => {
            let slot = code.of_the_stack(depth - 2);
            let number = code.long_of(slot);
            match op {
                L2I => {
                    let converted = code.builder.ins().ireduce(types::I32, number);
                    code.put_value(slot, converted);
                }
                L2F => {
                    let converted = code.builder.ins().fcvt_from_sint(types::F32, number);
                    code.put_float(slot, converted);
                }
                _ => {
                    let converted = code.builder.ins().fcvt_from_sint(types::F64, number);
                    code.put_double(slot, converted);
                }
            }
        }
        F2I | F2L | F2D => {
            let slot = code.of_the_stack(depth - 1);
            let number = code.float_of(slot);
            match op {
                F2I => {
                    let converted = code.builder.ins().fcvt_to_sint_sat(types::I32, number);
                    code.put_value(slot, converted);
                }
                F2L => {
                    let converted = code.builder.ins().fcvt_to_sint_sat(types::I64, number);
                    code.put_long(slot, converted);
                }
                _ => {
                    let converted = code.builder.ins().fpromote(types::F64, number);
                    code.put_double(slot, converted);
                }
            }
        }
        D2I | D2L | D2F => {
            let slot = code.of_the_stack(depth - 2);
            let number = code.double_of(slot);
            match op {
                D2I => {
                    let converted = code.builder.ins().fcvt_to_sint_sat(types::I32, number);
                    code.put_value(slot, converted);
                }
                D2L => {
                    let converted = code.builder.ins().fcvt_to_sint_sat(types::I64, number);
                    code.put_long(slot, converted);
                }
                _ => {
                    let converted = code.builder.ins().fdemote(types::F32, number);
                    code.put_float(slot, converted);
                }
            }
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use crate::vm::execution_engine::opcode::*;
    use crate::vm::jit::both_ways::BothWays;
    use crate::vm::stack::slot::Slot;
    use crate::vm::stack::stack_frame::StackFrame;

    const INTS: [i32; 12] = [
        0,
        1,
        -1,
        127,
        128,
        -129,
        65_535,
        65_536,
        // the first whole number that a `float` has no room for
        16_777_217,
        0x1234_5678,
        i32::MAX,
        i32::MIN,
    ];
    const LONGS: [i64; 11] = [
        0,
        1,
        -1,
        i32::MAX as i64 + 1,
        i32::MIN as i64 - 1,
        // the first whole number that a `double` has no room for
        (1 << 53) + 1,
        -(1 << 53) - 1,
        0x1234_5678_9abc_def0,
        1 << 32,
        i64::MAX,
        i64::MIN,
    ];
    const FLOATS: [f32; 14] = [
        0.0,
        -0.0,
        0.5,
        -0.5,
        1.9,
        -1.9,
        // too large and too small for an `int`, and for a `long`
        2_147_483_648.0,
        -2_147_483_904.0,
        1.0e19,
        -1.0e19,
        f32::MAX,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
    ];
    const DOUBLES: [f64; 16] = [
        0.0,
        -0.0,
        0.5,
        -0.5,
        1.9,
        -1.9,
        2_147_483_647.5,
        -2_147_483_648.5,
        9.3e18,
        -9.3e18,
        // too large for a `float`, and too small for it to tell from zero
        1.0e300,
        1.0e-300,
        f64::MAX,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ];

    fn one(bits: i32) -> Vec<Slot> {
        vec![Slot::Value(bits)]
    }

    fn two(bits: i64) -> Vec<Slot> {
        vec![Slot::Value(bits as i32), Slot::Value((bits >> 32) as i32)]
    }

    /// Runs the conversion `op` both ways on each of `numbers`, which `set` puts in the
    /// local 0 and `load` on the operand stack, and compares what it leaves there with what
    /// `expected` tells.
    fn converted<T: Copy + std::fmt::Debug>(
        load: u8,
        op: u8,
        numbers: &[T],
        set: impl Fn(&mut StackFrame, T),
        expected: impl Fn(T) -> Vec<Slot>,
    ) {
        let both_ways = BothWays::of(&[load, op, RETURN]);
        let made = both_ways.made;
        assert_eq!((made.in_machine_code, made.by_the_handler), (2, 1), "{op}");
        for number in numbers {
            let (_, _, stack) = both_ways.run(|frame| set(frame, *number));
            assert_eq!(stack, expected(*number), "{op} of {number:?}");
        }
    }

    #[test]
    fn should_convert_an_int() {
        let set = |frame: &mut StackFrame, number: i32| frame.set_local(0, number);
        converted(ILOAD_0, I2L, &INTS, set, |a| two(i64::from(a)));
        // to the nearest number that the type has
        converted(ILOAD_0, I2F, &INTS, set, |a| {
            one((a as f32).to_bits() as i32)
        });
        converted(ILOAD_0, I2D, &INTS, set, |a| {
            two(f64::from(a).to_bits() as i64)
        });
        // the low bits, with their sign or with none
        converted(ILOAD_0, I2B, &INTS, set, |a| one(i32::from(a as i8)));
        converted(ILOAD_0, I2C, &INTS, set, |a| one(i32::from(a as u16)));
        converted(ILOAD_0, I2S, &INTS, set, |a| one(i32::from(a as i16)));
    }

    #[test]
    fn should_convert_a_long() {
        let set = |frame: &mut StackFrame, number: i64| frame.set_local(0, number);
        converted(LLOAD_0, L2I, &LONGS, set, |a| one(a as i32));
        converted(LLOAD_0, L2F, &LONGS, set, |a| {
            one((a as f32).to_bits() as i32)
        });
        converted(LLOAD_0, L2D, &LONGS, set, |a| {
            two((a as f64).to_bits() as i64)
        });
    }

    #[test]
    fn should_convert_a_float_with_the_largest_number_for_one_too_large_and_zero_for_nan() {
        let set = |frame: &mut StackFrame, number: f32| frame.set_local(0, number);
        converted(FLOAD_0, F2I, &FLOATS, set, |a| one(a as i32));
        converted(FLOAD_0, F2L, &FLOATS, set, |a| two(a as i64));
        converted(FLOAD_0, F2D, &FLOATS, set, |a| {
            two(f64::from(a).to_bits() as i64)
        });
    }

    #[test]
    fn should_convert_a_double_with_the_largest_number_for_one_too_large_and_zero_for_nan() {
        let set = |frame: &mut StackFrame, number: f64| frame.set_local(0, number);
        converted(DLOAD_0, D2I, &DOUBLES, set, |a| one(a as i32));
        converted(DLOAD_0, D2L, &DOUBLES, set, |a| two(a as i64));
        // an infinity for a number too large for a `float`, and zero for one too small
        converted(DLOAD_0, D2F, &DOUBLES, set, |a| {
            one((a as f32).to_bits() as i32)
        });
    }

    #[test]
    fn should_convert_what_is_on_top_and_leave_what_is_below() {
        // an `int` below, then a `long` made of one slot and a `float` made of two
        let code = [ICONST_5, ILOAD_0, I2L, L2F, F2D, D2I, RETURN];
        let both_ways = BothWays::of(&code);
        assert_eq!(both_ways.made.in_machine_code, 6);
        let (_, _, stack) = both_ways.run(|frame| frame.set_local(0, 16_777_217));
        assert_eq!(stack, [Slot::Value(5), Slot::Value(16_777_216)]);
    }
}
