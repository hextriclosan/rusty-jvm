//! Objects: `new` of a class whose layout the interpreter keeps, by a function, and `checkcast`
//! and `instanceof`. Their handlers are in
//! `execution_engine/ops_reference_processor.rs`.
//!
//! The interpreter keeps the layout of a class with the constant that names the class, once
//! the class is initialized (`ClassRefs`): from then on there is nothing to do before the
//! instance is made. The code calls a function of the VM with that layout
//! (`runtime::instance_if_there_is_room`), which makes the instance and returns the reference
//! to it, and looks at no frame. If the heap has no room, the code calls another one
//! (`runtime::new_instance`), with everything in the frame: it collects the heap first.
//!
//! Where there is no room then either, the code leaves with the frame as it was before the instruction,
//! and the interpreter does the instruction, and throws the `OutOfMemoryError`. A class
//! that is not initialized when the method is compiled goes by the handler, which
//! initializes it at the moment the interpreter does.
//!
//! Whether an object is one of a class is what the class of the object tells, and the
//! interpreter keeps each answer that it finds with the constant that names the class
//! (`ClassRef`). For `checkcast` and `instanceof` the code looks into a table of answers for
//! compiled code (`class_refs::Answers`), by the address of what describes the object, which is one
//! for each class. If the class of the object has no place there, the code asks a function of the VM
//! (`runtime::cast`), which looks the answer up by the class, writes it to the table, and looks at no
//! frame. Where no answer is kept yet, and where an object cannot be cast, the code leaves,
//! and the interpreter does the instruction: it finds the answer and keeps it, or throws the
//! `ClassCastException` with its message. An instruction whose constant no instruction
//! has read yet goes by the handler.

use super::plan::Returns;
use super::Code;
use crate::vm::execution_engine::opcode::*;
use crate::vm::heap::layout::Layout;
use crate::vm::jit::runtime::{class_of_a_cast, layout_of_new, IS_ONE, NOT_TOLD};
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, BlockArg, InstBuilder, Value};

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
    if !matches!(op, NEW | CHECKCAST | INSTANCEOF) {
        return false;
    }
    let index = u16::from_be_bytes([operands[0], operands[1]]);
    if op == NEW {
        let Some(layout) = code.refs.and_then(|refs| layout_of_new(refs, index)) else {
            return false;
        };
        code.new_instance(layout, pc, depth);
        return true;
    }
    let kept = code.refs.and_then(|refs| class_of_a_cast(refs, index));
    let (Some(class), Some(top)) = (kept, depth.checked_sub(1)) else {
        return false;
    };
    let top = code.of_the_stack(top);
    let reference = code.value_of(top);
    let is_one = code.is_one_of(reference, class, op == CHECKCAST, (pc, depth));
    // the interpreter finds an answer that is not kept, and throws for a cast that is wrong
    let fails = match op {
        CHECKCAST => code
            .builder
            .ins()
            .icmp_imm_s(IntCC::NotEqual, is_one, IS_ONE),
        _ => code
            .builder
            .ins()
            .icmp_imm_s(IntCC::Equal, is_one, NOT_TOLD),
    };
    code.leave_if(fails, pc, depth);
    if op == INSTANCEOF {
        let is_one = code.builder.ins().ireduce(types::I32, is_one);
        code.put_value(top, is_one);
    }
    true
}

impl Code<'_, '_> {
    /// Writes a call of the function that makes an instance with the layout `layout`, and looks at
    /// no frame. The reference that it returns is zero if the heap has no room.
    pub(super) fn instance_with_no_frame(&mut self, layout: &'static Layout) -> Value {
        let (signature, address) = self.of_new_with_no_frame;
        let function = self.builder.ins().iconst(types::I64, address as i64);
        let of_class = std::ptr::from_ref(layout) as i64;
        let of_class = self.builder.ins().iconst(types::I64, of_class);
        let nothing = self.builder.ins().iconst(types::I64, 0);
        let arguments = [self.context, of_class, nothing];
        let call = self
            .builder
            .ins()
            .call_indirect(signature, function, &arguments);
        let reference = self.builder.inst_results(call)[0];
        self.builder.ins().ireduce(types::I32, reference)
    }

    /// Whether the heap is collected at every poll (`-XX:+GCStressAtSafepoints`).
    pub(super) fn collects_at_every_poll(&self) -> bool {
        self.stress
    }

    /// Writes a `new` of the class with the layout `layout`, for the instruction at `pc`, which the
    /// method runs with an operand stack of `depth` slots.
    fn new_instance(&mut self, layout: &'static Layout, pc: usize, depth: usize) {
        let (held, known) = (self.held.clone(), self.known.clone());
        let done = self.builder.create_block();
        let made = self.builder.append_block_param(done, types::I32);
        // with a collection at every poll, every instance is made with the frame there
        if !self.stress {
            let reference = self.instance_with_no_frame(layout);
            let collects = self.builder.create_block();
            self.builder.set_cold_block(collects);
            let reference_is_there = [BlockArg::Value(reference)];
            self.builder
                .ins()
                .brif(reference, done, &reference_is_there, collects, &[]);
            self.builder.switch_to_block(collects);
        }

        let top = self.of_the_stack(depth);
        let makes = |code: &mut Self| {
            let left = code.instance(layout, pc, depth);
            code.leave_if(left, pc, depth);
        };
        match self.inside.is_some() {
            true => self.in_a_frame(Returns::Reference, depth, 0, makes),
            false => {
                makes(self);
                self.known.forget_the_slot(top);
            }
        }
        let reference = self.value_of(top);
        let reference = [BlockArg::Value(reference)];
        self.builder.ins().jump(done, &reference);

        self.builder.switch_to_block(done);
        (self.held, self.known) = (held, known);
        self.put_reference(top, made);
        self.known.note_an_instance(made, layout.words());
    }
}

#[cfg(test)]
mod tests {
    use crate::vm::execution_engine::opcode::*;
    use crate::vm::heap::heap::HEAP;
    use crate::vm::heap::java_instance::JavaInstance;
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

    /// A constant that names a class of which `checkcast` and `instanceof` know two answers:
    /// an object of [`CLASS`] is one of it, and an object of `Other` is none.
    const OF_CASTS: u8 = 4;

    /// What the interpreter keeps of the class of the code of the casts: the constant
    /// [`OF_CASTS`], with its two answers, and [`NOT_READ`]. Returns it with an object for
    /// which the answer is yes, one for which it is no, and one of a class that was never
    /// asked of.
    fn of_the_casts() -> (&'static Refs, [i32; 3]) {
        let refs = Refs::for_a_test(8);
        let class = refs
            .classes()
            .get_or_read(u16::from(OF_CASTS), || {
                Ok(ClassRef::new("Shape".to_string()))
            })
            .unwrap();
        let instance = |klass_id: usize| {
            let of_class = layout(klass_id, 16, &[("java/lang/Object", &[])]);
            HEAP.create_instance(JavaInstance::new(of_class))
        };
        let objects = [instance(990_210), instance(990_211), instance(990_212)];
        class.keep_is_instance(HEAP.class_key(objects[0]).unwrap(), true);
        class.keep_is_instance(HEAP.class_key(objects[1]).unwrap(), false);
        (refs, objects)
    }

    fn object(reference: i32) -> impl Fn(&mut StackFrame) {
        move |frame| frame.set_local(0, Slot::Ref(reference))
    }

    #[test]
    fn should_tell_whether_an_object_is_of_a_class_by_the_function() {
        let (refs, [of_the_class, of_another, never_asked_of]) = of_the_casts();
        let code = [ICONST_5, ALOAD_0, INSTANCEOF, 0, OF_CASTS, RETURN];
        let both_ways = BothWays::of_a_class(&code, Some(refs));
        let made = both_ways.made;
        let instructions = (
            made.in_machine_code,
            made.by_a_function,
            made.by_the_handler,
        );
        assert_eq!(instructions, (2, 1, 1));

        // one for an object of the class, zero for another object and for null: a number,
        // where the reference was, above a value that stays
        for (reference, answer) in [(of_the_class, 1), (of_another, 0), (0, 0)] {
            let (_, _, stack) = both_ways.run(object(reference));
            assert_eq!(stack, [Slot::Value(5), Slot::Value(answer)], "{reference}");
        }
        // No answer is kept for the class of this object: the code leaves at the
        // instruction, and the interpreter finds the answer.
        let (pc, _, stack) = both_ways.run_the_code(object(never_asked_of));
        assert_eq!(
            (pc, stack),
            (2, vec![Slot::Value(5), Slot::Ref(never_asked_of)])
        );
    }

    #[test]
    fn should_cast_an_object_of_the_class_and_null_by_the_function() {
        let (refs, [of_the_class, of_another, never_asked_of]) = of_the_casts();
        let code = [ICONST_5, ALOAD_0, CHECKCAST, 0, OF_CASTS, RETURN];
        let both_ways = BothWays::of_a_class(&code, Some(refs));
        assert_eq!(both_ways.made.by_a_function, 1);

        // the reference stays where it is, as a reference
        for reference in [of_the_class, 0] {
            let (_, _, stack) = both_ways.run(object(reference));
            assert_eq!(stack, [Slot::Value(5), Slot::Ref(reference)], "{reference}");
        }
        // An object that cannot be cast, and one of a class with no answer kept: the code
        // leaves at the instruction with the frame as it was, and the interpreter throws,
        // or finds the answer.
        for reference in [of_another, never_asked_of] {
            let (pc, _, stack) = both_ways.run_the_code(object(reference));
            assert_eq!((pc, stack), (2, vec![Slot::Value(5), Slot::Ref(reference)]));
        }
    }

    #[test]
    fn should_leave_a_cast_whose_constant_was_not_read_to_the_handler() {
        let (refs, _) = of_the_casts();
        // the handler reads the constant, and keeps the class with its first answer
        for op in [CHECKCAST, INSTANCEOF] {
            let made = BothWays::of_a_class(&[ALOAD_0, op, 0, NOT_READ, RETURN], Some(refs)).made;
            assert_eq!((made.by_a_function, made.by_the_handler), (0, 2), "{op}");
            let made = BothWays::of(&[ALOAD_0, op, 0, OF_CASTS, RETURN]).made;
            assert_eq!((made.by_a_function, made.by_the_handler), (0, 2), "{op}");
        }
    }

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
