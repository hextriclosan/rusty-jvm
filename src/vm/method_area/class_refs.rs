//! The classes the instructions of a class name, found once.
//!
//! `new`, `anewarray`, `multianewarray`, `checkcast` and `instanceof` name their class by an
//! index into the constant pool of the class they are in, where its name is. Reading the name
//! out copies it, and what the instruction wants is then found by it: the class by its name,
//! the layout of its instances, the type of an array by a name made of it, and for a cast the
//! name of the class of the object, which is compared with the names of the classes above that
//! one, each found by its name in turn. But the answer is the same every time the instruction
//! runs:
//!
//! - `new` makes an instance by the one layout the class has;
//! - `anewarray` and `multianewarray` make arrays of the one type there is of the name;
//! - `checkcast` and `instanceof` ask whether an object is one of the class, which the class
//!   of the object tells, and an instruction is run on objects of one class, or of a few,
//!   nearly every time.
//!
//! So what is read is kept here, by the index of the constant and with what was found for it,
//! for every later run of any instruction of the class that means it. No class is ever
//! unloaded and none comes by other classes above it, so what was found once is found for
//! good.

use crate::vm::error::{Error, Result};
use crate::vm::heap::by_class::ByClass;
use crate::vm::heap::java_instance::{ArrayType, ClassKey};
use crate::vm::heap::layout::Layout;
use once_cell::race::{OnceBox, OnceRef};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

/// What the constants of one class that name a class were found to mean. There is one of these
/// for each class whose code ran, and it lives as long as the VM does, as the class does.
#[derive(Debug)]
pub(crate) struct ClassRefs {
    /// For each constant of the class, which of `found` is its own; [`NO_CLASS`] for one that
    /// names no class.
    numbers: Box<[u16]>,
    /// What was read for each constant that names a class, once an instruction went by it.
    found: Box<[OnceBox<ClassRef>]>,
}

/// The number of a constant that names no class. A class has fewer constants than this, so no
/// constant that does name one comes to have it.
const NO_CLASS: u16 = u16::MAX;

impl ClassRefs {
    /// For a class with `constants` constants, of which those at `of_classes` name a class.
    pub(crate) fn new(constants: usize, of_classes: impl IntoIterator<Item = usize>) -> Self {
        let mut numbers = vec![NO_CLASS; constants].into_boxed_slice();
        let mut next = 0;
        for index in of_classes {
            if let Some(number) = numbers.get_mut(index).filter(|_| next < NO_CLASS) {
                *number = next;
                next += 1;
            }
        }
        Self {
            numbers,
            found: (0..next).map(|_| OnceBox::new()).collect(),
        }
    }

    /// The class the constant at `index` names: as it was kept, or else as `read` reads it,
    /// which is then kept. Two threads may read it at the same time, and both read the same;
    /// neither waits for the other.
    pub(crate) fn get_or_read(
        &self,
        index: u16,
        read: impl FnOnce() -> Result<ClassRef>,
    ) -> Result<&ClassRef> {
        let kept = self
            .numbers
            .get(usize::from(index))
            .and_then(|number| self.found.get(usize::from(*number)));
        match kept {
            Some(kept) => kept.get_or_try_init(|| read().map(Box::new)),
            // the constant names no class, and `read` says so
            None => Err(read().err().unwrap_or_else(|| {
                Error::new_constant_pool(&format!("The constant at index {index} names no class"))
            })),
        }
    }
}

impl ClassRefs {
    /// The class the constant at `index` names, if it was read and is kept: for whoever only
    /// goes by what was found, as the just-in-time compiler does.
    pub(crate) fn kept(&self, index: u16) -> Option<&ClassRef> {
        let number = self.numbers.get(usize::from(index))?;
        self.found.get(usize::from(*number))?.get()
    }
}

/// A constant that names a class, read out of the pool, and what was found for it so far.
#[derive(Debug)]
pub(crate) struct ClassRef {
    /// The class the constant names.
    name: Box<str>,
    /// What `new` makes an instance by, kept once the class is initialized: from then on there
    /// is nothing left to do before the instance is made.
    of_new: OnceLock<&'static Layout>,
    /// The type of the arrays whose elements are of the class, which `anewarray` makes.
    of_arrays: OnceRef<'static, ArrayType>,
    /// The class as a type of arrays, which it is where `multianewarray` names it.
    as_array: OnceRef<'static, ArrayType>,
    /// Whether an object is one of the class, as `checkcast` and `instanceof` ask, by the class
    /// of the object.
    of_objects: ByClass,
    /// The same for compiled code, once a method with such an instruction was compiled.
    for_compiled_code: OnceBox<Answers>,
}

/// How many places [`Answers`] has: a power of two.
pub(crate) const PLACES_OF_ANSWERS: usize = 32;

/// How many of the last bits of the address of what describes an object say nothing of its place in
/// [`Answers`]: the allocator gives addresses that are a multiple of sixteen.
pub(crate) const BITS_BELOW_A_PLACE: u32 = 4;

/// Whether an object is one of a class, by what describes the object: the address of its `Layout`,
/// or of its `ArrayType`, with one added if it is one of the class. The address tells the
/// place, by its last bits. Two classes with the same bits take the place from each other:
/// whoever finds another class there asks the VM. A place that was not written is zero, which is no
/// address.
#[derive(Debug, Default)]
pub(crate) struct Answers([AtomicU64; PLACES_OF_ANSWERS]);

impl Answers {
    /// Keeps `is` for the objects that `described_at` describes.
    fn keep(&self, described_at: usize, is: bool) {
        debug_assert_eq!(described_at & 1, 0);
        let place = (described_at >> BITS_BELOW_A_PLACE) % PLACES_OF_ANSWERS;
        self.0[place].store(described_at as u64 | u64::from(is), Ordering::Relaxed);
    }

    /// Where the places are, 64 bits each.
    pub(crate) fn places(&self) -> *const AtomicU64 {
        self.0.as_ptr()
    }
}

impl ClassRef {
    /// The constant that names the class `name`.
    pub(crate) fn new(name: String) -> Self {
        Self {
            name: name.into_boxed_str(),
            of_new: OnceLock::new(),
            of_arrays: OnceRef::new(),
            as_array: OnceRef::new(),
            of_objects: ByClass::new(),
            for_compiled_code: OnceBox::new(),
        }
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    /// What `new` makes an instance of the class by, if it was kept.
    pub(crate) fn of_new(&self) -> Option<&'static Layout> {
        self.of_new.get().copied()
    }

    /// Keeps `layout` as what `new` makes an instance of the class by. It is for the caller to
    /// see that the class is initialized by then, since nobody looks after this.
    pub(crate) fn keep_of_new(&self, layout: &'static Layout) {
        self.of_new.get_or_init(|| layout);
    }

    /// The type of the arrays whose elements are of the class: found by the name of the class
    /// the first time, and kept.
    pub(crate) fn of_arrays(&self) -> &'static ArrayType {
        self.of_arrays
            .get_or_init(|| ArrayType::of_class(&self.name))
    }

    /// The class as a type of arrays: found by its name the first time, and kept. `None` if
    /// the class is not one of arrays.
    pub(crate) fn as_array(&self) -> Option<&'static ArrayType> {
        self.name
            .starts_with('[')
            .then(|| self.as_array.get_or_init(|| ArrayType::of(&self.name)))
    }

    /// Whether an object of the class `of_object` is one of the class this constant names, if
    /// that was kept.
    pub(crate) fn is_instance(&self, of_object: ClassKey) -> Option<bool> {
        self.of_objects.get(of_object)
    }

    /// Keeps whether an object of the class `of_object` is one of the class this constant
    /// names.
    pub(crate) fn keep_is_instance(&self, of_object: ClassKey, is: bool) {
        self.of_objects.keep(of_object, is);
    }

    /// The answers for compiled code, which are there for as long as the constant is.
    pub(crate) fn answers(&self) -> &Answers {
        self.for_compiled_code.get_or_init(Box::default)
    }

    /// [`Self::is_instance`] for an object that `described_at` describes, with the answer kept for
    /// compiled code too.
    pub(crate) fn is_instance_for_compiled_code(
        &self,
        of_object: ClassKey,
        described_at: usize,
    ) -> Option<bool> {
        let is = self.is_instance(of_object)?;
        self.answers().keep(described_at, is);
        Some(is)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_keep_the_answers_for_compiled_code_by_what_describes_an_object() {
        let class = ClassRef::new("Shape".to_string());
        // addresses of three places, and one that shares the place of the first
        let step = 1 << BITS_BELOW_A_PLACE;
        let [one, other, unknown] = [1, 2, 3].map(|place| 0x7000 + place * step);
        let shares = one + PLACES_OF_ANSWERS * step;
        let key = ClassKey::Instance;
        class.keep_is_instance(key(1), true);
        class.keep_is_instance(key(2), false);
        class.keep_is_instance(key(4), false);
        let there = |described_at: usize| {
            let place = (described_at >> BITS_BELOW_A_PLACE) % PLACES_OF_ANSWERS;
            class.answers().0[place].load(Ordering::Relaxed)
        };
        assert_eq!(there(one), 0);

        let ask = |id, at| class.is_instance_for_compiled_code(key(id), at);
        assert_eq!(ask(1, one), Some(true));
        assert_eq!(ask(2, other), Some(false));
        assert_eq!(there(one), one as u64 + 1);
        assert_eq!(there(other), other as u64);
        // no answer is kept for this class, and none is written
        assert_eq!(ask(3, unknown), None);
        assert_eq!(there(unknown), 0);
        // the last to be asked has the place
        assert_eq!(ask(4, shares), Some(false));
        assert_eq!(there(one), shares as u64);
        assert_eq!(ask(1, one), Some(true));
        assert_eq!(there(one), one as u64 + 1);
    }
    use crate::vm::heap::layout::testing::layout;

    fn class_ref() -> ClassRef {
        ClassRef::new("Shape".to_string())
    }

    #[test]
    fn should_give_a_class_that_is_kept_only_once_it_was_read() {
        let refs = ClassRefs::new(4, [2]);
        assert!(refs.kept(2).is_none());
        refs.get_or_read(2, || Ok(ClassRef::new("Shape".to_string())))
            .unwrap();
        assert_eq!(refs.kept(2).unwrap().name(), "Shape");
        // a constant that names no class, and one that the class does not have
        assert!(refs.kept(1).is_none());
        assert!(refs.kept(9).is_none());
    }

    #[test]
    fn should_keep_what_was_read_for_a_constant() {
        let refs = ClassRefs::new(10, [3, 4, 9]);

        let read = refs.get_or_read(3, || Ok(class_ref())).unwrap();
        assert_eq!(read.name(), "Shape");
        // it is read once: the same is given the next time, and nothing is read for it
        let again = refs
            .get_or_read(3, || panic!("read a second time"))
            .unwrap();
        assert!(std::ptr::eq(read, again));
        // each constant has its own
        let other = refs
            .get_or_read(9, || Ok(ClassRef::new("Square".to_string())))
            .unwrap();
        assert_eq!(other.name(), "Square");
        assert_eq!(
            refs.get_or_read(3, || Ok(class_ref())).unwrap().name(),
            "Shape"
        );
    }

    #[test]
    fn should_keep_nothing_for_a_constant_that_could_not_be_read() {
        let refs = ClassRefs::new(10, [3]);

        let failed = refs.get_or_read(3, || Err(Error::new_constant_pool("no name")));
        assert!(failed.is_err());
        // and it is read again the next time
        assert_eq!(
            refs.get_or_read(3, || Ok(class_ref())).unwrap().name(),
            "Shape"
        );
    }

    #[test]
    fn should_refuse_a_constant_that_names_no_class() {
        let refs = ClassRefs::new(10, [3]);

        // one of another kind, and one the class does not have
        for index in [4, 10, u16::MAX] {
            let error = refs.get_or_read(index, || Ok(class_ref())).unwrap_err();
            assert!(
                error.to_string().contains("names no class"),
                "{index}: {error}"
            );
        }
        // what reading it fails by is what is told of it
        let error = refs
            .get_or_read(4, || Err(Error::new_constant_pool("a string, not a class")))
            .unwrap_err();
        assert!(
            error.to_string().contains("a string, not a class"),
            "{error}"
        );
    }

    #[test]
    fn should_keep_the_layout_new_makes_an_instance_by() {
        let kept = class_ref();
        assert!(kept.of_new().is_none());

        let of_shape = layout(1, 24, &[("Shape", &[("side", "I")])]);
        kept.keep_of_new(of_shape);
        assert!(std::ptr::eq(kept.of_new().unwrap(), of_shape));
        // what was kept first stays
        kept.keep_of_new(layout(2, 16, &[("Other", &[])]));
        assert!(std::ptr::eq(kept.of_new().unwrap(), of_shape));
    }

    #[test]
    fn should_keep_the_type_of_the_arrays_of_the_class() {
        // of a class, of an interface, and of a class that is one of arrays itself
        for (name, of_arrays) in [
            ("Shape", "[LShape;"),
            ("java/lang/Runnable", "[Ljava/lang/Runnable;"),
            ("[I", "[[I"),
            ("[[Ljava/lang/String;", "[[[Ljava/lang/String;"),
        ] {
            let kept = ClassRef::new(name.to_string());
            assert_eq!(kept.of_arrays().name(), of_arrays);
            // it is the one type there is of that name, each time it is asked for
            assert!(std::ptr::eq(kept.of_arrays(), ArrayType::of(of_arrays)));
            assert!(std::ptr::eq(kept.of_arrays(), kept.of_arrays()));
        }
    }

    #[test]
    fn should_keep_the_class_as_a_type_of_arrays_if_it_is_one() {
        for name in ["[I", "[[D", "[Ljava/lang/String;"] {
            let kept = ClassRef::new(name.to_string());
            let as_array = kept.as_array().unwrap();
            assert_eq!(as_array.name(), name);
            assert!(std::ptr::eq(as_array, ArrayType::of(name)));
            assert!(std::ptr::eq(as_array, kept.as_array().unwrap()));
            // and it is not the type of the arrays of it
            assert!(!std::ptr::eq(as_array, kept.of_arrays()));
        }
        // a class that is not one of arrays is no type of arrays
        assert!(class_ref().as_array().is_none());
        assert!(ClassRef::new("java/lang/Object".to_string())
            .as_array()
            .is_none());
    }

    #[test]
    fn should_keep_whether_an_object_is_one_of_the_class_by_the_class_of_the_object() {
        let kept = class_ref();
        let square = ClassKey::Instance(7);
        let text = ClassKey::Instance(8);
        assert_eq!(kept.is_instance(square), None);

        kept.keep_is_instance(square, true);
        assert_eq!(kept.is_instance(square), Some(true));
        assert_eq!(kept.is_instance(text), None);

        kept.keep_is_instance(text, false);
        assert_eq!(kept.is_instance(text), Some(false));
        assert_eq!(kept.is_instance(square), Some(true));
        // what was kept first stays
        kept.keep_is_instance(square, false);
        assert_eq!(kept.is_instance(square), Some(true));
    }

    #[test]
    fn should_keep_the_answer_for_more_classes_of_objects_than_it_has_at_hand() {
        let kept = class_ref();
        // more classes than are kept at hand, and an array among them
        let classes: Vec<ClassKey> = (0..5)
            .map(ClassKey::Instance)
            .chain([ClassKey::Array(0x1000)])
            .collect();

        for (number, class) in classes.iter().enumerate() {
            kept.keep_is_instance(*class, number % 2 == 0);
        }
        for (number, class) in classes.iter().enumerate() {
            assert_eq!(kept.is_instance(*class), Some(number % 2 == 0), "{class:?}");
        }
        // an instance and an array are told apart, whatever number they have
        assert_eq!(kept.is_instance(ClassKey::Array(0)), None);
        assert_eq!(kept.is_instance(ClassKey::Instance(0x1000)), None);
    }
}
