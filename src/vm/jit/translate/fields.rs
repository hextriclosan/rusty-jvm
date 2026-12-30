//! The fields of an instance, by a function: `getfield` and `putfield` of a field that the
//! interpreter has found. Their handlers are in `execution_engine/ops_reference_processor.rs`.
//!
//! A handler reads its instruction, looks up what the interpreter found for its constant,
//! takes its operands off the frame and does the work. The code knows the first two when it
//! is made: the word of the field in an instance, and what that word holds. It calls a
//! function of the VM with them and with the place of the operands (`runtime::get_field`,
//! `runtime::put_field`), which does with them what the handler does.
//!
//! Where the function cannot, as for a null reference, the code leaves with the frame as it
//! was before the instruction, and the interpreter does the instruction, and throws. A field
//! that the interpreter has not found when the method is compiled goes by the handler, which
//! finds it.

use super::Code;
use crate::vm::execution_engine::opcode::*;
use crate::vm::heap::layout::Kind;

/// Writes the machine code of the instruction `op` at `pc` with the operands `operands`, for
/// an operand stack of `depth` slots, if it is one of this file whose field is found. Returns
/// whether it is.
pub(super) fn translate(
    code: &mut Code<'_, '_>,
    op: u8,
    operands: &[u8],
    pc: usize,
    depth: usize,
) -> bool {
    if !matches!(op, GETFIELD | PUTFIELD) {
        return false;
    }
    let index = u16::from_be_bytes([operands[0], operands[1]]);
    let found = code.refs.and_then(|refs| refs.fields().get(index));
    let Some(field) = found else {
        return false;
    };
    // the reference to the instance is on top for a read, and below the value for a write
    let from_the_top = match (op, field.kind) {
        (GETFIELD, _) => 1,
        (_, Kind::Wide) => 3,
        _ => 2,
    };
    let Some(below) = depth.checked_sub(from_the_top) else {
        return false;
    };
    let place = code.place_of(code.of_the_stack(below));
    let left = code.field(op == PUTFIELD, place, field);
    code.leave_if(left, pc, depth);
    true
}

#[cfg(test)]
mod tests {
    use crate::vm::execution_engine::opcode::*;
    use crate::vm::heap::heap::HEAP;
    use crate::vm::heap::java_instance::JavaInstance;
    use crate::vm::heap::layout::testing::layout;
    use crate::vm::heap::layout::{Field, Layout};
    use crate::vm::jit::both_ways::BothWays;
    use crate::vm::method_area::java_class::Refs;
    use crate::vm::stack::slot::Slot;
    use crate::vm::stack::stack_frame::StackFrame;

    const CLASS: &str = "Fields";
    /// The constants of the class of these tests that name a field: an `int`, a reference
    /// and a `long` that the interpreter has found, and one that it has not.
    const NUMBER: u8 = 1;
    const OTHER: u8 = 2;
    const WIDE: u8 = 3;
    const NOT_FOUND: u8 = 4;

    /// The layout of the instances of these tests, and what the interpreter has found for
    /// the constants of the class whose code reads and writes them.
    fn of_the_tests() -> (&'static Layout, &'static Refs) {
        let fields: &[(&str, &str)] = &[
            ("number", "I"),
            ("other", "Ljava/lang/Object;"),
            ("wide", "J"),
            ("late", "I"),
        ];
        let layout = layout(990_100, 40, &[(CLASS, fields)]);
        let refs = Refs::for_a_test(8);
        for (index, name) in [(NUMBER, "number"), (OTHER, "other"), (WIDE, "wide")] {
            let field = layout.field(CLASS, name).unwrap();
            refs.fields().note(u16::from(index), field);
        }
        (layout, refs)
    }

    fn field(layout: &Layout, name: &str) -> Field {
        layout.field(CLASS, name).unwrap()
    }

    fn instance(layout: &'static Layout) -> i32 {
        HEAP.create_instance(JavaInstance::new(layout))
    }

    fn word(reference: i32, field: Field) -> u64 {
        HEAP.get_object_field_word(reference, field.word).unwrap()
    }

    fn two(bits: i64) -> Vec<Slot> {
        vec![Slot::Value(bits as i32), Slot::Value((bits >> 32) as i32)]
    }

    #[test]
    fn should_read_a_field_of_each_kind_by_the_function() {
        let (layout, refs) = of_the_tests();
        let reference = instance(layout);
        let other = instance(layout);
        let object = |frame: &mut StackFrame| frame.set_local(0, Slot::Ref(reference));

        // an `int`: the lower half of its word, as a value
        let both_ways = BothWays::of_a_class(&[ALOAD_0, GETFIELD, 0, NUMBER, RETURN], Some(refs));
        let made = both_ways.made;
        let instructions = (
            made.in_machine_code,
            made.by_a_function,
            made.by_the_handler,
        );
        assert_eq!(instructions, (1, 1, 1));
        for number in [0, -1, i32::MIN, 0x1234_5678] {
            let bits = u64::from(number as u32);
            HEAP.set_object_field_word(reference, field(layout, "number").word, bits)
                .unwrap();
            let (_, _, stack) = both_ways.run(object);
            assert_eq!(stack, [Slot::Value(number)]);
        }

        // a reference, tagged as one, null as well
        let both_ways = BothWays::of_a_class(&[ALOAD_0, GETFIELD, 0, OTHER, RETURN], Some(refs));
        assert_eq!(both_ways.made.by_a_function, 1);
        for referred in [0, other] {
            let bits = u64::from(referred as u32);
            HEAP.set_object_field_word(reference, field(layout, "other").word, bits)
                .unwrap();
            let (_, _, stack) = both_ways.run(object);
            assert_eq!(stack, [Slot::Ref(referred)]);
        }

        // a `long`, in two slots, above a value that stays where it is
        let code = [ICONST_5, ALOAD_0, GETFIELD, 0, WIDE, RETURN];
        let both_ways = BothWays::of_a_class(&code, Some(refs));
        assert_eq!(both_ways.made.by_a_function, 1);
        for number in [0, -1, i64::MIN, 0x1234_5678_9abc_def0] {
            HEAP.set_object_field_word(reference, field(layout, "wide").word, number as u64)
                .unwrap();
            let (_, _, stack) = both_ways.run(object);
            assert_eq!(stack, [vec![Slot::Value(5)], two(number)].concat());
        }
    }

    #[test]
    fn should_write_a_field_of_each_kind_by_the_function() {
        let (layout, refs) = of_the_tests();
        let other = instance(layout);

        // What `write` writes to the field `name` of an instance, by the instructions of
        // `code`: both ways to one instance, and by the code alone to another.
        let written = |code: &[u8], name: &str, write: &dyn Fn(&mut StackFrame)| {
            let both_ways = BothWays::of_a_class(code, Some(refs));
            assert_eq!(both_ways.made.by_a_function, 1);
            let (by_both, by_the_code) = (instance(layout), instance(layout));
            let set_up = |reference: i32| {
                move |frame: &mut StackFrame| {
                    frame.set_local(0, Slot::Ref(reference));
                    write(frame);
                }
            };
            // the operands are off the operand stack, and what was below them is there
            let (_, _, stack) = both_ways.run(set_up(by_both));
            assert_eq!(stack, [Slot::Value(5)]);
            let (_, _, stack) = both_ways.run_the_code(set_up(by_the_code));
            assert_eq!(stack, [Slot::Value(5)]);
            let field = field(layout, name);
            assert_eq!(word(by_the_code, field), word(by_both, field));
            word(by_the_code, field)
        };

        let code = [ICONST_5, ALOAD_0, ILOAD_1, PUTFIELD, 0, NUMBER, RETURN];
        for number in [0, -1, i32::MIN, 0x1234_5678] {
            let wrote = written(&code, "number", &|frame| frame.set_local(1, number));
            assert_eq!(wrote, u64::from(number as u32));
        }

        let code = [ICONST_5, ALOAD_0, ALOAD_1, PUTFIELD, 0, OTHER, RETURN];
        for referred in [other, 0] {
            let wrote = written(&code, "other", &|frame| {
                frame.set_local(1, Slot::Ref(referred))
            });
            assert_eq!(wrote, u64::from(referred as u32));
        }

        let code = [ICONST_5, ALOAD_0, LLOAD_1, PUTFIELD, 0, WIDE, RETURN];
        for number in [0, -1, i64::MIN, 0x1234_5678_9abc_def0] {
            let wrote = written(&code, "wide", &|frame| frame.set_local(1, number));
            assert_eq!(wrote, number as u64);
        }
    }

    #[test]
    fn should_leave_at_the_instruction_for_a_null_reference() {
        let (_, refs) = of_the_tests();
        let null = |frame: &mut StackFrame| frame.set_local(0, Slot::Ref(0));

        // The code leaves with the frame as it was before the instruction: the interpreter
        // does the instruction then, and throws.
        let both_ways = BothWays::of_a_class(&[ALOAD_0, GETFIELD, 0, NUMBER, RETURN], Some(refs));
        let (pc, _, stack) = both_ways.run_the_code(null);
        assert_eq!((pc, stack), (1, vec![Slot::Ref(0)]));

        let code = [ALOAD_0, ICONST_5, PUTFIELD, 0, NUMBER, RETURN];
        let both_ways = BothWays::of_a_class(&code, Some(refs));
        let (pc, _, stack) = both_ways.run_the_code(null);
        assert_eq!((pc, stack), (2, vec![Slot::Ref(0), Slot::Value(5)]));

        // and so it does for a reference to what has no such word: an instance of another
        // class, which no code that javac made hands to the instruction
        let small = layout(990_101, 16, &[("java/lang/Object", &[])]);
        let of_another_class = instance(small);
        let code = [ALOAD_0, GETFIELD, 0, WIDE, RETURN];
        let both_ways = BothWays::of_a_class(&code, Some(refs));
        let (pc, _, stack) =
            both_ways.run_the_code(|frame| frame.set_local(0, Slot::Ref(of_another_class)));
        assert_eq!((pc, stack), (1, vec![Slot::Ref(of_another_class)]));
    }

    #[test]
    fn should_leave_a_field_that_is_not_found_yet_to_the_handler() {
        let (_, refs) = of_the_tests();
        // the handler finds the field when it runs, as it does for the interpreter
        for code in [
            [ALOAD_0, GETFIELD, 0, NOT_FOUND, RETURN, NOP, NOP],
            [ALOAD_0, ICONST_5, PUTFIELD, 0, NOT_FOUND, RETURN, NOP],
        ] {
            let made = BothWays::of_a_class(&code, Some(refs)).made;
            assert_eq!(made.by_a_function, 0, "{code:?}");
        }
        // and so does every field of a class that nothing is kept of
        let made = BothWays::of(&[ALOAD_0, GETFIELD, 0, NUMBER, RETURN]).made;
        assert_eq!((made.by_a_function, made.by_the_handler), (0, 2));
    }
}
