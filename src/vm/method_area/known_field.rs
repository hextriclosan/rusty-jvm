//! A field of a class of the JDK that the VM reads by itself, found once.
//!
//! The VM reads fields of objects of the JDK's own classes: the form of a method handle, the
//! method of a member name. By the names of the class and of the field, each read looks the
//! field up in the layout of the object, which is two lookups by a string. Where a field is in
//! an instance never changes, and is the same in an instance of a subclass, which adds its
//! words at the end and moves none ([object_layout.md] §2). So a [`KnownField`] finds its word
//! the first time it is read, and reads that word after.
//!
//! [object_layout.md]: ../../../docs/object_layout.md

use crate::vm::error::{Error, Result};
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::HeapValue;
use crate::vm::heap::layout::{Field, Layout};
use crate::vm::method_area::loaded_classes::CLASSES;
use once_cell::sync::OnceCell;

/// A field that the class `class` declares, by the name `name`, read off the instances of that
/// class and of its subclasses.
pub(crate) struct KnownField {
    class: &'static str,
    name: &'static str,
    /// Where the field is in an instance, once it was looked for.
    found: OnceCell<Field>,
}

impl KnownField {
    pub(crate) const fn new(class: &'static str, name: &'static str) -> Self {
        Self {
            class,
            name,
            found: OnceCell::new(),
        }
    }

    /// Where the field is in an instance: looked up in the layout of its class the first time.
    fn field(&self) -> Result<Field> {
        self.found_by(|| CLASSES.get(self.class)?.layout())
    }

    /// Where the field is in an instance, by the layout of its class. `layout` gives it, and
    /// is asked for it until the field is found, and not after that.
    fn found_by(&self, layout: impl FnOnce() -> Result<&'static Layout>) -> Result<Field> {
        let found = self.found.get_or_try_init(|| {
            let declared = layout()?.declared_field(self.class, self.name);
            declared.ok_or_else(|| {
                Error::new_execution(&format!(
                    "the class {} has no field {}",
                    self.class, self.name
                ))
            })
        });
        found.copied()
    }

    /// The word of the field in the instance `objectref` refers to, which is of the class of
    /// the field or of a subclass of it. That is for the caller to know: only a build that is
    /// not optimized looks whether it is so.
    fn word(&self, objectref: i32) -> Result<u64> {
        debug_assert!(
            HEAP.inspect(objectref, |object| match object {
                HeapValue::Object(instance) => instance.is_instance_of(self.class),
                HeapValue::Arr(_) => false,
            })
            .unwrap_or(true),
            "the object {objectref} is not of the class {}, whose field {} is read of it",
            self.class,
            self.name
        );
        HEAP.get_object_field_word(objectref, self.field()?.word)
    }

    /// What the field refers to in the instance `objectref` refers to: zero is null.
    pub(crate) fn reference(&self, objectref: i32) -> Result<i32> {
        self.word(objectref).map(narrow)
    }

    /// The `int` the field holds in the instance `objectref` refers to. A field of a smaller
    /// type gives its value as an `int`, and a field of `float` its bits.
    pub(crate) fn int(&self, objectref: i32) -> Result<i32> {
        self.word(objectref).map(narrow)
    }

    /// The `long` the field holds in the instance `objectref` refers to. A field of `double`
    /// gives its bits.
    pub(crate) fn long(&self, objectref: i32) -> Result<i64> {
        self.word(objectref).map(|word| word as i64)
    }

    /// Makes the field of the instance `objectref` refers to refer to `reference`: zero is
    /// null. As for a read, it is for the caller to know that the instance has the field.
    pub(crate) fn set_reference(&self, objectref: i32, reference: i32) -> Result<()> {
        HEAP.set_object_field_word(objectref, self.field()?.word, wide(reference))
    }

    /// Sets the field of the instance `objectref` refers to to the `int` `value`.
    pub(crate) fn set_int(&self, objectref: i32, value: i32) -> Result<()> {
        HEAP.set_object_field_word(objectref, self.field()?.word, wide(value))
    }
}

/// The word that holds an `int` or a reference: the reverse of [`narrow`].
fn wide(value: i32) -> u64 {
    u64::from(value as u32)
}

/// What a word holds of an `int` or of a reference: its lower half.
fn narrow(word: u64) -> i32 {
    word as u32 as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::heap::layout::testing::layout;
    use crate::vm::heap::layout::Kind;
    use std::cell::Cell;

    /// `Child` extends `Parent`, and both declare a `name`.
    fn of_a_child() -> &'static Layout {
        layout(
            7,
            56,
            &[
                ("java/lang/Object", &[]),
                (
                    "Parent",
                    &[
                        ("count", "I"),
                        ("name", "Ljava/lang/String;"),
                        ("stamp", "J"),
                    ],
                ),
                ("Child", &[("name", "[B"), ("ratio", "D")]),
            ],
        )
    }

    #[test]
    fn should_find_the_word_of_a_field_once() {
        let stamp = KnownField::new("Parent", "stamp");
        let asked = Cell::new(0);
        let its_layout = || {
            asked.set(asked.get() + 1);
            Ok(of_a_child())
        };

        let found = stamp.found_by(its_layout).unwrap();
        assert_eq!((found.word, found.kind), (3, Kind::Wide));
        // found, it is not looked for again: the layout is not asked for
        let again = stamp
            .found_by(|| Err(Error::new_execution("asked again")))
            .unwrap();
        assert_eq!(again, found);
        assert_eq!(stamp.found_by(its_layout).unwrap(), found);
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn should_find_the_field_its_class_declares() {
        // the one of the class named, not the one of that name a subclass declares or inherits
        let of_parent = KnownField::new("Parent", "name");
        let of_child = KnownField::new("Child", "name");

        let found = of_parent.found_by(|| Ok(of_a_child())).unwrap();
        assert_eq!((found.word, found.kind), (2, Kind::Reference));
        assert_eq!(of_child.found_by(|| Ok(of_a_child())).unwrap().word, 4);

        // a field is declared by one class: it is not found under the name of a subclass
        let inherited = KnownField::new("Child", "count");
        assert!(inherited.found_by(|| Ok(of_a_child())).is_err());
    }

    #[test]
    fn should_tell_which_field_a_class_has_not_and_look_for_it_again() {
        let ratio = KnownField::new("Child", "ratio");
        let of_object = layout(1, 16, &[("java/lang/Object", &[])]);

        let error = ratio.found_by(|| Ok(of_object)).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("the class Child has no field ratio"),
            "{error}"
        );
        let error = ratio
            .found_by(|| Err(Error::new_execution("no such class")))
            .unwrap_err();
        assert!(error.to_string().contains("no such class"), "{error}");

        // nothing was kept of a field that was not found
        assert_eq!(ratio.found_by(|| Ok(of_a_child())).unwrap().word, 5);
    }

    #[test]
    fn should_take_an_int_and_a_reference_from_the_lower_half_of_a_word() {
        assert_eq!(narrow(77), 77);
        assert_eq!(narrow(-5_i32 as u32 as u64), -5);
        assert_eq!(narrow(0xFFFF_FFFF_0000_0003), 3);
        assert_eq!(narrow(0), 0);
    }
}
