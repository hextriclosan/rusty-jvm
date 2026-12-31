//! The calls of the methods of the JDK that the compiler knows: it has machine code for what such
//! a method returns, and makes no call.
//!
//! | The method | The machine code |
//! |---|---|
//! | `Double.doubleToRawLongBits`, `Double.longBitsToDouble`, `Float.floatToRawIntBits`, `Float.intBitsToFloat` | none: a slot has a number by its bits, so what is returned is what was given |
//! | `sqrt`, `floor`, `ceil` and `rint` of `Math` and of `StrictMath` | the instruction that the processor has for it. IEEE 754 tells the result to the last bit, so it is that of the Java code of the JDK. |
//!
//! Each of them is a static method that throws nothing and looks at no frame. So a method that
//! calls one can still be inside the code of its caller (`inside.rs`).

use super::Code;
use crate::vm::jit::runtime::{known_method, Known};
use crate::vm::method_area::java_class::Refs;
use cranelift_codegen::ir::InstBuilder;

/// The method that an `invokestatic` by the constant at `index` of a class with the constants
/// `refs` calls, if it is one that the compiler knows.
pub(super) fn known(refs: Option<&'static Refs>, index: u16) -> Option<Known> {
    known_method(refs?, index)
}

/// Writes what the method `known` does, for a call with an operand stack of `depth` slots: what it
/// returns takes the place of its argument.
pub(super) fn translate(code: &mut Code<'_, '_>, known: Known, depth: usize) {
    if known == Known::SameBits {
        return;
    }
    let argument = code.of_the_stack(depth - 2);
    let number = code.double_of(argument);
    let write = code.builder.ins();
    let result = match known {
        Known::SameBits => number,
        Known::SquareRoot => write.sqrt(number),
        Known::Floor => write.floor(number),
        Known::Ceil => write.ceil(number),
        // to the nearest integer, and to the even one of two that are as near
        Known::Rint => write.nearest(number),
    };
    code.put_double(argument, result);
}
