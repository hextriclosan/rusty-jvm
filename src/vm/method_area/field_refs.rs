//! The fields the instructions of a class mean, found once.
//!
//! `getfield` and `putfield` name their field by an index into the constant pool of their class,
//! where the name of a class, the name of a field and its type are. Finding the field by those
//! names takes the class, its layout and two lookups in it. But the answer is the same every time
//! the instruction runs: the field is in the same word of every instance the instruction can
//! come by, since a subclass adds its words after those of the classes above it and moves none
//! ([`Layout`](crate::vm::heap::layout::Layout)). So it is found the first time and kept here, by
//! the index of the constant, for every later run of any instruction of the class that means it.
//!
//! `getstatic` and `putstatic` name theirs the same way, and what they mean is one value, of
//! the class that declares the field or of one above it ([`FieldValue`]). That value is kept
//! here too, by the index of the constant.

use crate::vm::heap::layout::{Field, Kind};
use crate::vm::method_area::field::FieldValue;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

/// The fields found so far for the constants of one class. There is one of these for each class
/// whose code ran, and it lives as long as the VM does, as the class does.
#[derive(Debug)]
pub(crate) struct FieldRefs {
    /// How many constants the class has.
    constants: usize,
    /// How many of them name a field, which is how many static fields can be kept at most.
    fields: usize,
    /// What was found for each constant: zero for nothing yet, or else a field of an instance,
    /// [packed](pack), or the place of a static field in `statics`, [packed](pack_static). Made
    /// when the first field is found: many classes never read a field.
    found: OnceLock<Box<[AtomicU32]>>,
    /// The static fields that are kept, each where its constant says in `found`: a place for
    /// every constant that names a field, taken from the first on. Made when the first static
    /// field is kept.
    statics: OnceLock<Box<[OnceLock<Arc<FieldValue>>]>>,
    /// How many static fields are kept, and so where the next one goes: held by whoever keeps
    /// one, and by nobody who reads.
    kept: Mutex<usize>,
}

/// Marks a constant a field was found for. No field is all zeros without it.
const FOUND: u32 = 1 << 31;
/// Where the kind of the field is, above its word.
const KIND_SHIFT: u32 = 29;
/// Marks a field of an instance that is `volatile`.
const VOLATILE: u32 = 1 << 28;
/// The bits of the word of the field.
const WORD_BITS: u32 = VOLATILE - 1;
/// What a static field has where a field of an instance has its kind, above its place.
const STATIC: u32 = 3;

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

/// The field [`pack`] made `packed` of, `None` for a constant no field of an instance was found
/// for.
fn unpack(packed: u32) -> Option<Field> {
    if packed & FOUND == 0 {
        return None;
    }
    let kind = match (packed & !FOUND) >> KIND_SHIFT {
        0 => Kind::Narrow,
        1 => Kind::Reference,
        2 => Kind::Wide,
        _ => return None,
    };
    Some(Field {
        word: (packed & WORD_BITS) as usize,
        kind,
    })
}

/// The place of a static field in 32 bits, `None` if it is too far out to fit, which none is.
fn pack_static(place: usize) -> Option<u32> {
    let place = u32::try_from(place)
        .ok()
        .filter(|place| *place <= WORD_BITS)?;
    Some(FOUND | STATIC << KIND_SHIFT | place)
}

/// The place [`pack_static`] made `packed` of, `None` for a constant no static field is kept
/// for.
fn unpack_static(packed: u32) -> Option<usize> {
    (packed & FOUND != 0 && (packed & !FOUND) >> KIND_SHIFT == STATIC)
        .then_some((packed & WORD_BITS) as usize)
}

impl FieldRefs {
    /// For a class with `constants` constants, `fields` of which name a field.
    pub(crate) fn new(constants: usize, fields: usize) -> Self {
        Self {
            constants,
            fields,
            found: OnceLock::new(),
            statics: OnceLock::new(),
            kept: Mutex::new(0),
        }
    }

    /// What was found for each constant, with a place for every one of them.
    fn found(&self) -> &[AtomicU32] {
        self.found
            .get_or_init(|| (0..self.constants).map(|_| AtomicU32::new(0)).collect())
    }

    /// The static field that is kept for the constant at `index`, `None` if none is.
    pub(crate) fn static_at(&self, index: u16) -> Option<&FieldValue> {
        let found = self.found.get()?.get(usize::from(index))?;
        let place = unpack_static(found.load(Ordering::Relaxed))?;
        let kept = self.statics.get()?.get(place)?.get()?;
        Some(kept)
    }

    /// Keeps `field` as the static field the constant at `index` means. Two threads may come to
    /// keep it at the same time: it is kept once, and takes one place.
    pub(crate) fn keep_static(&self, index: u16, field: &Arc<FieldValue>) {
        let Some(found) = self.found().get(usize::from(index)) else {
            return;
        };
        let mut kept = self.kept.lock();
        if found.load(Ordering::Relaxed) != 0 {
            return;
        }
        let statics = self
            .statics
            .get_or_init(|| (0..self.fields).map(|_| OnceLock::new()).collect());
        let (Some(place), Some(packed)) = (statics.get(*kept), pack_static(*kept)) else {
            return;
        };
        place.get_or_init(|| Arc::clone(field));
        *kept += 1;
        // the field is in its place before the constant says where: whoever reads the place
        // out of the constant finds it there
        found.store(packed, Ordering::Relaxed);
    }

    /// The field that was found for the constant at `index`, `None` if none was yet.
    pub(crate) fn get(&self, index: u16) -> Option<Field> {
        let found = self.found.get()?.get(usize::from(index))?;
        unpack(found.load(Ordering::Relaxed))
    }

    /// Whether the field that was found for the constant at `index` is `volatile`. So is one that
    /// was not found, for whoever asks.
    #[cfg_attr(not(feature = "jit"), allow(dead_code))]
    pub(crate) fn is_volatile(&self, index: u16) -> bool {
        let found = self.found.get().and_then(|all| all.get(usize::from(index)));
        let found = found.map_or(0, |found| found.load(Ordering::Relaxed));
        unpack(found).is_none() || found & VOLATILE != 0
    }

    /// Keeps `field` as what the constant at `index` means, with whether it is `volatile`. Two
    /// threads may find it at the same time, and both find the same.
    pub(crate) fn note(&self, index: u16, field: Field, is_volatile: bool) {
        let Some(packed) = pack(field) else {
            return;
        };
        let packed = if is_volatile {
            packed | VOLATILE
        } else {
            packed
        };
        if let Some(found) = self.found().get(usize::from(index)) {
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
        let refs = FieldRefs::new(10, 3);
        assert_eq!(refs.get(3), None);
        assert!(refs.found.get().is_none(), "nothing is made for nothing");

        refs.note(3, field(2, Kind::Reference), false);
        refs.note(4, field(1, Kind::Narrow), false);
        refs.note(9, field(700, Kind::Wide), false);
        assert_eq!(refs.get(3), Some(field(2, Kind::Reference)));
        assert_eq!(refs.get(4), Some(field(1, Kind::Narrow)));
        assert_eq!(refs.get(9), Some(field(700, Kind::Wide)));
        // and nothing for the others
        assert_eq!(refs.get(0), None);
        assert_eq!(refs.get(5), None);
    }

    #[test]
    fn should_tell_which_field_is_volatile() {
        let refs = FieldRefs::new(4, 4);
        // what is not found is taken for one
        assert!(refs.is_volatile(0) && refs.is_volatile(9));
        refs.note(0, field(5, Kind::Wide), false);
        refs.note(1, field(5, Kind::Wide), true);
        assert!(!refs.is_volatile(0));
        assert!(refs.is_volatile(1));
        // and the field is the same
        assert_eq!(refs.get(0), refs.get(1));
        assert!(refs.is_volatile(2));
    }

    #[test]
    fn should_tell_the_first_field_of_a_class_from_no_field() {
        // word 1 is where the first field is, and a narrow one is all zeros but for its word
        let refs = FieldRefs::new(2, 2);
        refs.note(0, field(1, Kind::Narrow), false);
        assert_eq!(refs.get(0), Some(field(1, Kind::Narrow)));
        assert_eq!(refs.get(1), None);
    }

    #[test]
    fn should_keep_nothing_for_a_constant_the_class_has_not() {
        let refs = FieldRefs::new(4, 4);
        refs.note(4, field(1, Kind::Narrow), false);
        refs.note(u16::MAX, field(1, Kind::Narrow), false);
        assert_eq!(refs.get(4), None);
        assert_eq!(refs.get(u16::MAX), None);
        // nor of a class without constants
        let none = FieldRefs::new(0, 0);
        none.note(0, field(1, Kind::Narrow), false);
        assert_eq!(none.get(0), None);
    }

    fn static_value() -> Arc<FieldValue> {
        Arc::new(FieldValue::new("I".parse().unwrap()).unwrap())
    }

    fn is(kept: Option<&FieldValue>, value: &Arc<FieldValue>) -> bool {
        kept.is_some_and(|kept| std::ptr::eq(kept, Arc::as_ptr(value)))
    }

    #[test]
    fn should_keep_the_static_field_of_a_constant() {
        let refs = FieldRefs::new(10, 3);
        assert!(refs.static_at(3).is_none());
        assert!(refs.statics.get().is_none(), "nothing is made for nothing");

        let (first, second) = (static_value(), static_value());
        refs.keep_static(3, &first);
        refs.keep_static(9, &second);
        assert!(is(refs.static_at(3), &first));
        assert!(is(refs.static_at(9), &second));
        // and nothing for the others
        assert!(refs.static_at(0).is_none());
        assert!(refs.static_at(4).is_none());
        // what is kept is the value itself, and so what is set is read through it
        first.set_raw_value(vec![7]).unwrap();
        assert_eq!(refs.static_at(3).unwrap().word(), 7);
    }

    #[test]
    fn should_keep_one_static_field_for_two_constants_that_mean_it() {
        let refs = FieldRefs::new(10, 3);
        let value = static_value();
        refs.keep_static(3, &value);
        refs.keep_static(5, &value);
        assert!(is(refs.static_at(3), &value));
        assert!(is(refs.static_at(5), &value));
    }

    #[test]
    fn should_keep_a_static_field_once() {
        let refs = FieldRefs::new(10, 2);
        let (first, second) = (static_value(), static_value());
        refs.keep_static(3, &first);
        // again, as a thread that found it at the same time would: it takes no second place
        refs.keep_static(3, &first);
        refs.keep_static(3, &second);
        assert!(is(refs.static_at(3), &first));
        assert_eq!(*refs.kept.lock(), 1);
        // so the last place is there for another constant
        refs.keep_static(4, &second);
        assert!(is(refs.static_at(4), &second));
    }

    #[test]
    fn should_keep_no_more_static_fields_than_constants_name_a_field() {
        let refs = FieldRefs::new(10, 1);
        let (first, second) = (static_value(), static_value());
        refs.keep_static(3, &first);
        refs.keep_static(4, &second);
        assert!(is(refs.static_at(3), &first));
        assert!(refs.static_at(4).is_none());
        // nor any for a constant the class has not
        refs.keep_static(10, &second);
        refs.keep_static(u16::MAX, &second);
        assert!(refs.static_at(10).is_none());
        assert!(refs.static_at(u16::MAX).is_none());
        let none = FieldRefs::new(0, 0);
        none.keep_static(0, &first);
        assert!(none.static_at(0).is_none());
    }

    #[test]
    fn should_tell_a_static_field_from_a_field_of_an_instance() {
        let refs = FieldRefs::new(10, 4);
        let value = static_value();
        refs.note(1, field(0, Kind::Wide), false);
        refs.keep_static(2, &value);
        assert_eq!(refs.get(1), Some(field(0, Kind::Wide)));
        assert!(refs.static_at(1).is_none());
        assert_eq!(refs.get(2), None);
        assert!(is(refs.static_at(2), &value));
        // a constant that was found to mean a field of an instance stays that
        refs.keep_static(1, &value);
        assert_eq!(refs.get(1), Some(field(0, Kind::Wide)));
        assert!(refs.static_at(1).is_none());
    }

    #[test]
    fn should_keep_static_fields_for_threads_that_find_them_at_once() {
        let refs = Arc::new(FieldRefs::new(64, 16));
        let values: Arc<Vec<_>> = Arc::new((0..16).map(|_| static_value()).collect());
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let (refs, values) = (Arc::clone(&refs), Arc::clone(&values));
                std::thread::spawn(move || {
                    for (number, value) in values.iter().enumerate() {
                        refs.keep_static(number as u16 * 3, value);
                        assert!(is(refs.static_at(number as u16 * 3), value));
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(*refs.kept.lock(), 16);
        for (number, value) in values.iter().enumerate() {
            assert!(is(refs.static_at(number as u16 * 3), value));
        }
    }

    #[test]
    fn should_not_keep_a_field_whose_word_does_not_fit() {
        let refs = FieldRefs::new(4, 4);
        let last = WORD_BITS as usize;
        refs.note(1, field(last, Kind::Wide), false);
        assert_eq!(refs.get(1), Some(field(last, Kind::Wide)));
        refs.note(2, field(last + 1, Kind::Wide), false);
        assert_eq!(refs.get(2), None);
    }
}
