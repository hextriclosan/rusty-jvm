//! A yes or a no for each class of object, kept by the class.
//!
//! Whether an object is one of a class, and whether an array of a type takes an object, is
//! what the class of the object tells. To find it out, the names of the classes above that one
//! are compared, each class found by its name in turn. But the answer for a class is the same
//! every time: no class is ever unloaded and none comes by other classes above it. And who
//! asks, asks of objects of one class or of a few nearly every time. So an answer is kept
//! here once it was found, by the [`ClassKey`] of the object, which is at hand with the
//! object.

use crate::vm::commons::tables::HashMap;
use crate::vm::heap::java_instance::ClassKey;
use once_cell::race::OnceBox;
use parking_lot::RwLock;
use std::sync::OnceLock;

/// How many classes of objects have their answer at hand. Nearly every instruction is run on
/// objects of one class or of two; the classes after these are kept too, a lock and a hash
/// away.
const FIRST_CLASSES: usize = 2;

/// The answers to one question, for each class of object it was asked of.
#[derive(Debug)]
pub(crate) struct ByClass {
    /// For the first classes that were asked of, in the order they came.
    of_first_classes: [OnceLock<(ClassKey, bool)>; FIRST_CLASSES],
    /// The same for the classes that came after. Made for the first of them: few questions
    /// are asked of objects of so many classes.
    of_later_classes: OnceBox<RwLock<HashMap<ClassKey, bool>>>,
}

impl ByClass {
    /// With no answer yet.
    pub(crate) const fn new() -> Self {
        Self {
            of_first_classes: [const { OnceLock::new() }; FIRST_CLASSES],
            of_later_classes: OnceBox::new(),
        }
    }

    /// The answer for an object of the class `of_object`, if it was kept.
    #[cfg_attr(optimized, inline(always))]
    pub(crate) fn get(&self, of_object: ClassKey) -> Option<bool> {
        for kept in &self.of_first_classes {
            // they fill from the first on, and the later classes come after the last
            let (of, answer) = kept.get()?;
            if *of == of_object {
                return Some(*answer);
            }
        }
        self.of_later_classes.get()?.read().get(&of_object).copied()
    }

    /// Keeps `answer` for an object of the class `of_object`. The first answer for a class
    /// stays: each one after it is the same.
    pub(crate) fn keep(&self, of_object: ClassKey, answer: bool) {
        for kept in &self.of_first_classes {
            let (of, _) = kept.get_or_init(|| (of_object, answer));
            if *of == of_object {
                return;
            }
        }
        self.of_later_classes
            .get_or_init(Box::default)
            .write()
            .entry(of_object)
            .or_insert(answer);
    }
}

impl Default for ByClass {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class(number: usize) -> ClassKey {
        ClassKey::Instance(number)
    }

    #[test]
    fn should_keep_an_answer_for_each_class() {
        let answers = ByClass::new();
        assert_eq!(answers.get(class(1)), None);

        answers.keep(class(1), true);
        answers.keep(class(2), false);
        assert_eq!(answers.get(class(1)), Some(true));
        assert_eq!(answers.get(class(2)), Some(false));
        // nothing for a class that was not asked of
        assert_eq!(answers.get(class(3)), None);
    }

    #[test]
    fn should_keep_the_answers_of_more_classes_than_are_at_hand() {
        let answers = ByClass::new();
        for number in 0..40 {
            assert_eq!(answers.get(class(number)), None, "class {number}");
            answers.keep(class(number), number % 3 == 0);
        }
        for number in 0..40 {
            assert_eq!(
                answers.get(class(number)),
                Some(number % 3 == 0),
                "class {number}"
            );
        }
        assert_eq!(answers.get(class(40)), None);
    }

    #[test]
    fn should_keep_the_first_answer_for_a_class() {
        let answers = ByClass::new();
        answers.keep(class(1), true);
        answers.keep(class(1), false);
        assert_eq!(answers.get(class(1)), Some(true));

        // and among the later classes
        for number in 2..6 {
            answers.keep(class(number), false);
        }
        answers.keep(class(5), true);
        assert_eq!(answers.get(class(5)), Some(false));
    }

    #[test]
    fn should_tell_an_instance_from_an_array_of_the_same_number() {
        let answers = ByClass::new();
        answers.keep(ClassKey::Instance(7), true);
        assert_eq!(answers.get(ClassKey::Array(7)), None);
        answers.keep(ClassKey::Array(7), false);
        assert_eq!(answers.get(ClassKey::Instance(7)), Some(true));
        assert_eq!(answers.get(ClassKey::Array(7)), Some(false));
    }

    #[test]
    fn should_take_answers_from_threads_at_once() {
        let answers = ByClass::new();
        std::thread::scope(|scope| {
            for thread in 0..8 {
                let answers = &answers;
                scope.spawn(move || {
                    for number in 0..200 {
                        answers.keep(class(number), number % 2 == 0);
                        assert_eq!(
                            answers.get(class(number)),
                            Some(number % 2 == 0),
                            "class {number} in thread {thread}"
                        );
                    }
                });
            }
        });
        for number in 0..200 {
            assert_eq!(answers.get(class(number)), Some(number % 2 == 0));
        }
    }
}
