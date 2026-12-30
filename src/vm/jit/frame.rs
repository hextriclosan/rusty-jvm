//! What compiled code knows of a frame: where its slots are, and how a slot lies in memory
//! (`docs/jit.md` §4.6).
//!
//! A frame has its locals and its operand stack in one piece of memory, the locals first. A
//! slot is a word of 32 bits for the tag and a word of 32 bits for the value, as
//! `stack/slot.rs` fixes it. Compiled code gets where the first slot is, and knows at every
//! instruction how deep the operand stack is, so it reads and writes a slot at a place that
//! is known when the method is compiled.

use crate::vm::stack::slot::Slot;

/// The slots of a frame of a method, as its compiled code counts them: the locals from 0, and
/// the operand stack after them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Slots {
    /// How many locals a frame of the method has.
    locals: usize,
}

impl Slots {
    /// Of a frame with `locals` locals.
    pub(super) fn new(locals: usize) -> Self {
        Self { locals }
    }

    /// The slots of the `count` locals from the local `index` on, by the first of them.
    /// `None` if a frame of the method has no such locals: code that names one is not what a
    /// compiler of Java makes, and no machine code is made of it.
    pub(super) fn locals(self, index: usize, count: usize) -> Option<usize> {
        (index + count <= self.locals).then_some(index)
    }

    /// The slot of the operand stack that is `above_the_bottom` slots above its first one.
    pub(super) fn of_the_stack(self, above_the_bottom: usize) -> usize {
        self.locals + above_the_bottom
    }

    /// How many slots the slot `slot` is above the first one of the operand stack, if it is
    /// a slot of the operand stack, and no local.
    pub(super) fn above_the_bottom(self, slot: usize) -> Option<usize> {
        slot.checked_sub(self.locals)
    }
}

/// Where the tag of the slot `slot` is, in bytes from the first slot of the frame.
pub(super) fn tag_at(slot: usize) -> i32 {
    at(slot, Slot::TAG_AT)
}

/// Where the value of the slot `slot` is, in bytes from the first slot of the frame.
pub(super) fn value_at(slot: usize) -> i32 {
    at(slot, Slot::VALUE_AT)
}

/// Where the slot `slot` starts, in bytes from the first slot of the frame.
pub(super) fn slot_at(slot: usize) -> i32 {
    at(slot, 0)
}

/// How many bits the value of a slot is shifted to the left in the slot read whole, as one
/// number of 64 bits: by where the value is in the slot, and by the order of the bytes of
/// the machine. The word at the lower place is the low half on a little-endian machine, and
/// the high half on a big-endian one.
pub(super) fn value_in_whole() -> u32 {
    let from_the_low_end = match cfg!(target_endian = "big") {
        true => Slot::BYTES - Slot::VALUE_AT - 4,
        false => Slot::VALUE_AT,
    };
    from_the_low_end as u32 * 8
}

/// A frame has 65,535 locals and as many slots of operand stack at the most, so the place of
/// each of its slots is a small number.
fn at(slot: usize, inside: usize) -> i32 {
    i32::try_from(slot * Slot::BYTES + inside).expect("a frame has no slot that far")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_count_the_operand_stack_after_the_locals() {
        let slots = Slots::new(3);
        assert_eq!(slots.locals(0, 1), Some(0));
        assert_eq!(slots.locals(2, 1), Some(2));
        assert_eq!(slots.locals(1, 2), Some(1));
        // a frame has no local past its last one, alone or as the second half of a value
        assert_eq!(slots.locals(3, 1), None);
        assert_eq!(slots.locals(2, 2), None);
        assert_eq!(slots.locals(200, 1), None);
        assert_eq!(slots.of_the_stack(0), 3);
        assert_eq!(slots.of_the_stack(4), 7);
        // a method with no local has its operand stack first
        assert_eq!(Slots::new(0).of_the_stack(0), 0);
    }

    #[test]
    fn should_tell_where_the_value_is_in_a_slot_read_whole() {
        for slot in [
            Slot::Value(0x1234_5678),
            Slot::Ref(0x0abc_def1),
            Slot::Value(-1),
            Slot::Ref(0),
            Slot::Value(i32::MIN),
        ] {
            // the slot as the machine reads its eight bytes as one number
            // SAFETY: a slot is eight bytes, a tag of four and a value of four, and each
            // has every bit written.
            let whole = unsafe { std::mem::transmute::<Slot, u64>(slot) };
            let value = match slot {
                Slot::Value(value) | Slot::Ref(value) => value,
            };
            assert_eq!((whole >> value_in_whole()) as u32, value as u32, "{slot:?}");
        }
    }

    #[test]
    fn should_tell_which_slots_are_of_the_operand_stack() {
        let slots = Slots::new(3);
        assert_eq!(slots.above_the_bottom(0), None);
        assert_eq!(slots.above_the_bottom(2), None);
        assert_eq!(slots.above_the_bottom(3), Some(0));
        assert_eq!(slots.above_the_bottom(7), Some(4));
        assert_eq!(slots.above_the_bottom(slots.of_the_stack(5)), Some(5));
        assert_eq!(Slots::new(0).above_the_bottom(0), Some(0));
    }

    #[test]
    fn should_tell_where_the_words_of_a_slot_are() {
        assert_eq!((slot_at(0), tag_at(0), value_at(0)), (0, 0, 4));
        assert_eq!((slot_at(1), tag_at(1), value_at(1)), (8, 8, 12));
        assert_eq!((slot_at(7), tag_at(7), value_at(7)), (56, 56, 60));
        // the last slot that a frame can have
        assert_eq!(value_at(2 * 65_535 - 1), 1_048_556);
    }
}
