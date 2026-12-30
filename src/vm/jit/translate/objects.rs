//! Objects, by a function: `new` of a class whose layout the interpreter keeps. Its handler is
//! in `execution_engine/ops_reference_processor.rs`.
//!
//! The interpreter keeps the layout of a class with the constant that names the class, once
//! the class is initialized (`ClassRefs`): from then on there is nothing to do before the
//! instance is made. The code calls a function of the VM with that layout
//! (`runtime::new_instance`), which makes room on the heap, collecting it if it has to,
//! makes the instance and puts the reference to it on the operand stack.
//!
//! Where there is no room, the code leaves with the frame as it was before the instruction,
//! and the interpreter does the instruction, and throws the `OutOfMemoryError`. A class
//! that is not initialized when the method is compiled goes by the handler, which
//! initializes it at the moment the interpreter does.

use super::Code;
use crate::vm::execution_engine::opcode::*;
use crate::vm::jit::runtime::layout_of_new;

/// Writes the machine code of the instruction `op` at `pc` with the operands `operands`, for
/// an operand stack of `depth` slots, if it is one of this file whose class is kept. Returns
/// whether it is.
pub(super) fn translate(
    code: &mut Code<'_, '_>,
    op: u8,
    operands: &[u8],
    pc: usize,
    depth: usize,
) -> bool {
    if op != NEW {
        return false;
    }
    let index = u16::from_be_bytes([operands[0], operands[1]]);
    let Some(layout) = code.refs.and_then(|refs| layout_of_new(refs, index)) else {
        return false;
    };
    let left = code.instance(layout, pc, depth);
    code.leave_if(left, pc, depth);
    true
}

#[cfg(test)]
mod tests {
    use crate::vm::execution_engine::opcode::*;
    use crate::vm::heap::heap::HEAP;
    use crate::vm::heap::layout::testing::layout;
    use crate::vm::heap::layout::Layout;
    use crate::vm::jit::both_ways::BothWays;
    use crate::vm::method_area::class_refs::ClassRef;
    use crate::vm::method_area::java_class::Refs;
    use crate::vm::stack::slot::Slot;
    use crate::vm::stack::stack_frame::StackFrame;

    const CLASS: &str = "Point";
    /// The constants of the class of these tests that name a class: one that is initialized,
    /// with its layout kept, one that was read and is not initialized, and one that no
    /// instruction has read.
    const INITIALIZED: u8 = 1;
    const NOT_INITIALIZED: u8 = 2;
    const NOT_READ: u8 = 3;

    /// What the interpreter keeps of the class of these tests, and the layout of the class
    /// that is initialized.
    fn of_the_tests() -> (&'static Refs, &'static Layout) {
        let of_points = layout(
            990_200,
            32,
            &[(CLASS, &[("x", "I"), ("y", "J"), ("next", "LPoint;")])],
        );
        let refs = Refs::for_a_test(8);
        let read = |index: u8, name: &str| {
            let name = name.to_string();
            refs.classes()
                .get_or_read(u16::from(index), || Ok(ClassRef::new(name)))
                .unwrap()
        };
        read(INITIALIZED, CLASS).keep_of_new(of_points);
        read(NOT_INITIALIZED, "Other");
        (refs, of_points)
    }

    #[test]
    fn should_make_an_instance_by_the_function() {
        let (refs, of_points) = of_the_tests();
        let both_ways = BothWays::of_a_class(&[ICONST_5, NEW, 0, INITIALIZED, RETURN], Some(refs));
        let made = both_ways.made;
        let instructions = (
            made.in_machine_code,
            made.by_a_function,
            made.by_the_handler,
        );
        assert_eq!(instructions, (1, 1, 1));

        // Each run makes an instance of its own, so the two ways are not compared slot for
        // slot: the code puts a reference above the value that was there.
        let nothing = |_: &mut StackFrame| {};
        let references: Vec<i32> = (0..3)
            .map(|_| {
                let (pc, _, stack) = both_ways.run_the_code(nothing);
                let [Slot::Value(5), Slot::Ref(reference)] = stack[..] else {
                    panic!("{stack:?}");
                };
                assert_eq!(pc, 4);
                reference
            })
            .collect();
        assert!(references.iter().all(|reference| *reference != 0));
        assert!(references[0] != references[1] && references[1] != references[2]);
        // an instance of the class, with every field of it zero
        for reference in references {
            for name in ["x", "y", "next"] {
                let word = of_points.field(CLASS, name).unwrap().word;
                assert_eq!(HEAP.get_object_field_word(reference, word).unwrap(), 0);
            }
            // and no word more than the class has
            assert!(HEAP.get_object_field_word(reference, 4).is_err());
        }
    }

    #[test]
    fn should_leave_a_class_that_is_not_initialized_to_the_handler() {
        let (refs, _) = of_the_tests();
        // the handler initializes the class, and keeps its layout from then on
        for class in [NOT_INITIALIZED, NOT_READ] {
            let made = BothWays::of_a_class(&[NEW, 0, class, RETURN], Some(refs)).made;
            assert_eq!((made.by_a_function, made.by_the_handler), (0, 2), "{class}");
        }
        // and so does every `new` of a class that nothing is kept of
        let made = BothWays::of(&[NEW, 0, INITIALIZED, RETURN]).made;
        assert_eq!((made.by_a_function, made.by_the_handler), (0, 2));
    }
}
