//! The calls of the methods of the JDK that the compiler knows: it has machine code for what such
//! a method returns, and makes no call.
//!
//! | The method | The machine code |
//! |---|---|
//! | `Double.doubleToRawLongBits`, `Double.longBitsToDouble`, `Float.floatToRawIntBits`, `Float.intBitsToFloat` | none: a slot has a number by its bits, so what is returned is what was given |
//! | `sqrt`, `floor`, `ceil` and `rint` of `Math` and of `StrictMath` | the instruction that the processor has for it. IEEE 754 tells the result to the last bit, so it is that of the Java code of the JDK. |
//! | `Thread.currentThread` | a load: what the code is given has it (`runtime::CURRENT_THREAD_AT`) |
//! | `System.identityHashCode` | arithmetic: the hash code is the number of the object, mixed (`object::hash_of_the_number`) |
//! | `Object.getClass` | two loads: what describes the object, and the `Class` object that it keeps for its class. The first time that an object of a class is asked, the code leaves, and the interpreter makes the call, which keeps it. |
//!
//! Each of the others is a static method that throws nothing and looks at no frame. So a method that
//! calls one can still be inside the code of its caller (`inside.rs`).

use super::Code;
use crate::vm::jit::runtime::{known_method, Known, CURRENT_THREAD_AT};
use crate::vm::method_area::java_class::Refs;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, InstBuilder, Value};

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
    match known {
        Known::SameBits => return,
        Known::CurrentThread => {
            let (context, at) = (code.context, CURRENT_THREAD_AT);
            let thread = code
                .builder
                .ins()
                .load(types::I32, Code::flags(), context, at);
            let top = code.of_the_stack(depth);
            return code.put_reference(top, thread);
        }
        Known::IdentityHash => {
            let top = code.of_the_stack(depth - 1);
            let object = code.value_of(top);
            let hash = hash_of(code, object);
            return code.put_value(top, hash);
        }
        _ => {}
    }
    let argument = code.of_the_stack(depth - 2);
    let number = code.double_of(argument);
    let write = code.builder.ins();
    let result = match known {
        Known::SameBits | Known::CurrentThread | Known::IdentityHash => number,
        Known::SquareRoot => write.sqrt(number),
        Known::Floor => write.floor(number),
        Known::Ceil => write.ceil(number),
        // to the nearest integer, and to the even one of two that are as near
        Known::Rint => write.nearest(number),
    };
    code.put_double(argument, result);
}

/// What `object::hash_of_the_number` makes of `number`, step by step.
fn hash_of(code: &mut Code<'_, '_>, number: Value) -> Value {
    const BITS: i64 = i32::MAX as i64;
    let mut hash = code.builder.ins().band_imm_u(number, BITS);
    for (shift, factor) in [(16, 0x85eb_ca6b_u32), (13, 0xc2b2_ae35)] {
        let high = code.builder.ins().ushr_imm_u(hash, shift);
        hash = code.builder.ins().bxor(hash, high);
        let factor = code
            .builder
            .ins()
            .iconst(types::I32, i64::from(factor as i32));
        hash = code.builder.ins().imul(hash, factor);
        hash = code.builder.ins().band_imm_u(hash, BITS);
    }
    let high = code.builder.ins().ushr_imm_u(hash, 16);
    code.builder.ins().bxor(hash, high)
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
