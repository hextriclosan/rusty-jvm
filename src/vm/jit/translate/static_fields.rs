//! Static fields, in machine code: `getstatic` and `putstatic` of a field that the interpreter
//! keeps for the class of the method. Their handlers are in
//! `execution_engine/ops_reference_processor.rs`.
//!
//! The interpreter keeps a static field with the class of an instruction that means it, once
//! the class that declares the field is initialized (`FieldRefs`). The value of the field is
//! one word, at a place that stays for as long as the VM runs, and the code reads and writes
//! it there, in one step that no other thread gets into. The field tells whether it is
//! `volatile`: every thread sees the accesses to such a field in one order
//! (`Code::read_from_the_heap`).
//!
//! A field that is not kept when the method is compiled goes by the handler, which
//! initializes its class at the moment the interpreter does.

use super::{Code, Written};
use crate::vm::execution_engine::opcode::*;
use crate::vm::heap::layout::Kind;
use crate::vm::jit::runtime::word_of_static;
use cranelift_codegen::ir::{types, InstBuilder};

/// Writes the machine code of the instruction `op` with the operands `operands`, for an
/// operand stack of `depth` slots, if it is one of this file whose field is kept. Returns
/// whether it is.
pub(super) fn translate(code: &mut Code<'_, '_>, op: u8, operands: &[u8], depth: usize) -> bool {
    if !matches!(op, GETSTATIC | PUTSTATIC) {
        return false;
    }
    let index = u16::from_be_bytes([operands[0], operands[1]]);
    let kept = code.refs.and_then(|refs| refs.fields().static_at(index));
    let Some(field) = kept else {
        return false;
    };
    let (kind, place, is_volatile) = (field.kind(), word_of_static(field), field.is_volatile());
    if op == GETSTATIC {
        let place = code.builder.ins().iconst(types::I64, place as i64);
        let word = code.read_from_the_heap(types::I64, place, is_volatile);
        let slot = code.of_the_stack(depth);
        match kind {
            Kind::Wide => code.put_long(slot, word),
            // what is no `long` and no `double` is the lower half of the word
            Kind::Reference => {
                let reference = code.builder.ins().ireduce(types::I32, word);
                code.put_reference(slot, reference);
            }
            Kind::Narrow => {
                let value = code.builder.ins().ireduce(types::I32, word);
                code.put_value(slot, value);
            }
        }
        return true;
    }
    let slots = match kind {
        Kind::Wide => 2,
        Kind::Narrow | Kind::Reference => 1,
    };
    let Some(below) = depth.checked_sub(slots) else {
        return false;
    };
    let slot = code.of_the_stack(below);
    let word = match kind {
        Kind::Wide => code.long_of(slot),
        Kind::Narrow | Kind::Reference => {
            let value = code.value_of(slot);
            code.builder.ins().uextend(types::I64, value)
        }
    };
    let place = code.builder.ins().iconst(types::I64, place as i64);
    code.write_to_the_heap(word, place, Written::to(kind, is_volatile));
    true
}

#[cfg(test)]
mod tests {
    use crate::vm::execution_engine::opcode::*;
    use crate::vm::jit::both_ways::BothWays;
    use crate::vm::method_area::field::FieldValue;
    use crate::vm::method_area::java_class::Refs;
    use crate::vm::stack::slot::Slot;
    use crate::vm::stack::stack_frame::StackFrame;
    use std::sync::Arc;

    /// The constants of the class of these tests that name a static field: an `int`, a
    /// reference and a `long` that the interpreter keeps, and one that it does not keep.
    const NUMBER: u8 = 1;
    const OTHER: u8 = 2;
    const WIDE: u8 = 3;
    const NOT_KEPT: u8 = 4;

    /// What the interpreter keeps of the class of these tests, and the three fields.
    fn of_the_tests() -> (&'static Refs, [Arc<FieldValue>; 3]) {
        let refs = Refs::for_a_test(8);
        let fields = [(NUMBER, "I"), (OTHER, "Ljava/lang/Object;"), (WIDE, "J")].map(
            |(index, descriptor)| {
                let field = Arc::new(FieldValue::new(descriptor.parse().unwrap()).unwrap());
                refs.fields().keep_static(u16::from(index), &field);
                field
            },
        );
        (refs, fields)
    }

    fn two(bits: i64) -> Vec<Slot> {
        vec![Slot::Value(bits as i32), Slot::Value((bits >> 32) as i32)]
    }

    #[test]
    fn should_read_a_static_field_of_each_kind_where_it_is() {
        let (refs, [number, other, wide]) = of_the_tests();
        let nothing = |_: &mut StackFrame| {};

        // an `int`: the lower half of its word, as a value, above a value that stays
        let code = [ICONST_5, GETSTATIC, 0, NUMBER, RETURN];
        let both_ways = BothWays::of_a_class(&code, Some(refs));
        let made = both_ways.made;
        let instructions = (
            made.in_machine_code,
            made.by_a_function,
            made.by_the_handler,
        );
        assert_eq!(instructions, (2, 0, 1));
        for value in [0, -1, i32::MIN, 0x1234_5678] {
            number.set_word(u64::from(value as u32));
            let (_, _, stack) = both_ways.run(nothing);
            assert_eq!(stack, [Slot::Value(5), Slot::Value(value)]);
        }

        // a reference, tagged as one: the number of an object, and null
        let both_ways = BothWays::of_a_class(&[GETSTATIC, 0, OTHER, RETURN], Some(refs));
        assert_eq!(both_ways.made.in_machine_code, 1);
        for reference in [0, 77, i32::MAX] {
            other.set_word(u64::from(reference as u32));
            let (_, _, stack) = both_ways.run(nothing);
            assert_eq!(stack, [Slot::Ref(reference)]);
        }

        // a `long`, in two slots
        let code = [ICONST_5, GETSTATIC, 0, WIDE, RETURN];
        let both_ways = BothWays::of_a_class(&code, Some(refs));
        assert_eq!(both_ways.made.in_machine_code, 2);
        for value in [0, -1, i64::MIN, 0x1234_5678_9abc_def0] {
            wide.set_word(value as u64);
            let (_, _, stack) = both_ways.run(nothing);
            assert_eq!(stack, [vec![Slot::Value(5)], two(value)].concat());
        }
    }

    #[test]
    fn should_write_a_static_field_of_each_kind_where_it_is() {
        let (refs, [number, other, wide]) = of_the_tests();

        // What the instructions of `code` leave in `field`, with the frame as `write` makes
        // it: written both ways, and then by the code alone over another value.
        let written = |code: &[u8], field: &FieldValue, write: &dyn Fn(&mut StackFrame)| {
            let both_ways = BothWays::of_a_class(code, Some(refs));
            assert_eq!(both_ways.made.by_the_handler, 1);
            // the operand is off the operand stack, and what was below it is there
            let (_, _, stack) = both_ways.run(write);
            assert_eq!(stack, [Slot::Value(5)]);
            let by_both = field.word();
            field.set_word(0x5555_5555_5555_5555);
            let (_, _, stack) = both_ways.run_the_code(write);
            assert_eq!(stack, [Slot::Value(5)]);
            assert_eq!(field.word(), by_both);
            by_both
        };

        let code = [ICONST_5, ILOAD_1, PUTSTATIC, 0, NUMBER, RETURN];
        for value in [0, -1, i32::MIN, 0x1234_5678] {
            let wrote = written(&code, &number, &|frame| frame.set_local(1, value));
            // the upper half of the word is zero, as the interpreter leaves it
            assert_eq!(wrote, u64::from(value as u32));
        }

        let code = [ICONST_5, ALOAD_1, PUTSTATIC, 0, OTHER, RETURN];
        for reference in [77, 0] {
            let wrote = written(&code, &other, &|frame| {
                frame.set_local(1, Slot::Ref(reference))
            });
            assert_eq!(wrote, u64::from(reference as u32));
        }

        let code = [ICONST_5, LLOAD_1, PUTSTATIC, 0, WIDE, RETURN];
        for value in [0, -1, i64::MIN, 0x1234_5678_9abc_def0] {
            let wrote = written(&code, &wide, &|frame| frame.set_local(1, value));
            assert_eq!(wrote, value as u64);
        }
    }

    #[test]
    fn should_leave_a_static_field_that_is_not_kept_to_the_handler() {
        let (refs, _) = of_the_tests();
        // the handler initializes the class of the field, and keeps the field from then on
        for code in [
            [GETSTATIC, 0, NOT_KEPT, RETURN, NOP, NOP],
            [ICONST_5, PUTSTATIC, 0, NOT_KEPT, RETURN, NOP],
        ] {
            let made = BothWays::of_a_class(&code, Some(refs)).made;
            let of_the_field = made.by_the_handler - 1;
            assert_eq!(of_the_field, 1, "{code:?}");
        }
        // and so does every static field of a class that nothing is kept of
        let made = BothWays::of(&[GETSTATIC, 0, NUMBER, RETURN]).made;
        assert_eq!((made.in_machine_code, made.by_the_handler), (0, 2));
    }
}
