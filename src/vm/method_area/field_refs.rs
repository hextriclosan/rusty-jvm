//! The fields the instructions of a class mean, found once.
//!
//! `getfield` and `putfield` name their field by an index into the constant pool of their class,
//! where the name of a class, the name of a field and its type are. Finding the field by those
//! names takes the class, its layout and two lookups in it. But the answer is the same every time
//! the instruction runs: the field is in the same word of every instance the instruction can
//! come by, since a subclass adds its words after those of the classes above it and moves none
//! ([`Layout`](crate::vm::heap::layout::Layout)). So it is found the first time and kept here, by
//! the index of the constant, for every later run of any instruction of the class that means it.

use crate::vm::heap::layout::{Field, Kind};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;

/// The fields found so far for the constants of one class. There is one of these for each class
/// whose code ran, and it lives as long as the VM does, as the class does.
#[derive(Debug)]
pub(crate) struct FieldRefs {
    /// How many constants the class has.
    constants: usize,
    /// What was found for each constant: zero for nothing yet, or else a field, [packed](pack).
    /// Made when the first field is found: many classes never read a field of an instance.
    found: OnceLock<Box<[AtomicU32]>>,
}

/// Marks a constant a field was found for. No field is all zeros without it.
const FOUND: u32 = 1 << 31;
/// Where the kind of the field is, above its word.
const KIND_SHIFT: u32 = 29;
/// The bits of the word of the field.
const WORD_BITS: u32 = (1 << KIND_SHIFT) - 1;

/// A field in 32 bits, `None` if its word is too far out to fit, which no class's is.
fn pack(field: Field) -> Option<u32> {
    let word = u32::try_from(field.word)
        .ok()
        .filter(|word| *word <= WORD_BITS)?;
    let kind = match field.kind {
        Kind::Narrow => 0,
        Kind::Reference => 1,
        Kind::Wide => 2,
    };
    Some(FOUND | kind << KIND_SHIFT | word)
}

/// The field [`pack`] made `packed` of, `None` for a constant nothing was found for.
fn unpack(packed: u32) -> Option<Field> {
    if packed & FOUND == 0 {
        return None;
    }
    let kind = match (packed & !FOUND) >> KIND_SHIFT {
        0 => Kind::Narrow,
        1 => Kind::Reference,
        _ => Kind::Wide,
    };
    Some(Field {
        word: (packed & WORD_BITS) as usize,
        kind,
    })
}

impl FieldRefs {
    /// For a class with `constants` constants.
    pub(crate) fn new(constants: usize) -> Self {
        Self {
            constants,
            found: OnceLock::new(),
        }
    }

    /// The field that was found for the constant at `index`, `None` if none was yet.
    pub(crate) fn get(&self, index: u16) -> Option<Field> {
        let found = self.found.get()?.get(usize::from(index))?;
        unpack(found.load(Ordering::Relaxed))
    }

    /// Keeps `field` as what the constant at `index` means. Two threads may find it at the same
    /// time, and both find the same.
    pub(crate) fn note(&self, index: u16, field: Field) {
        let Some(packed) = pack(field) else {
            return;
        };
        let found = self
            .found
            .get_or_init(|| (0..self.constants).map(|_| AtomicU32::new(0)).collect());
        if let Some(found) = found.get(usize::from(index)) {
            found.store(packed, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(word: usize, kind: Kind) -> Field {
        Field { word, kind }
    }

    #[test]
    fn should_keep_what_was_found_for_a_constant() {
        let refs = FieldRefs::new(10);
        assert_eq!(refs.get(3), None);
        assert!(refs.found.get().is_none(), "nothing is made for nothing");

        refs.note(3, field(2, Kind::Reference));
        refs.note(4, field(1, Kind::Narrow));
        refs.note(9, field(700, Kind::Wide));
        assert_eq!(refs.get(3), Some(field(2, Kind::Reference)));
        assert_eq!(refs.get(4), Some(field(1, Kind::Narrow)));
        assert_eq!(refs.get(9), Some(field(700, Kind::Wide)));
        // and nothing for the others
        assert_eq!(refs.get(0), None);
        assert_eq!(refs.get(5), None);
    }

    #[test]
    fn should_tell_the_first_field_of_a_class_from_no_field() {
        // word 1 is where the first field is, and a narrow one is all zeros but for its word
        let refs = FieldRefs::new(2);
        refs.note(0, field(1, Kind::Narrow));
        assert_eq!(refs.get(0), Some(field(1, Kind::Narrow)));
        assert_eq!(refs.get(1), None);
    }

    #[test]
    fn should_keep_nothing_for_a_constant_the_class_has_not() {
        let refs = FieldRefs::new(4);
        refs.note(4, field(1, Kind::Narrow));
        refs.note(u16::MAX, field(1, Kind::Narrow));
        assert_eq!(refs.get(4), None);
        assert_eq!(refs.get(u16::MAX), None);
        // nor of a class without constants
        let none = FieldRefs::new(0);
        none.note(0, field(1, Kind::Narrow));
        assert_eq!(none.get(0), None);
    }

    #[test]
    fn should_not_keep_a_field_whose_word_does_not_fit() {
        let refs = FieldRefs::new(4);
        let last = WORD_BITS as usize;
        refs.note(1, field(last, Kind::Wide));
        assert_eq!(refs.get(1), Some(field(last, Kind::Wide)));
        refs.note(2, field(last + 1, Kind::Wide));
        assert_eq!(refs.get(2), None);
    }
}
