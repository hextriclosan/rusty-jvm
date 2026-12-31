//! Where the fields of the instances of a class are.
//!
//! An instance is a block of words of 64 bits: a header, then a word for every field, those of
//! `java.lang.Object` first and those of its own class last
//! ([`JavaInstance`](super::java_instance::JavaInstance)). The block says nothing of what is in
//! it. The [`Layout`] of the class does, once for all its instances: which class declares which
//! field, in which word it is, and what that word holds.
//!
//! A word holds an `int`, a `float`, a reference or anything smaller in its lower half, and a
//! `long` or a `double` in all of it. Every field takes a whole word whatever its type, so that
//! each can be read, written and compared and swapped as one atomic word, and is at a fixed
//! offset of eight times its place from the start of the block. See `docs/object_layout.md`.

use crate::vm::commons::tables::IndexMap;
use crate::vm::gc::Traced;
use crate::vm::heap::java_instance::ObjectKind;
use crate::vm::helper::{i64_to_vec, is_reference, vec_to_i64};
use jdescriptor::TypeDescriptor;
use std::sync::atomic::AtomicI32;
use std::sync::OnceLock;

/// The words of a block before its fields: the header.
pub(crate) const HEADER_WORDS: usize = 1;

/// How many bytes a word takes, which is what the offset of a field is a multiple of.
pub(crate) const WORD_BYTES: i64 = 8;

/// What the word of a field holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// An `int`, a `float`, or what is smaller, in the lower half of the word.
    Narrow,
    /// A reference, in the lower half of the word: null is zero.
    Reference,
    /// A `long` or a `double`, in all of the word.
    Wide,
}

impl Kind {
    pub(crate) fn of(descriptor: &TypeDescriptor) -> Self {
        match descriptor {
            TypeDescriptor::Long | TypeDescriptor::Double => Kind::Wide,
            descriptor if is_reference(descriptor) => Kind::Reference,
            _ => Kind::Narrow,
        }
    }
}

/// The chunks of 32 bits the rest of the VM takes the value of a field in: one, or the two of a
/// `long` or a `double`, the upper one first.
pub(crate) fn chunks(kind: Kind, word: u64) -> Vec<i32> {
    match kind {
        Kind::Narrow | Kind::Reference => vec![word as u32 as i32],
        Kind::Wide => i64_to_vec(word as i64),
    }
}

/// The word of a field that holds `chunks`. A value that does not come in as many chunks as the
/// field takes is taken for what it says all the same: the lower chunk of two for a field of
/// one, and one chunk as a number for a field of two.
pub(crate) fn to_word(kind: Kind, chunks: &[i32]) -> u64 {
    match kind {
        Kind::Narrow | Kind::Reference => chunks.last().copied().unwrap_or(0) as u32 as u64,
        Kind::Wide if chunks.is_empty() => 0,
        Kind::Wide => vec_to_i64(chunks) as u64,
    }
}

/// A field of an instance: where it is in the block, and what its word holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Field {
    /// Which word of the block, the header counted in.
    pub(crate) word: usize,
    pub(crate) kind: Kind,
}

/// Where the fields of the instances of one class are. A class has its fields for good, so there
/// is one of these for each class that was ever instantiated, and it lives as long as the VM.
///
/// It says first that what it describes is an instance, for `ObjectKind::of`.
#[derive(Debug)]
#[repr(C)]
pub(crate) struct Layout {
    kind: ObjectKind,
    /// The `Class` object of the class: zero until an instance was asked for it. A class has the
    /// same one for good, and the class holds it: this is a copy of its reference, and no root.
    mirror: AtomicI32,
    /// How many words a block has, the header counted in. It is read with the kind wherever
    /// the heap lends an instance, and so is next to it.
    words: usize,
    /// The id of the class.
    klass_id: usize,
    /// What an instance takes of the Java heap, in bytes (`object_size`): what `-Xmx` counts,
    /// which is not what the block takes.
    size: u64,
    /// The classes an instance has fields of, `java.lang.Object` first and its own class last,
    /// each with the fields it declares.
    classes: IndexMap<String, IndexMap<String, Field>>,
    /// The words that hold a reference.
    references: Box<[usize]>,
    /// What each word after the header holds.
    kinds: Box<[Kind]>,
    /// Whether the instances are finalized: a byte, one or zero.
    has_finalizer: bool,
    /// How the collector follows the references of the instances, once it met one.
    traced: OnceLock<Traced>,
}

impl Layout {
    /// Where a layout has its kind, a byte, and how many words a block of it has, from where
    /// the layout starts: for the code of the just-in-time compiler, which asks an object
    /// both before it reads a word of it.
    pub(crate) const KIND_AT: usize = std::mem::offset_of!(Layout, kind);
    pub(crate) const WORDS_AT: usize = std::mem::offset_of!(Layout, words);
    /// Where a layout has the `Class` object of its class, 32 bits, or zero: the code asks an
    /// object for it where the program calls `getClass`.
    pub(crate) const MIRROR_AT: usize = std::mem::offset_of!(Layout, mirror);
    /// Where a layout has the id of its class: the code asks an object for it at a call that
    /// goes by the class of the object.
    pub(crate) const CLASS_AT: usize = std::mem::offset_of!(Layout, klass_id);
    /// Where a layout has whether the instances are finalized: the code asks where it has the
    /// constructor of `Object` in itself.
    pub(crate) const HAS_FINALIZER_AT: usize = std::mem::offset_of!(Layout, has_finalizer);

    /// The layout of the class of the id `klass_id`, whose instances take `size` bytes of the
    /// Java heap. `classes` are the classes it has fields of, `java.lang.Object` first and
    /// itself last, each with the names and types of the fields it declares.
    pub(crate) fn new<'a>(
        klass_id: usize,
        size: u64,
        classes: impl IntoIterator<Item = (String, Vec<(String, &'a TypeDescriptor)>)>,
    ) -> Self {
        let mut words = HEADER_WORDS;
        let mut references = Vec::new();
        let mut kinds = Vec::new();
        let classes = classes
            .into_iter()
            .map(|(class_name, declared)| {
                let fields = declared
                    .into_iter()
                    .map(|(field_name, descriptor)| {
                        let field = Field {
                            word: words,
                            kind: Kind::of(descriptor),
                        };
                        if field.kind == Kind::Reference {
                            references.push(field.word);
                        }
                        kinds.push(field.kind);
                        words += 1;
                        (field_name, field)
                    })
                    .collect();
                (class_name, fields)
            })
            .collect();
        Self {
            kind: ObjectKind::Instance,
            mirror: AtomicI32::new(0),
            klass_id,
            size,
            classes,
            words,
            references: references.into(),
            kinds: kinds.into(),
            has_finalizer: false,
            traced: OnceLock::new(),
        }
    }

    /// The same, of a class whose instances are finalized if `has_finalizer` is set.
    pub(crate) fn with_finalizer(mut self, has_finalizer: bool) -> Self {
        self.has_finalizer = has_finalizer;
        self
    }

    /// Whether the instances are finalized.
    pub(crate) fn has_finalizer(&self) -> bool {
        self.has_finalizer
    }

    /// What the collector keeps for the class.
    pub(crate) fn traced(&self) -> &OnceLock<Traced> {
        &self.traced
    }

    /// Where the `Class` object of the class is kept.
    pub(crate) fn mirror(&self) -> &AtomicI32 {
        &self.mirror
    }

    pub(crate) fn klass_id(&self) -> usize {
        self.klass_id
    }

    /// What an instance takes of the Java heap, in bytes.
    pub(crate) fn size(&self) -> u64 {
        self.size
    }

    /// How many words a block has, the header counted in.
    pub(crate) fn words(&self) -> usize {
        self.words
    }

    /// The words that hold a reference, for the collector to follow.
    pub(crate) fn references(&self) -> &[usize] {
        &self.references
    }

    /// Whether the class is `class_name`, or a class below it.
    pub(crate) fn has_class(&self, class_name: &str) -> bool {
        self.classes.contains_key(class_name)
    }

    /// The name of the class that is `depth` classes below `java.lang.Object` on the way to
    /// the class of the instances: `Object` itself at zero. `None` if the class is not that
    /// far below `Object`.
    ///
    /// A class has the classes above it for good, each at its depth. So who knows how far
    /// below `Object` a class is, asks whether an instance is of it with one look here, and
    /// no name is hashed.
    pub(crate) fn class_at(&self, depth: usize) -> Option<&str> {
        self.classes.get_index(depth).map(|(name, _)| name.as_str())
    }

    /// The field `field_name` as code that names the class `class_name` means it: the one that
    /// class declares, or else the one the nearest class above it does. `None` if the instance
    /// has no such class or none of those classes has such a field.
    pub(crate) fn field(&self, class_name: &str, field_name: &str) -> Option<Field> {
        let named = self.classes.get_index_of(class_name)?;
        self.classes
            .values()
            .take(named + 1)
            .rev()
            .find_map(|fields| fields.get(field_name))
            .copied()
    }

    /// The field `field_name` that the class `class_name` declares itself, `None` if it declares
    /// none of that name or the instance has no such class.
    pub(crate) fn declared_field(&self, class_name: &str, field_name: &str) -> Option<Field> {
        self.classes.get(class_name)?.get(field_name).copied()
    }

    /// What the word `word` holds. `None` for the header and for a word past the last.
    pub(crate) fn kind_of_word(&self, word: usize) -> Option<Kind> {
        self.kinds.get(word.checked_sub(HEADER_WORDS)?).copied()
    }

    /// The class that declares the field in the word `word`, and the name of the field. `None`
    /// for the header and for a word past the last.
    pub(crate) fn field_at(&self, word: usize) -> Option<(&str, &str)> {
        let mut first = HEADER_WORDS;
        for (class_name, fields) in &self.classes {
            if let Some((field_name, _)) = fields.get_index(word.checked_sub(first)?) {
                return Some((class_name, field_name));
            }
            first += fields.len();
        }
        None
    }

    /// Every field with the class that declares it and its name, in the order of the words.
    pub(crate) fn fields(&self) -> impl Iterator<Item = (&str, &str, Field)> {
        self.classes.iter().flat_map(|(class_name, fields)| {
            fields
                .iter()
                .map(move |(field_name, field)| (class_name.as_str(), field_name.as_str(), *field))
        })
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// A layout that lives as long as the tests do, of a class of the id `klass_id` whose
    /// instances take `size` bytes. Each of `classes` comes with the names and the descriptors of
    /// the fields it declares.
    pub(crate) fn layout(
        klass_id: usize,
        size: u64,
        classes: &[(&str, &[(&str, &str)])],
    ) -> &'static Layout {
        let descriptors: Vec<Vec<TypeDescriptor>> = classes
            .iter()
            .map(|(_, fields)| {
                fields
                    .iter()
                    .map(|(_, descriptor)| descriptor.parse().unwrap())
                    .collect()
            })
            .collect();
        let classes =
            classes
                .iter()
                .zip(&descriptors)
                .map(|((class_name, fields), descriptors)| {
                    let fields = fields
                        .iter()
                        .zip(descriptors)
                        .map(|((field_name, _), descriptor)| (field_name.to_string(), descriptor))
                        .collect();
                    (class_name.to_string(), fields)
                });
        Box::leak(Box::new(Layout::new(klass_id, size, classes)))
    }
}

#[cfg(test)]
mod tests {
    use super::testing::layout;
    use super::*;

    #[test]
    fn should_say_first_that_it_describes_an_instance() {
        // what `ObjectKind::of` reads of an instance: the first byte of its layout
        assert_eq!(std::mem::offset_of!(Layout, kind), 0);
        assert_eq!(of_a_child().kind, ObjectKind::Instance);
        assert_eq!(layout(1, 16, &[]).kind, ObjectKind::Instance);
    }

    /// `Child` extends `Parent`, and both declare a `name`.
    fn of_a_child() -> &'static Layout {
        layout(
            7,
            40,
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
                ("Child", &[("name", "[B"), ("ratio", "D"), ("live", "Z")]),
            ],
        )
    }

    #[test]
    fn should_have_each_class_at_its_place_below_object() {
        let of_a_child = of_a_child();
        assert_eq!(of_a_child.class_at(0), Some("java/lang/Object"));
        assert_eq!(of_a_child.class_at(1), Some("Parent"));
        assert_eq!(of_a_child.class_at(2), Some("Child"));
        // the class is not further below `Object` than that
        assert_eq!(of_a_child.class_at(3), None);
        assert_eq!(of_a_child.class_at(usize::MAX), None);
        // what it has at a place is a class it is of
        assert!(of_a_child.has_class("Parent") && of_a_child.has_class("Child"));

        let of_object = layout(1, 16, &[("java/lang/Object", &[])]);
        assert_eq!(of_object.class_at(0), Some("java/lang/Object"));
        assert_eq!(of_object.class_at(1), None);
    }

    #[test]
    fn should_give_every_field_a_word_after_the_header() {
        let layout = of_a_child();
        assert_eq!(layout.klass_id(), 7);
        assert_eq!(layout.size(), 40);
        assert_eq!(layout.words(), 7);

        let words: Vec<(&str, &str, usize)> = layout
            .fields()
            .map(|(class, field, at)| (class, field, at.word))
            .collect();
        assert_eq!(
            words,
            vec![
                ("Parent", "count", 1),
                ("Parent", "name", 2),
                ("Parent", "stamp", 3),
                ("Child", "name", 4),
                ("Child", "ratio", 5),
                ("Child", "live", 6),
            ]
        );
    }

    #[test]
    fn should_tell_what_the_word_of_a_field_holds() {
        let layout = of_a_child();
        let kind = |class, field| layout.declared_field(class, field).unwrap().kind;
        assert_eq!(kind("Parent", "count"), Kind::Narrow);
        assert_eq!(kind("Child", "live"), Kind::Narrow);
        assert_eq!(kind("Parent", "name"), Kind::Reference);
        assert_eq!(kind("Child", "name"), Kind::Reference);
        assert_eq!(kind("Parent", "stamp"), Kind::Wide);
        assert_eq!(kind("Child", "ratio"), Kind::Wide);

        // the references, an array among them, are what the collector follows
        assert_eq!(layout.references(), &[2, 4]);
    }

    #[test]
    fn should_find_a_field_as_the_class_named_means_it() {
        let layout = of_a_child();
        let word = |class, field| layout.field(class, field).map(|field| field.word);
        // its own, which hides the one above
        assert_eq!(word("Child", "name"), Some(4));
        assert_eq!(word("Parent", "name"), Some(2));
        // one it inherits
        assert_eq!(word("Child", "count"), Some(1));
        // not one a class below it declares
        assert_eq!(word("Parent", "ratio"), None);
        assert_eq!(word("java/lang/Object", "count"), None);
        assert_eq!(word("Stranger", "count"), None);
        assert_eq!(word("Child", "missing"), None);
    }

    #[test]
    fn should_find_only_what_a_class_declares_itself() {
        let layout = of_a_child();
        let word = |class, field| layout.declared_field(class, field).map(|field| field.word);
        assert_eq!(word("Child", "name"), Some(4));
        assert_eq!(word("Child", "count"), None);
        assert_eq!(word("Stranger", "name"), None);

        assert!(layout.has_class("Parent"));
        assert!(layout.has_class("java/lang/Object"));
        assert!(!layout.has_class("Stranger"));
    }

    #[test]
    fn should_name_the_field_of_a_word() {
        let layout = of_a_child();
        assert_eq!(layout.field_at(0), None); // the header
        assert_eq!(layout.field_at(1), Some(("Parent", "count")));
        assert_eq!(layout.field_at(3), Some(("Parent", "stamp")));
        assert_eq!(layout.field_at(4), Some(("Child", "name")));
        assert_eq!(layout.field_at(6), Some(("Child", "live")));
        assert_eq!(layout.field_at(7), None);
    }

    #[test]
    fn should_have_only_a_header_for_a_class_without_fields() {
        let layout = layout(1, 16, &[("java/lang/Object", &[])]);
        assert_eq!(layout.words(), HEADER_WORDS);
        assert!(layout.references().is_empty());
        assert_eq!(layout.field_at(1), None);
        assert_eq!(layout.fields().count(), 0);
    }

    #[test]
    fn should_tell_what_a_word_holds_by_its_number() {
        let layout = of_a_child();
        assert_eq!(layout.kind_of_word(0), None); // the header
        for (_, name, field) in layout.fields() {
            assert_eq!(layout.kind_of_word(field.word), Some(field.kind), "{name}");
        }
        assert_eq!(layout.kind_of_word(layout.words()), None);
    }
}
