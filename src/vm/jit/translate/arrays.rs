//! The elements of an array and its length, in place: the eight array loads, the array
//! stores but `aastore`, and `arraylength`. Their handlers are in
//! `execution_engine/ops_load_processor.rs`, `ops_store_processor.rs` and
//! `ops_reference_processor.rs`.
//!
//! The code goes from the reference to the array by itself, the way the heap goes
//! (`Code::element_of_an_array`), and reads or writes the element where it is, in one step
//! that no other thread gets into:
//!
//! ```text
//!  the reference ─▶ its slot ─▶ the array ─▶ what describes it: an array, with
//!                                  │          elements of so many bytes
//!                                  ▼
//!                                its bytes, and the element at the index
//! ```
//!
//! An instruction tells the size of the element that it takes, and for an element of two
//! bytes its sign: `caload` takes one with none, `saload` one with a sign. The interpreter
//! goes by what the array says of both. Where the two agree, the code does what the
//! interpreter does. Where they do not, which no code that javac made has, and where the heap
//! would fail, as for a null reference or an index with no element, the code leaves with the
//! frame as it was before the instruction, and the interpreter does the instruction: it
//! throws the exception with its message.
//!
//! The length of an array is the bytes of its elements by the bytes of one.
//!
//! `aastore` calls a function of the VM, which asks the type of the array whether it takes an
//! object of the class. The type keeps the answers of the interpreter: where it has none for the
//! class yet, and where the answer is no, the code leaves as above.

use super::Code;
use crate::vm::execution_engine::opcode::*;
use crate::vm::heap::layout::Kind;
use crate::vm::jit::runtime::IS_STORED;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, InstBuilder, MemFlagsData};

/// Writes the machine code of the instruction `op` at `pc`, for an operand stack of `depth`
/// slots, if it is one of this file. Returns whether it is.
pub(super) fn translate(code: &mut Code<'_, '_>, op: u8, pc: usize, depth: usize) -> bool {
    if op == AASTORE {
        return store_a_reference(code, pc, depth);
    }
    // how far below the top the reference to the array is, how many bytes an element takes
    // that the instruction loads or stores, and what the element is on the operand stack
    let (from_the_top, bytes, kind, stores) = match op {
        IALOAD | FALOAD => (2, 4, Kind::Narrow, false),
        BALOAD => (2, 1, Kind::Narrow, false),
        CALOAD | SALOAD => (2, 2, Kind::Narrow, false),
        LALOAD | DALOAD => (2, 8, Kind::Wide, false),
        AALOAD => (2, 4, Kind::Reference, false),
        IASTORE | FASTORE => (3, 4, Kind::Narrow, true),
        BASTORE => (3, 1, Kind::Narrow, true),
        CASTORE | SASTORE => (3, 2, Kind::Narrow, true),
        LASTORE | DASTORE => (4, 8, Kind::Wide, true),
        ARRAYLENGTH => (1, 0, Kind::Narrow, false),
        _ => return false,
    };
    let Some(below) = depth.checked_sub(from_the_top) else {
        return false;
    };
    let slot = code.of_the_stack(below);
    let reference = code.value_of(slot);
    if op == ARRAYLENGTH {
        let length = code.length_of_an_array(reference, pc, depth);
        code.put_value(slot, length);
        return true;
    }
    let index = code.value_of(slot + 1);
    // An element of two bytes is read by what its array says of its sign. The code reads
    // it as the instruction says, where the two agree.
    let unsigned = match op {
        CALOAD => Some(true),
        SALOAD => Some(false),
        _ => None,
    };
    let element = code.element_of_an_array((reference, index), bytes, unsigned, pc, depth);
    // An element is read and written whole, in one step that no other thread gets into,
    // as the interpreter reads and writes it.
    let of = match bytes {
        1 => types::I8,
        2 => types::I16,
        4 => types::I32,
        _ => types::I64,
    };
    if stores {
        let value = match kind {
            Kind::Wide => code.long_of(slot + 2),
            _ => code.value_of(slot + 2),
        };
        // the array takes as many of the lowest bytes of the value as an element has
        let value = match bytes {
            1 | 2 => code.builder.ins().ireduce(of, value),
            _ => value,
        };
        code.builder
            .ins()
            .atomic_store(MemFlagsData::new(), value, element);
        return true;
    }
    let held = code
        .builder
        .ins()
        .atomic_load(of, MemFlagsData::new(), element);
    match (kind, bytes) {
        (Kind::Wide, _) => code.put_long(slot, held),
        (Kind::Reference, _) => code.put_reference(slot, held),
        // what is smaller than an `int` is widened: a `char` with no sign, the others with
        // theirs
        (_, 2) if op == CALOAD => {
            let value = code.builder.ins().uextend(types::I32, held);
            code.put_value(slot, value);
        }
        (_, 1 | 2) => {
            let value = code.builder.ins().sextend(types::I32, held);
            code.put_value(slot, value);
        }
        _ => code.put_value(slot, held),
    }
    true
}

/// Writes an `aastore` at `pc`, for an operand stack of `depth` slots. Returns whether it did.
fn store_a_reference(code: &mut Code<'_, '_>, pc: usize, depth: usize) -> bool {
    let Some(below) = depth.checked_sub(3) else {
        return false;
    };
    let array = code.of_the_stack(below);
    let operands = [array, array + 1, array + 2].map(|slot| {
        let value = code.value_of(slot);
        code.builder.ins().uextend(types::I64, value)
    });
    let (signature, address) = code.of_stores;
    let function = code.builder.ins().iconst(types::I64, address as i64);
    let call = code
        .builder
        .ins()
        .call_indirect(signature, function, &operands);
    code.calls_a_function = true;
    let stored = code.builder.inst_results(call)[0];
    let is_not = code
        .builder
        .ins()
        .icmp_imm_s(IntCC::NotEqual, stored, IS_STORED);
    code.leave_if(is_not, pc, depth);
    true
}

#[cfg(test)]
mod tests {
    use crate::vm::execution_engine::opcode::*;
    use crate::vm::heap::heap::HEAP;
    use crate::vm::heap::java_instance::{ArrayType, Element};
    use crate::vm::jit::both_ways::BothWays;
    use crate::vm::stack::slot::Slot;
    use crate::vm::stack::stack_frame::StackFrame;

    /// An array of the type `type_name` whose elements hold the lowest bytes of `words`.
    fn array_of(type_name: &str, words: &[u64]) -> i32 {
        let array = HEAP.create_array(type_name, words.len() as i32);
        for (index, word) in words.iter().enumerate() {
            HEAP.set_array_element(array, index as i32, *word)
                .unwrap()
                .unwrap();
        }
        array
    }

    fn element(array: i32, index: i32) -> Element {
        HEAP.get_array_element(array, index).unwrap().unwrap()
    }

    /// Sets the local 0 to the array `array` and the local 1 to the index `index`.
    fn at(array: i32, index: i32) -> impl Fn(&mut StackFrame) {
        move |frame| {
            frame.set_local(0, Slot::Ref(array));
            frame.set_local(1, index);
        }
    }

    #[test]
    fn should_load_an_element_of_each_type_in_place() {
        // The instruction, an array with an element at the index 1, and what the element is
        // on the operand stack, above a value that stays.
        let object = HEAP.create_array("[I", 0);
        let cases: [(u8, &str, u64, Vec<Slot>); 10] = [
            (IALOAD, "[I", 0x8000_0000, vec![Slot::Value(i32::MIN)]),
            (
                FALOAD,
                "[F",
                u64::from(1.5f32.to_bits()),
                vec![Slot::Value(1.5f32.to_bits() as i32)],
            ),
            // what is smaller than an `int` is widened by its type: with its sign, or with none
            (BALOAD, "[B", 0xff, vec![Slot::Value(-1)]),
            (BALOAD, "[Z", 1, vec![Slot::Value(1)]),
            (CALOAD, "[C", 0xffff, vec![Slot::Value(65_535)]),
            (SALOAD, "[S", 0xffff, vec![Slot::Value(-1)]),
            // two slots, the low half first
            (
                LALOAD,
                "[J",
                0x8000_0000_0000_0001,
                vec![Slot::Value(1), Slot::Value(i32::MIN)],
            ),
            (
                DALOAD,
                "[D",
                (-0.0f64).to_bits(),
                vec![Slot::Value(0), Slot::Value(i32::MIN)],
            ),
            // a reference, tagged as one, and null
            (
                AALOAD,
                "[Ljava/lang/Object;",
                object as u64,
                vec![Slot::Ref(object)],
            ),
            (AALOAD, "[Ljava/lang/Object;", 0, vec![Slot::Ref(0)]),
        ];
        for (op, type_name, word, expected) in cases {
            let both_ways = BothWays::of(&[ICONST_5, ALOAD_0, ILOAD_1, op, RETURN]);
            let made = both_ways.made;
            let instructions = (
                made.in_machine_code,
                made.by_a_function,
                made.by_the_handler,
            );
            // the load is machine code, and calls nothing: the return is by its handler
            assert_eq!(instructions, (4, 0, 1), "{op}");
            let array = array_of(type_name, &[0x55, word, 0x55]);
            let (_, _, stack) = both_ways.run(at(array, 1));
            assert_eq!(
                stack,
                [vec![Slot::Value(5)], expected].concat(),
                "{op} {type_name}"
            );
        }
    }

    #[test]
    fn should_store_an_element_of_each_type_in_place() {
        // The instruction, the load of its value from the local 2, the array, the value, and
        // what the element holds after it: an array takes as many bytes as its element has.
        let cases: [(u8, u8, &str, i64, Element); 8] = [
            (
                IASTORE,
                ILOAD_2,
                "[I",
                i64::from(i32::MIN),
                Element::Narrow(i32::MIN),
            ),
            (
                FASTORE,
                ILOAD_2,
                "[F",
                0x7fc0_0000,
                Element::Narrow(0x7fc0_0000),
            ),
            (BASTORE, ILOAD_2, "[B", 0x1ff, Element::Narrow(-1)),
            (BASTORE, ILOAD_2, "[Z", 1, Element::Narrow(1)),
            (CASTORE, ILOAD_2, "[C", 0x1_ffff, Element::Narrow(65_535)),
            (SASTORE, ILOAD_2, "[S", 0x1_8000, Element::Narrow(-32_768)),
            (
                LASTORE,
                LLOAD_2,
                "[J",
                i64::MIN + 1,
                Element::Wide(i64::MIN + 1),
            ),
            (DASTORE, LLOAD_2, "[D", -1, Element::Wide(-1)),
        ];
        for (op, load, type_name, value, expected) in cases {
            let both_ways = BothWays::of(&[ICONST_5, ALOAD_0, ILOAD_1, load, op, RETURN]);
            let made = both_ways.made;
            assert_eq!((made.in_machine_code, made.by_a_function), (5, 0), "{op}");
            let set_up = |array: i32| {
                move |frame: &mut StackFrame| {
                    at(array, 1)(frame);
                    match load {
                        LLOAD_2 => frame.set_local(2, value),
                        _ => frame.set_local(2, value as i32),
                    }
                }
            };
            // both ways into one array, and by the code alone into another
            let (by_both, by_the_code) =
                (array_of(type_name, &[0; 3]), array_of(type_name, &[0; 3]));
            let (_, _, stack) = both_ways.run(set_up(by_both));
            assert_eq!(stack, [Slot::Value(5)], "{op}");
            let (_, _, stack) = both_ways.run_the_code(set_up(by_the_code));
            assert_eq!(stack, [Slot::Value(5)], "{op}");
            for array in [by_both, by_the_code] {
                assert_eq!(element(array, 1), expected, "{op} {type_name}");
                // and the elements next to it are as they were
                assert_eq!(element(array, 0), element(array, 2), "{op} {type_name}");
            }
        }
    }

    #[test]
    fn should_tell_the_length_of_an_array_in_place() {
        let both_ways = BothWays::of(&[ICONST_5, ALOAD_0, ARRAYLENGTH, RETURN]);
        let made = both_ways.made;
        assert_eq!((made.in_machine_code, made.by_a_function), (3, 0));
        // of every size of element: the length is the bytes of the array by those of one
        for (type_name, length) in [
            ("[I", 0),
            ("[J", 3),
            ("[Ljava/lang/Object;", 17),
            ("[B", 5),
            ("[C", 1_000),
            ("[D", 1),
        ] {
            let array = HEAP.create_array(type_name, length);
            let (_, _, stack) = both_ways.run(at(array, 0));
            assert_eq!(stack, [Slot::Value(5), Slot::Value(length)], "{type_name}");
        }
    }

    #[test]
    fn should_leave_at_the_instruction_for_no_array_and_for_no_element() {
        let array = array_of("[I", &[1, 2, 3]);
        // The code leaves with the frame as it was before the instruction: the interpreter
        // does the instruction then, and throws.
        let load = BothWays::of(&[ALOAD_0, ILOAD_1, IALOAD, RETURN]);
        let store = BothWays::of(&[ALOAD_0, ILOAD_1, ICONST_5, IASTORE, RETURN]);
        // no array, and an index that is under the first element, the length, and far out
        for (reference, index) in [(0, 0), (array, -1), (array, 3), (array, i32::MAX)] {
            let operands = vec![Slot::Ref(reference), Slot::Value(index)];
            let (pc, _, stack) = load.run_the_code(at(reference, index));
            assert_eq!((pc, stack), (2, operands.clone()), "{reference} {index}");
            let (pc, _, stack) = store.run_the_code(at(reference, index));
            let with_the_value = [operands, vec![Slot::Value(5)]].concat();
            assert_eq!((pc, stack), (3, with_the_value), "{reference} {index}");
        }
        // nothing was stored
        assert_eq!(
            [0, 1, 2].map(|index| element(array, index)),
            [1, 2, 3].map(Element::Narrow)
        );

        let length = BothWays::of(&[ALOAD_0, ARRAYLENGTH, RETURN]);
        let (pc, _, stack) = length.run_the_code(at(0, 0));
        assert_eq!((pc, stack), (1, vec![Slot::Ref(0)]));

        // an element that is not what the instruction loads: no code that javac made has it
        let of_longs = array_of("[J", &[7]);
        let (pc, _, stack) = load.run_the_code(at(of_longs, 0));
        assert_eq!((pc, stack), (2, vec![Slot::Ref(of_longs), Slot::Value(0)]));
    }

    #[test]
    fn should_leave_at_the_instruction_for_an_array_of_other_elements_and_for_no_array() {
        // An instruction and an array whose elements are of another size, or, for an element
        // of two bytes, of another sign, than the instruction takes: the interpreter goes by
        // the array, and the code leaves to it with nothing loaded and nothing stored.
        let cases = [
            (BALOAD, "[I"),
            (IALOAD, "[B"),
            (IALOAD, "[J"),
            (LALOAD, "[I"),
            (SALOAD, "[C"),
            (CALOAD, "[S"),
            (CALOAD, "[B"),
        ];
        for (op, type_name) in cases {
            let array = array_of(type_name, &[1, 2, 3]);
            let load = BothWays::of(&[ALOAD_0, ILOAD_1, op, RETURN]);
            let (pc, _, stack) = load.run_the_code(at(array, 1));
            let operands = vec![Slot::Ref(array), Slot::Value(1)];
            assert_eq!((pc, stack), (2, operands), "{op} {type_name}");
        }
        let of_ints = array_of("[I", &[1, 2, 3]);
        let store = BothWays::of(&[ALOAD_0, ILOAD_1, ICONST_5, BASTORE, RETURN]);
        let (pc, _, _) = store.run_the_code(at(of_ints, 1));
        assert_eq!(pc, 3);
        assert_eq!(element(of_ints, 1), Element::Narrow(2));

        // What is no array: an instance, a reference that the heap has not given out, one
        // whose slot has no memory, and numbers that are no references.
        let instance = {
            use crate::vm::heap::java_instance::JavaInstance;
            use crate::vm::heap::layout::testing::layout;
            let of_a_class = layout(990_500, 16, &[("java/lang/Object", &[])]);
            HEAP.create_instance(JavaInstance::new(of_a_class))
        };
        let not_given_out = HEAP.next_reference() + 100_000;
        let load = BothWays::of(&[ALOAD_0, ILOAD_1, IALOAD, RETURN]);
        let length = BothWays::of(&[ALOAD_0, ARRAYLENGTH, RETURN]);
        for reference in [instance, not_given_out, i32::MAX - 7, -5, i32::MIN] {
            let (pc, _, stack) = load.run_the_code(at(reference, 0));
            let operands = vec![Slot::Ref(reference), Slot::Value(0)];
            assert_eq!((pc, stack), (2, operands), "{reference}");
            let (pc, _, stack) = length.run_the_code(at(reference, 0));
            assert_eq!((pc, stack), (1, vec![Slot::Ref(reference)]), "{reference}");
        }
    }

    #[test]
    fn should_store_a_reference_that_the_array_is_known_to_take() {
        let both_ways = BothWays::of(&[ICONST_5, ALOAD_0, ILOAD_1, ALOAD_2, AASTORE, RETURN]);
        let made = both_ways.made;
        let by_functions = (made.by_a_function, made.by_the_handler);
        assert_eq!((made.in_machine_code, by_functions), (4, (1, 1)));
        let value = HEAP.create_array("[I", 1);
        let storing = |array: i32, index: i32, value: i32| {
            move |frame: &mut StackFrame| {
                at(array, index)(frame);
                frame.set_local(2, Slot::Ref(value));
            }
        };

        // an `Object[]` takes everything, and every array takes null
        let (anything, rows) = (
            array_of("[Ljava/lang/Object;", &[0; 3]),
            array_of("[[I", &[7; 3]),
        );
        for (array, value) in [(anything, value), (rows, 0)] {
            let (pc, _, stack) = both_ways.run_the_code(storing(array, 1, value));
            assert_eq!((pc, stack), (5, vec![Slot::Value(5)]));
            assert_eq!(element(array, 1), Element::Narrow(value));
            assert_eq!(element(array, 0), element(array, 2));
        }

        // nothing is kept of the class of the value yet: the interpreter does the store
        let before_it = |array: i32, index: i32, value: i32| {
            let of_the_store = [Slot::Ref(array), Slot::Value(index), Slot::Ref(value)];
            let (pc, _, stack) = both_ways.run_the_code(storing(array, index, value));
            assert_eq!(pc, 4, "{array} {index} {value}");
            assert_eq!(stack, [&[Slot::Value(5)], &of_the_store[..]].concat());
        };
        before_it(rows, 0, value);
        let class = HEAP.class_key(value).unwrap();
        ArrayType::of("[[I").keep_takes(class, true);
        let (pc, ..) = both_ways.run_the_code(storing(rows, 0, value));
        assert_eq!((pc, element(rows, 0)), (5, Element::Narrow(value)));

        // no array, no such element, and an object that the array does not take
        ArrayType::of("[[J").keep_takes(class, false);
        let others = array_of("[[J", &[0; 3]);
        for (array, index) in [(0, 0), (anything, -1), (anything, 3), (others, 0)] {
            before_it(array, index, value);
        }
        assert_eq!(element(others, 0), Element::Narrow(0));
    }
}
