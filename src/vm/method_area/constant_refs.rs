//! The constants the instructions of a class load, found once.
//!
//! `ldc`, `ldc_w` and `ldc2_w` name what they load by an index into the constant pool of their
//! class: a number, a string, a class, a method type or a method handle. Finding it takes the
//! tables of the VM, by the name of the class and the index. But the answer is the same every
//! time the instruction runs: a number is its bits, and a string, a class, a method type or a
//! method handle is one object for as long as the VM runs. So what was loaded is kept here, by
//! the index of the constant, for every later run of any instruction of the class that loads
//! it.
//!
//! An object that is kept here is held for the collector by the [resolution manager], which
//! found it and keeps it for good. Nothing is kept here before it is kept there.
//!
//! [resolution manager]: crate::vm::execution_engine::ldc_resolution_manager::LdcResolutionManager

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

/// What an instruction loads for a constant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Loaded {
    /// An `int`, or the bits of a `float`: one chunk that is no reference.
    Value(i32),
    /// A string, a class, a method type or a method handle: a reference to the object.
    Reference(i32),
    /// A `long`, or the bits of a `double`: two chunks.
    Wide(i64),
}

/// What was loaded so far for the constants of one class. There is one of these for each class
/// whose code ran, and it lives as long as the VM does, as the class does.
#[derive(Debug)]
pub(crate) struct ConstantRefs {
    /// For each constant of the class, which of `loaded` is its place, with [`WIDE`] if it
    /// takes two; [`NO_PLACE`] for a constant that no instruction loads.
    places: Box<[u16]>,
    /// How many places the constants take together.
    count: usize,
    /// What was loaded for each constant that an instruction can load, [packed](pack): zero
    /// for nothing yet. A `long` and a `double` take two places: the second has their bits.
    /// Made when the first constant is kept: many classes load none.
    loaded: OnceLock<Box<[AtomicU64]>>,
}

/// The place of a constant that no instruction loads.
const NO_PLACE: u16 = u16::MAX;
/// What the place of a `long` and of a `double` has above its number: it takes two places.
const WIDE: u16 = 1 << 15;
/// The bits of the number of a place.
const NUMBER: u16 = WIDE - 1;

/// Where the kind of an entry is, above its 32 bits.
const KIND_SHIFT: u32 = 32;
/// An `int` or the bits of a `float`.
const VALUE: u64 = 1;
/// A reference.
const REFERENCE: u64 = 2;
/// A `long` or the bits of a `double`: they are in the next place.
const IN_THE_NEXT: u64 = 3;

/// An entry of the kind `kind` that has the 32 bits `bits`. No entry is zero.
fn pack(kind: u64, bits: u32) -> u64 {
    kind << KIND_SHIFT | u64::from(bits)
}

impl ConstantRefs {
    /// For a class with `constants` constants. `loads` are those that an instruction can load,
    /// each with whether it is a `long` or a `double`.
    pub(crate) fn new(constants: usize, loads: impl IntoIterator<Item = (usize, bool)>) -> Self {
        let mut places = vec![NO_PLACE; constants].into_boxed_slice();
        let mut next = 0;
        for (index, wide) in loads {
            let (takes, mark) = if wide { (2, WIDE) } else { (1, 0) };
            // a class with more constants to load than there are numbers keeps the first ones
            if let Some(place) = places.get_mut(index).filter(|_| next + takes <= NUMBER) {
                *place = next | mark;
                next += takes;
            }
        }
        Self {
            places,
            count: usize::from(next),
            loaded: OnceLock::new(),
        }
    }

    /// The number of the place of the constant at `index`, and whether it takes two. `None`
    /// for a constant that has no place.
    fn place(&self, index: u16) -> Option<(usize, bool)> {
        let place = *self.places.get(usize::from(index))?;
        (place != NO_PLACE).then_some((usize::from(place & NUMBER), place & WIDE != 0))
    }

    /// Whether what is loaded for the constant at `index` is kept here once it is found: an
    /// instruction of the class loads the constant, and it has a place.
    pub(crate) fn keeps(&self, index: u16) -> bool {
        self.place(index).is_some()
    }

    /// What was kept for the constant at `index`, `None` if nothing was yet.
    pub(crate) fn get(&self, index: u16) -> Option<Loaded> {
        let (number, wide) = self.place(index)?;
        let loaded = self.loaded.get()?;
        // The bits of a wide constant are in their place before its own place says so, and
        // that one is read first: whoever finds it finds the bits.
        let entry = loaded.get(number)?.load(Ordering::Acquire);
        match (entry >> KIND_SHIFT, wide) {
            (VALUE, false) => Some(Loaded::Value(entry as u32 as i32)),
            (REFERENCE, false) => Some(Loaded::Reference(entry as u32 as i32)),
            (IN_THE_NEXT, true) => {
                let bits = loaded.get(number + 1)?.load(Ordering::Acquire);
                Some(Loaded::Wide(bits as i64))
            }
            _ => None,
        }
    }

    /// Keeps `loaded` as what the constant at `index` loads, and returns what is kept for it
    /// from now on. Two threads may come to keep it at the same time: the first one keeps it,
    /// and both go on with what that one kept.
    ///
    /// What is not kept is returned as it came: for a constant that has no place, and for one
    /// that is not of the size of `loaded`.
    pub(crate) fn keep(&self, index: u16, loaded: Loaded) -> Loaded {
        let Some((number, wide)) = self.place(index) else {
            return loaded;
        };
        let places = self
            .loaded
            .get_or_init(|| (0..self.count).map(|_| AtomicU64::new(0)).collect());
        let (Some(place), next) = (places.get(number), places.get(number + 1)) else {
            return loaded;
        };
        let first = match (loaded, next) {
            (Loaded::Value(value), _) if !wide => pack(VALUE, value as u32),
            (Loaded::Reference(reference), _) if !wide => pack(REFERENCE, reference as u32),
            // The bits of a constant are the same whoever keeps them: they are set as they
            // are, and before the place of the constant says that they are there.
            (Loaded::Wide(bits), Some(next)) if wide => {
                next.store(bits as u64, Ordering::Release);
                pack(IN_THE_NEXT, 0)
            }
            _ => return loaded,
        };
        match place.compare_exchange(0, first, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => loaded,
            Err(_) => self.get(index).unwrap_or(loaded),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A class of `constants` constants, each of which an instruction can load: one chunk for
    /// those at an odd index, and two for those at an even one that is a multiple of four.
    fn refs(constants: usize) -> ConstantRefs {
        let loads = (0..constants).filter_map(|index| match index % 4 {
            0 => Some((index, true)),
            // the entry after a long is no constant (JVMS §4.4.5)
            1 => None,
            _ => Some((index, false)),
        });
        ConstantRefs::new(constants, loads)
    }

    #[test]
    fn should_keep_what_a_constant_loads() {
        let refs = refs(12);
        assert_eq!(refs.get(2), None);
        assert!(refs.loaded.get().is_none(), "nothing is made for nothing");

        assert_eq!(refs.keep(2, Loaded::Value(-7)), Loaded::Value(-7));
        assert_eq!(refs.keep(3, Loaded::Reference(41)), Loaded::Reference(41));
        assert_eq!(refs.keep(4, Loaded::Wide(-2)), Loaded::Wide(-2));
        assert_eq!(refs.get(2), Some(Loaded::Value(-7)));
        assert_eq!(refs.get(3), Some(Loaded::Reference(41)));
        assert_eq!(refs.get(4), Some(Loaded::Wide(-2)));
        // and nothing for the others
        assert_eq!(refs.get(0), None);
        assert_eq!(refs.get(6), None);
        assert_eq!(refs.get(8), None);
    }

    #[test]
    fn should_have_a_place_only_for_what_an_instruction_loads() {
        // of ten constants, two that are loaded: an int and a long
        let refs = ConstantRefs::new(10, [(3, false), (6, true)]);
        assert_eq!(refs.count, 3);
        assert_eq!(refs.keep(3, Loaded::Value(5)), Loaded::Value(5));
        assert_eq!(refs.keep(6, Loaded::Wide(1 << 40)), Loaded::Wide(1 << 40));
        assert_eq!(refs.get(3), Some(Loaded::Value(5)));
        assert_eq!(refs.get(6), Some(Loaded::Wide(1 << 40)));
        assert_eq!(refs.loaded.get().unwrap().len(), 3);

        // a name, a field or a method is not loaded: nothing is kept for it
        assert_eq!(refs.keep(4, Loaded::Value(9)), Loaded::Value(9));
        assert_eq!(refs.get(4), None);
        // nor for the entry after the long
        assert_eq!(refs.keep(7, Loaded::Value(9)), Loaded::Value(9));
        assert_eq!(refs.get(7), None);
    }

    #[test]
    fn should_tell_which_constants_it_keeps_once_they_are_loaded() {
        let refs = ConstantRefs::new(6, [(1, false), (3, true)]);
        // those that an instruction loads, before anything is loaded and after
        assert!(refs.keeps(1) && refs.keeps(3));
        refs.keep(1, Loaded::Value(5));
        assert!(refs.keeps(1));
        // and no other: the padding after a constant of two slots, a constant that no
        // instruction loads, and one that the class has not
        assert!(!refs.keeps(0) && !refs.keeps(2) && !refs.keeps(4) && !refs.keeps(5));
        assert!(!refs.keeps(6) && !refs.keeps(u16::MAX));
        assert!(!ConstantRefs::new(0, []).keeps(0));
    }

    #[test]
    fn should_tell_a_value_of_zero_and_a_null_from_nothing() {
        let refs = refs(8);
        refs.keep(2, Loaded::Value(0));
        refs.keep(3, Loaded::Reference(0));
        refs.keep(4, Loaded::Wide(0));
        assert_eq!(refs.get(2), Some(Loaded::Value(0)));
        assert_eq!(refs.get(3), Some(Loaded::Reference(0)));
        assert_eq!(refs.get(4), Some(Loaded::Wide(0)));
        assert_eq!(refs.get(6), None);
    }

    #[test]
    fn should_keep_every_bit_of_a_number() {
        let numbers = [
            Loaded::Value(i32::MIN),
            Loaded::Value(i32::MAX),
            Loaded::Value(f32::NAN.to_bits() as i32),
            Loaded::Value((-0.0_f32).to_bits() as i32),
        ];
        let refs = ConstantRefs::new(
            numbers.len(),
            (0..numbers.len()).map(|index| (index, false)),
        );
        for (index, number) in numbers.into_iter().enumerate() {
            refs.keep(index as u16, number);
            assert_eq!(refs.get(index as u16), Some(number));
        }

        let wide = [
            i64::MIN,
            i64::MAX,
            0x0123_4567_89ab_cdef,
            -1,
            1 << 32,
            u32::MAX as i64,
            f64::NAN.to_bits() as i64,
            (-0.0_f64).to_bits() as i64,
        ];
        // a long takes its own entry of the pool and the next
        let refs = ConstantRefs::new(
            2 * wide.len(),
            (0..wide.len()).map(|number| (2 * number, true)),
        );
        for (number, wide) in wide.into_iter().enumerate() {
            let index = 2 * number as u16;
            refs.keep(index, Loaded::Wide(wide));
            assert_eq!(refs.get(index), Some(Loaded::Wide(wide)), "{wide:#x}");
        }
    }

    #[test]
    fn should_not_keep_a_constant_as_one_of_another_size() {
        let refs = refs(8);
        // a long where an int is, and an int where a long is: not what the constant is
        assert_eq!(refs.keep(2, Loaded::Wide(7)), Loaded::Wide(7));
        assert_eq!(refs.keep(4, Loaded::Value(7)), Loaded::Value(7));
        assert_eq!(refs.keep(4, Loaded::Reference(7)), Loaded::Reference(7));
        assert_eq!(refs.get(2), None);
        assert_eq!(refs.get(4), None);
        // each is still kept as what it is
        assert_eq!(refs.keep(2, Loaded::Value(1)), Loaded::Value(1));
        assert_eq!(refs.keep(4, Loaded::Wide(2)), Loaded::Wide(2));
        assert_eq!(refs.get(2), Some(Loaded::Value(1)));
        assert_eq!(refs.get(4), Some(Loaded::Wide(2)));
        // and the int that comes after the long has its own place
        assert_eq!(refs.keep(6, Loaded::Value(3)), Loaded::Value(3));
        assert_eq!(refs.get(4), Some(Loaded::Wide(2)));
    }

    #[test]
    fn should_keep_what_was_kept_first() {
        let refs = refs(8);
        assert_eq!(refs.keep(3, Loaded::Reference(41)), Loaded::Reference(41));
        // a thread that found another object for the constant at the same time goes on with
        // the one that was kept
        assert_eq!(refs.keep(3, Loaded::Reference(42)), Loaded::Reference(41));
        assert_eq!(refs.get(3), Some(Loaded::Reference(41)));

        assert_eq!(refs.keep(2, Loaded::Value(5)), Loaded::Value(5));
        assert_eq!(refs.keep(2, Loaded::Value(6)), Loaded::Value(5));
        assert_eq!(refs.keep(4, Loaded::Wide(7)), Loaded::Wide(7));
        assert_eq!(refs.keep(4, Loaded::Wide(7)), Loaded::Wide(7));
    }

    #[test]
    fn should_keep_nothing_for_a_constant_the_class_has_not() {
        let refs = refs(4);
        assert_eq!(refs.keep(4, Loaded::Value(1)), Loaded::Value(1));
        assert_eq!(
            refs.keep(u16::MAX, Loaded::Reference(9)),
            Loaded::Reference(9)
        );
        assert_eq!(refs.get(4), None);
        assert_eq!(refs.get(u16::MAX), None);
        // nor of a class without constants
        let none = ConstantRefs::new(0, []);
        assert_eq!(none.keep(0, Loaded::Value(1)), Loaded::Value(1));
        assert_eq!(none.get(0), None);
        // nor for a constant that is said to be loaded and is not of the class
        let beyond = ConstantRefs::new(2, [(1, false), (5, true)]);
        assert_eq!(beyond.count, 1);
        assert_eq!(beyond.keep(5, Loaded::Wide(1)), Loaded::Wide(1));
        assert_eq!(beyond.get(5), None);
    }

    #[test]
    fn should_keep_the_first_constants_of_a_class_that_loads_more_than_there_are_places() {
        let constants = usize::from(u16::MAX);
        let refs = ConstantRefs::new(constants, (0..constants).map(|index| (index, false)));
        assert_eq!(refs.count, usize::from(NUMBER));

        let last = NUMBER - 1;
        assert_eq!(refs.keep(last, Loaded::Value(1)), Loaded::Value(1));
        assert_eq!(refs.get(last), Some(Loaded::Value(1)));
        // the constants after it are found at every load
        assert_eq!(refs.keep(last + 1, Loaded::Value(2)), Loaded::Value(2));
        assert_eq!(refs.get(last + 1), None);
        assert_eq!(refs.get(u16::MAX - 1), None);
    }

    #[test]
    fn should_keep_one_object_for_threads_that_find_it_at_once() {
        let refs = Arc::new(ConstantRefs::new(64, (0..32).map(|index| (index, false))));
        let threads: Vec<_> = (0..8)
            .map(|thread| {
                let refs = Arc::clone(&refs);
                std::thread::spawn(move || {
                    (0..32_u16)
                        .map(|index| refs.keep(index, Loaded::Reference(100 * thread + 1)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let went_on_with: Vec<Vec<Loaded>> = threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect();

        for index in 0..32_u16 {
            // every thread went on with what is kept
            let kept = refs.get(index).unwrap();
            for of_a_thread in &went_on_with {
                assert_eq!(of_a_thread[usize::from(index)], kept);
            }
        }
    }
}
