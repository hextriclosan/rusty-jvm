//! The calls of the methods of the JDK that the compiler knows: it has machine code for what such
//! a method returns, and makes no call.
//!
//! | The method | The machine code |
//! |---|---|
//! | `Double.doubleToRawLongBits`, `Double.longBitsToDouble`, `Float.floatToRawIntBits`, `Float.intBitsToFloat` | none: a slot has a number by its bits, so what is returned is what was given |
//! | `sqrt`, `floor`, `ceil` and `rint` of `Math` and of `StrictMath` | the instruction that the processor has for it. IEEE 754 tells the result to the last bit, so it is that of the Java code of the JDK. |
//! | `Object.getClass` | two loads: what describes the object, and the `Class` object that it keeps for its class. The first time that an object of a class is asked, the code leaves, and the interpreter makes the call, which keeps it. |
//!
//! Each of the others is a static method that throws nothing and looks at no frame. So a method that
//! calls one can still be inside the code of its caller (`inside.rs`).

use super::Code;
use crate::vm::jit::runtime::{known_method, Known};
use crate::vm::method_area::java_class::Refs;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, InstBuilder};

/// The method that an `invokestatic` by the constant at `index` of a class with the constants
/// `refs` calls, if it is one that the compiler knows.
pub(super) fn known(refs: Option<&'static Refs>, index: u16) -> Option<Known> {
    known_method(refs?, index)
}

/// Writes `Object.getClass`, for the call at `pc` with an operand stack of `depth` slots: the `Class`
/// object takes the place of the object.
pub(super) fn get_class(code: &mut Code<'_, '_>, pc: usize, depth: usize) {
    let slot = code.of_the_stack(depth - 1);
    let object = code.value_of(slot);
    let mut leaving = None;
    let (_, described_by) = code.object_of(object, &mut leaving, pc, depth);
    let at = code.to_an_object.mirror_at;
    let mirror = code
        .builder
        .ins()
        .load(types::I32, Code::flags(), described_by, at);
    let is_not_kept = code.builder.ins().icmp_imm_s(IntCC::Equal, mirror, 0);
    code.leave_by(&mut leaving, is_not_kept, pc, depth);
    code.put_reference(slot, mirror);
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

#[cfg(test)]
mod tests {
    use crate::vm::execution_engine::opcode::*;
    use crate::vm::heap::heap::HEAP;
    use crate::vm::heap::java_instance::JavaInstance;
    use crate::vm::heap::layout::testing::layout;
    use crate::vm::jit::both_ways::BothWays;
    use crate::vm::method_area::java_class::Refs;
    use crate::vm::method_area::method_refs::MethodRef;
    use crate::vm::stack::slot::Slot;
    use crate::vm::stack::stack_frame::StackFrame;
    use std::sync::atomic::Ordering;

    #[test]
    fn should_have_the_class_of_an_object_from_what_describes_it() {
        let refs = Refs::for_a_test(8);
        let get_class =
            || MethodRef::new(OBJECT.to_string(), "getClass", "()Ljava/lang/Class;", false);
        refs.methods().get_or_read(1, get_class).unwrap();
        let code = [ICONST_5, ALOAD_0, INVOKEVIRTUAL, 0, 1, RETURN];
        let both_ways = BothWays::of_a_class(&code, Some(refs));
        assert_eq!(both_ways.made.by_the_handler, 1);

        let of_a_class = layout(990_620, 16, &[(OBJECT, &[])]);
        let object = HEAP.create_instance(JavaInstance::new(of_a_class));
        let on = |reference: i32| {
            move |frame: &mut StackFrame| frame.set_local(0, Slot::Ref(reference))
        };
        // no object of the class was asked before: the interpreter makes the call, as for null
        for reference in [object, 0] {
            let (pc, _, stack) = both_ways.run_the_code(on(reference));
            assert_eq!((pc, stack), (2, vec![Slot::Value(5), Slot::Ref(reference)]));
        }

        // An array keeps the `Class` object of its type in the same place. The number is that of no
        // object here: nobody follows it.
        let array = HEAP.create_array("[Lof/this/test;", 1);
        let kept = [(object, 77), (array, 78)];
        for (reference, mirror) in kept {
            let place = HEAP.inspect(reference, |object| object.mirror()).unwrap();
            place.store(mirror, Ordering::Relaxed);
        }
        for (reference, mirror) in kept {
            let (_, _, stack) = both_ways.run_the_code(on(reference));
            assert_eq!(stack, [Slot::Value(5), Slot::Ref(mirror)]);
        }
    }

    const OBJECT: &str = "java/lang/Object";
}
