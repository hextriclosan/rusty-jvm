//! The unit of storage in a frame's locals array and operand stack.
//!
//! A JVM frame slot is 32 bits wide and the bytecode alone decides how those bits are read: the
//! same word is an `int`, the bit pattern of a `float`, half of a `long`, or a reference. The
//! interpreter recovers that from the opcode (`iload` vs `aload`), but nothing in the stored value
//! records it — and a garbage collector scanning a stopped thread has only the stored value to go
//! on. Reference `5` and the integer `5` are indistinguishable, so a collector would have to either
//! guess (retaining objects a program can no longer reach) or miss a live reference and free an
//! object still in use.
//!
//! [`Slot`] therefore records which of the two a slot holds. The interpreter sets it where the
//! opcode says so, and a root scan reads exactly the slots that are references and no others.

use std::fmt::{Debug, Display, Formatter};

/// One 32-bit frame slot, tagged with whether its bits are a heap reference.
///
/// Its layout is fixed, for code that the just-in-time compiler generates to read and write a
/// slot where it lies (`docs/jit.md` §4.6): a word of 32 bits for the tag, 0 for a value and 1
/// for a reference, and after it a word of 32 bits for the value.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(C, u32)]
pub(crate) enum Slot {
    /// Non-reference bits: an `int`, a `float`'s bit pattern, or half of a `long`/`double`.
    Value(i32) = Slot::TAG_OF_A_VALUE,
    /// A heap reference (`0` for `null`), and so a root for a collector.
    Ref(i32) = Slot::TAG_OF_A_REFERENCE,
}

impl Slot {
    /// How many bytes a slot takes: the layout that `#[repr(C, u32)]` gives it, as generated
    /// code goes by it.
    pub(crate) const BYTES: usize = 8;
    /// Where the tag of a slot is, from where the slot starts.
    pub(crate) const TAG_AT: usize = 0;
    /// Where the value of a slot is, from where the slot starts.
    pub(crate) const VALUE_AT: usize = 4;
    /// The tag of a slot whose bits are no reference.
    pub(crate) const TAG_OF_A_VALUE: u32 = 0;
    /// The tag of a slot that holds a reference.
    pub(crate) const TAG_OF_A_REFERENCE: u32 = 1;

    /// The raw 32 bits, whatever they mean.
    pub(crate) fn value(&self) -> i32 {
        match self {
            Slot::Value(value) | Slot::Ref(value) => *value,
        }
    }

    /// Whether this slot holds a heap reference.
    pub(crate) fn is_ref(&self) -> bool {
        matches!(self, Slot::Ref(_))
    }
}

/// Prints references as `#5` and everything else as the bare number, so the interpreter's trace
/// logs stay readable while making the tag visible.
impl Debug for Slot {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Slot::Value(value) => write!(f, "{value}"),
            Slot::Ref(reference) => write!(f, "#{reference}"),
        }
    }
}

impl Display for Slot {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        Debug::fmt(self, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_have_the_layout_that_generated_code_goes_by() {
        // the tag in the first word and the value in the second, whatever the slot holds
        assert_eq!(size_of::<Slot>(), Slot::BYTES);
        assert_eq!(align_of::<Slot>(), 4);
        assert_eq!((Slot::TAG_AT, Slot::VALUE_AT), (0, 4));
        assert_eq!((Slot::TAG_OF_A_VALUE, Slot::TAG_OF_A_REFERENCE), (0, 1));
        let words = |slot: Slot| -> [u32; 2] {
            // SAFETY: a slot is two words of 32 bits, both of them written, by its layout.
            unsafe { std::mem::transmute::<Slot, [u32; 2]>(slot) }
        };
        assert_eq!(words(Slot::Value(7)), [0, 7]);
        assert_eq!(words(Slot::Ref(7)), [1, 7]);
        assert_eq!(words(Slot::Value(-1)), [0, u32::MAX]);
        assert_eq!(words(Slot::Ref(i32::MIN)), [1, 1 << 31]);
        // and a slot of locals and operand stack is as its words are, one after the other
        let slots = [Slot::Ref(3), Slot::Value(4)];
        // SAFETY: as above, for two slots.
        let words = unsafe { std::mem::transmute::<[Slot; 2], [u32; 4]>(slots) };
        assert_eq!(words, [1, 3, 0, 4]);
    }

    #[test]
    fn should_tag_reference_slots_only() {
        assert!(!Slot::Value(5).is_ref());
        assert!(Slot::Ref(5).is_ref());
    }

    #[test]
    fn should_keep_value_regardless_of_tag() {
        assert_eq!(Slot::Value(-7).value(), -7);
        assert_eq!(Slot::Ref(-7).value(), -7);
    }

    #[test]
    fn should_distinguish_reference_from_equal_primitive() {
        assert_ne!(Slot::Value(5), Slot::Ref(5));
    }

    #[test]
    fn should_format_slots_marking_references() {
        assert_eq!(format!("{:?}", Slot::Value(5)), "5");
        assert_eq!(format!("{:?}", Slot::Ref(5)), "#5");
        assert_eq!(format!("{}", Slot::Value(5)), "5");
        assert_eq!(format!("{}", Slot::Ref(5)), "#5");
    }
}
