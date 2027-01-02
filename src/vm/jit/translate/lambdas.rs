//! Lambdas: an `invokedynamic` of which the interpreter knows what it gives
//! (`call_site_refs.rs`). Its handler is in `execution_engine/ops_reference_processor.rs`.
//!
//! - **A lambda that captures nothing** is a constant: the code has the reference in itself.
//! - **A lambda that captures something** is a new object with the arguments in its fields. The
//!   code calls the function of the VM that makes an instance and looks at no frame
//!   (`runtime::instance_if_there_is_room`), and writes the arguments to the words of the
//!   object by itself. No method handle and no constructor is called. If the heap has no room,
//!   the code leaves with the frame as it was before the instruction, and the interpreter
//!   collects the heap and makes the object.
//!
//! Every other `invokedynamic`, as the one of a string that is put together of parts, and one
//! that no instruction has run yet, goes by the handler.

use super::{Code, Written};
use crate::vm::execution_engine::opcode::*;
use crate::vm::heap::layout::Kind;
use crate::vm::jit::runtime::given_by_a_call_site;
use crate::vm::method_area::call_site_refs::{Captured, Given};
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, InstBuilder};

/// Writes the machine code of the instruction `op` at `pc` with the operands `operands`, for
/// an operand stack of `depth` slots, if it is an `invokedynamic` of a lambda that is linked.
/// Returns whether it is.
pub(super) fn translate(
    code: &mut Code<'_, '_>,
    op: u8,
    operands: &[u8],
    pc: usize,
    depth: usize,
) -> bool {
    if op != INVOKEDYNAMIC {
        return false;
    }
    let index = u16::from_be_bytes([operands[0], operands[1]]);
    let given = code.refs.and_then(|refs| given_by_a_call_site(refs, index));
    match given {
        Some(Given::Object(reference)) => {
            let top = code.of_the_stack(depth);
            code.put_the_reference(top, *reference);
            true
        }
        // with a collection at every poll, every instance is made where a collection can be
        Some(Given::Instance(captured)) if !code.collects_at_every_poll() => {
            code.lambda(captured, pc, depth)
        }
        _ => false,
    }
}

impl Code<'_, '_> {
    /// Writes an object of a lambda that captures what is on top of an operand stack of `depth`
    /// slots, for the instruction at `pc`. Returns whether the operand stack has so much.
    fn lambda(&mut self, captured: &'static Captured, pc: usize, depth: usize) -> bool {
        let Some(below) = depth.checked_sub(captured.chunks()) else {
            return false;
        };
        let words: Vec<_> = captured
            .fields()
            .iter()
            .map(|(first, field)| {
                let slot = self.of_the_stack(below + first);
                let word = match field.kind {
                    Kind::Wide => self.long_of(slot),
                    // the upper half of the word of such a field is zero
                    Kind::Narrow | Kind::Reference => {
                        let value = self.value_of(slot);
                        self.builder.ins().uextend(types::I64, value)
                    }
                };
                (field.word, word)
            })
            .collect();

        let made = self.instance_with_no_frame(captured.layout());
        let has_no_room = self.builder.ins().icmp_imm_s(IntCC::Equal, made, 0);
        self.leave_if(has_no_room, pc, depth);
        self.known.note_an_instance(made, captured.layout().words());
        for (word, value) in words {
            let at = self.word_of_an_instance(made, word, pc, depth);
            // no other thread has the object before a reference to it is written
            self.write_to_the_heap(value, at, Written::Number);
        }
        let slot = self.of_the_stack(below);
        self.put_reference(slot, made);
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::vm::execution_engine::opcode::*;
    use crate::vm::heap::heap::HEAP;
    use crate::vm::heap::layout::testing::layout;
    use crate::vm::heap::layout::{Field, Layout};
    use crate::vm::jit::both_ways::BothWays;
    use crate::vm::jit::translate::waits_for_what_is_not_found;
    use crate::vm::method_area::call_site_refs::{Captured, Given};
    use crate::vm::method_area::java_class::Refs;
    use crate::vm::stack::slot::Slot;
    use crate::vm::stack::stack_frame::StackFrame;
    use std::sync::Arc;

    const CLASS: &str = "Lambda";
    /// The call sites of the class of these tests: a lambda that captures nothing, one that
    /// captures an object, a `long` and an `int`, one that is no lambda, and one that no
    /// instruction has run yet.
    const OF_NOTHING: u8 = 1;
    const OF_THREE: u8 = 2;
    const NO_LAMBDA: u8 = 3;
    const NOT_LINKED: u8 = 4;

    fn of_three_fields() -> &'static Layout {
        let fields: &[(&str, &str)] = &[
            ("arg$1", "Ljava/lang/Object;"),
            ("arg$2", "J"),
            ("arg$3", "I"),
        ];
        layout(990_310, 40, &[(CLASS, fields)])
    }

    fn field(name: &str) -> Field {
        of_three_fields().declared_field(CLASS, name).unwrap()
    }

    fn of_the_tests() -> &'static Refs {
        let refs = Refs::for_a_test(8);
        let fields = vec![
            (0, field("arg$1")),
            (1, field("arg$2")),
            (3, field("arg$3")),
        ];
        let captured = Captured::new(of_three_fields(), 4, fields).unwrap();
        let sites = refs.call_sites();
        sites.keep(u16::from(OF_NOTHING), Given::Object(77));
        sites.keep(u16::from(OF_THREE), Given::Instance(Arc::new(captured)));
        sites.keep(u16::from(NO_LAMBDA), Given::ByTheHandle);
        refs
    }

    #[test]
    fn should_have_a_lambda_that_captures_nothing_as_a_constant() {
        let code = [ICONST_5, INVOKEDYNAMIC, 0, OF_NOTHING, 0, 0, RETURN];
        let both_ways = BothWays::of_a_class(&code, Some(of_the_tests()));
        let made = both_ways.made;
        assert_eq!((made.in_machine_code, made.by_the_handler), (2, 1));
        let (pc, _, stack) = both_ways.run_the_code(|_| {});
        assert_eq!((pc, stack), (6, vec![Slot::Value(5), Slot::Ref(77)]));
    }

    #[test]
    fn should_make_an_object_with_what_a_lambda_captures() {
        let code = [
            ICONST_5,
            ALOAD_0,
            LLOAD_1,
            ILOAD_3,
            INVOKEDYNAMIC,
            0,
            OF_THREE,
            0,
            0,
            RETURN,
        ];
        let both_ways = BothWays::of_a_class(&code, Some(of_the_tests()));
        assert_eq!(both_ways.made.by_the_handler, 1);

        let mut objects = Vec::new();
        for number in [0, -1, i32::MIN] {
            let wide = i64::from(number) << 20 | 7;
            let (pc, _, stack) = both_ways.run_the_code(|frame: &mut StackFrame| {
                frame.set_local(0, Slot::Ref(77));
                frame.set_local(1, wide);
                frame.set_local(3, number);
            });
            // the arguments are off the operand stack, and what was below them is there
            let [Slot::Value(5), Slot::Ref(object)] = stack[..] else {
                panic!("{stack:?}");
            };
            assert_eq!(pc, 9);
            let word = |name| {
                HEAP.get_object_field_word(object, field(name).word)
                    .unwrap()
            };
            assert_eq!(word("arg$1"), 77);
            assert_eq!(word("arg$2"), wide as u64);
            assert_eq!(word("arg$3"), u64::from(number as u32));
            objects.push(object);
        }
        // a new one each time
        assert!(objects[0] != objects[1] && objects[1] != objects[2]);
    }

    #[test]
    fn should_leave_every_other_call_site_to_the_handler() {
        let refs = of_the_tests();
        for site in [NO_LAMBDA, NOT_LINKED] {
            let code = [INVOKEDYNAMIC, 0, site, 0, 0, RETURN];
            let made = BothWays::of_a_class(&code, Some(refs)).made;
            assert_eq!(
                (made.in_machine_code, made.by_the_handler),
                (0, 2),
                "{site}"
            );
        }
        // one that is not linked has better code once it is
        let waits =
            |site| waits_for_what_is_not_found(Some(refs), INVOKEDYNAMIC, &[0, site, 0, 0]);
        assert!(waits(NOT_LINKED));
        assert!(!waits(NO_LAMBDA) && !waits(OF_NOTHING) && !waits(OF_THREE));
    }
}
