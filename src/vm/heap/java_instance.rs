//! What is on the heap: instances and arrays.
//!
//! An instance is a block of words of 64 bits, a header and then a word for every field
//! ([`JavaInstance`]). Which field is in which word is the business of the class, which has a
//! [`Layout`] for all its instances; the block has the values and nothing else. See
//! `docs/object_layout.md`.

use crate::vm::error::{Error, Result};
use crate::vm::heap::layout::{Field, Kind, Layout};
use crate::vm::heap::object_size;
use crate::vm::helper::{i64_to_vec, vec_to_i64};
use crate::vm::method_area::java_class::JavaClass;
use crate::vm::method_area::loaded_classes::CLASSES;
use dashmap::DashMap;
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

/// An instance of a class: its fields, a word each, behind a header.
///
/// ```text
///   word 0            word 1            word 2
/// ┌─────────────────┬─────────────────┬─────────────────┐
/// │ header          │ the first field │ the second      │ ...
/// └─────────────────┴─────────────────┴─────────────────┘
/// ```
///
/// - **The header** has the id of the class in its lower half. The upper half is for a class
///   mirror, an instance of `java.lang.Class`: one more than the id of the class it mirrors,
///   and zero for any other object.
/// - **A field** is in the word its class's [`Layout`] gives it: an `int`, a `float`, a
///   reference or anything smaller in the lower half, a `long` or a `double` in all of it.
///
/// The words are atomics. A field is read and written through a shared reference to the
/// instance, by any number of threads at once, as Java allows it of a field; and it is compared
/// and swapped as one word, whatever its type. Nothing here takes a lock.
///
/// Every read and write of a field is ordered as strictly as that of a `volatile` one has to be
/// (JLS §17.4.5). The interpreter does not tell the two kinds of field apart, and on the
/// machines this runs on the difference is an instruction it would not notice.
#[derive(Debug)]
pub(crate) struct JavaInstance {
    /// Of its class: where its fields are.
    layout: &'static Layout,
    words: Box<[AtomicU64]>,
}

/// How far the id of the mirrored class is shifted up in the header of a class mirror.
const MIRRORED_SHIFT: u32 = 32;

impl JavaInstance {
    /// A new instance of the class `layout` is of, every field of it zero, null or false.
    pub(crate) fn new(layout: &'static Layout) -> Self {
        let words: Box<[AtomicU64]> = (0..layout.words()).map(|_| AtomicU64::new(0)).collect();
        words[0].store(layout.klass_id() as u64, Ordering::Relaxed);
        Self { layout, words }
    }

    /// A new instance of `java.lang.Class`, whose layout `layout` is, that mirrors the class of
    /// the id `mirrored_klass_id`.
    pub(crate) fn new_mirror(layout: &'static Layout, mirrored_klass_id: usize) -> Self {
        let instance = Self::new(layout);
        let mirrored = (mirrored_klass_id as u64 + 1) << MIRRORED_SHIFT;
        instance.words[0].fetch_or(mirrored, Ordering::Relaxed);
        instance
    }

    /// The id of the class this is an instance of. A class mirror is an instance of
    /// `java.lang.Class`, whatever class it mirrors.
    pub(crate) fn klass_id(&self) -> usize {
        self.layout.klass_id()
    }

    /// For a class mirror, the id of the class it mirrors; `None` for any other object.
    pub(crate) fn mirrored_klass_id(&self) -> Option<usize> {
        let mirrored = self.words[0].load(Ordering::Relaxed) >> MIRRORED_SHIFT;
        mirrored.checked_sub(1).map(|id| id as usize)
    }

    pub fn klass(&self) -> Result<Arc<JavaClass>> {
        CLASSES.get_by_id(self.klass_id())
    }

    pub fn instance_name(&self) -> Result<String> {
        self.klass().map(|klass| klass.this_class_name().clone()) // fixme!!! cloning string
    }

    /// What the instance takes of the heap, in bytes ([`object_size`]).
    pub(crate) fn size(&self) -> u64 {
        self.layout.size()
    }

    /// Whether the instance is one of the class `class_name`, or of a class below it.
    pub(crate) fn is_instance_of(&self, class_name: &str) -> bool {
        self.layout.has_class(class_name)
    }

    /// The word of the field `field_name` that the class `class_name` declares itself; `None`
    /// if the instance has no such field.
    pub(crate) fn field_word(&self, class_name: &str, field_name: &str) -> Option<usize> {
        self.layout
            .declared_field(class_name, field_name)
            .map(|field| field.word)
    }

    /// The words that hold a reference, the same for every instance of the class.
    pub(crate) fn reference_words(&self) -> &'static [usize] {
        self.layout.references()
    }

    /// What the field of a reference type in the word `word` refers to, zero for none.
    pub(crate) fn reference_at(&self, word: usize) -> Result<i32> {
        self.words
            .get(word)
            .map(|word| word.load(Ordering::Relaxed) as u32 as i32)
            .ok_or_else(|| Error::new_execution("an instance lacks a field of its class"))
    }

    /// Adds to `found` what the fields in the words `words` refer to, null ones included as
    /// zero.
    pub(crate) fn references(&self, words: &[usize], found: &mut Vec<i32>) -> Result<()> {
        for &word in words {
            found.push(self.reference_at(word)?);
        }
        Ok(())
    }

    /// What the word `word` holds, for whoever knows which field is there and what kind it is
    /// of: an instruction that found its field once ([`FieldRefs`]). `None` if the instance has
    /// no such word.
    ///
    /// [`FieldRefs`]: crate::vm::method_area::field_refs::FieldRefs
    pub(crate) fn load(&self, word: usize) -> Option<u64> {
        Some(self.words.get(word)?.load(Ordering::SeqCst))
    }

    /// Sets the word `word` to `value`. `None` if the instance has no such word, or it is the
    /// header.
    pub(crate) fn store(&self, word: usize, value: u64) -> Option<()> {
        if word == 0 {
            return None;
        }
        self.words.get(word)?.store(value, Ordering::SeqCst);
        Some(())
    }

    /// The field `field_name_type` as code that names the class `class_name` means it
    /// ([`Layout::field`]), with its word.
    fn field(&self, class_name: &str, field_name_type: &str) -> Option<(Field, &AtomicU64)> {
        let field = self.layout.field(class_name, field_name_type)?;
        Some((field, self.words.get(field.word)?))
    }

    /// The value of a field: one chunk of 32 bits, or the two of a `long` or a `double`, the
    /// upper one first.
    pub fn get_field_value(&self, class_name: &str, field_name_type: &str) -> Result<Vec<i32>> {
        let (field, word) = self.field(class_name, field_name_type).ok_or_else(|| {
            Error::new_execution(&format!(
                "error getting instance field value {class_name}.{field_name_type}"
            ))
        })?;
        Ok(chunks(field.kind, word.load(Ordering::SeqCst)))
    }

    /// Sets a field to `value`, which is the chunks [`get_field_value`](Self::get_field_value)
    /// gives.
    pub fn set_field_value(
        &self,
        class_name: &str,
        field_name_type: &str,
        value: Vec<i32>,
    ) -> Result<()> {
        let (field, word) = self.field(class_name, field_name_type).ok_or_else(|| {
            Error::new_execution(&format!(
                "error setting value for instance field {class_name}.{field_name_type}"
            ))
        })?;
        word.store(to_word(field.kind, &value), Ordering::SeqCst);
        Ok(())
    }

    /// Sets a field to `new` if it holds `expected`, as one step that no other thread gets
    /// between. Returns what the field held, and whether it was set.
    pub(crate) fn compare_and_exchange(
        &self,
        class_name: &str,
        field_name_type: &str,
        expected: &[i32],
        new: &[i32],
    ) -> Result<(Vec<i32>, bool)> {
        let (field, word) = self.field(class_name, field_name_type).ok_or_else(|| {
            Error::new_execution(&format!(
                "error comparing and setting instance field {class_name}.{field_name_type}"
            ))
        })?;
        let exchanged = word.compare_exchange(
            to_word(field.kind, expected),
            to_word(field.kind, new),
            Ordering::SeqCst,
            Ordering::SeqCst,
        );
        Ok(match exchanged {
            Ok(old) => (chunks(field.kind, old), true),
            Err(old) => (chunks(field.kind, old), false),
        })
    }
}

/// The chunks of 32 bits the rest of the VM takes the value of a field in: one, or the two of a
/// `long` or a `double`, the upper one first.
fn chunks(kind: Kind, word: u64) -> Vec<i32> {
    match kind {
        Kind::Narrow | Kind::Reference => vec![word as u32 as i32],
        Kind::Wide => i64_to_vec(word as i64),
    }
}

/// The word of a field that holds `chunks`. A value that does not come in as many chunks as the
/// field takes is taken for what it says all the same: the lower chunk of two for a field of
/// one, and one chunk as a number for a field of two.
fn to_word(kind: Kind, chunks: &[i32]) -> u64 {
    match kind {
        Kind::Narrow | Kind::Reference => chunks.last().copied().unwrap_or(0) as u32 as u64,
        Kind::Wide if chunks.is_empty() => 0,
        Kind::Wide => vec_to_i64(chunks) as u64,
    }
}

/// A copy of an instance is a block with the same words: what `Object.clone()` makes.
impl Clone for JavaInstance {
    fn clone(&self) -> Self {
        Self {
            layout: self.layout,
            words: self
                .words
                .iter()
                .map(|word| AtomicU64::new(word.load(Ordering::Relaxed)))
                .collect(),
        }
    }
}

/// An array is written out as the name of its type and its bytes, for the dump of the heap.
impl Serialize for Array {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let mut array = serializer.serialize_map(Some(2))?;
        array.serialize_entry("type_name", self.of.name)?;
        array.serialize_entry("data", &self.data)?;
        array.end()
    }
}

/// An instance is written out as its fields by the classes that declare them, for the dump of
/// the heap.
impl Serialize for JavaInstance {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let mut fields = serializer.serialize_map(Some(self.words.len().saturating_sub(1)))?;
        for (class_name, field_name, field) in self.layout.fields() {
            let value = self.words[field.word].load(Ordering::Relaxed);
            fields.serialize_entry(&format!("{class_name}.{field_name}"), &value)?;
        }
        fields.end()
    }
}

/// An array: its elements as bytes, and what its type says of them.
///
/// The type is the same for every array of it, and is kept once ([`ArrayType`]). The array
/// itself has only its elements, in the bytes each takes: one for a `byte` or a `boolean`, two
/// for a `char` or a `short`, four for an `int`, a `float` or a reference, eight for a `long` or
/// a `double`. Its length is the number of its bytes by that.
#[derive(Debug, Clone)]
pub(crate) struct Array {
    of: &'static ArrayType,
    data: Vec<u8>,
}

/// What all the arrays of one type have in common. There is one for each type an array was ever
/// made of, and it lives as long as the VM does.
#[derive(Debug)]
pub(crate) struct ArrayType {
    /// The name of the type as a descriptor: `[I`, `[Ljava/lang/String;`, `[[D`.
    name: &'static str,
    /// How many bytes an element takes.
    element_bytes: usize,
    /// Whether the elements are references: the type is one of arrays of objects or of arrays.
    references: bool,
    /// Whether an element of two bytes is a `char`, which has no sign, and not a `short`.
    unsigned: bool,
}

/// How many bytes an element of an array of the type `type_name` takes.
fn element_bytes(type_name: &str) -> usize {
    match type_name {
        "[B" | "[Z" => 1,
        "[C" | "[S" => 2,
        "[J" | "[D" => 8,
        _ => 4,
    }
}

impl ArrayType {
    /// A type of arrays of primitives, whose elements take `element_bytes` each.
    const fn of_primitives(name: &'static str, element_bytes: usize) -> Self {
        Self {
            name,
            element_bytes,
            references: false,
            unsigned: false,
        }
    }

    /// A type of arrays of anything else: of references, if the name says so.
    fn of_others(name: &'static str) -> Self {
        Self {
            name,
            element_bytes: element_bytes(name),
            references: matches!(name.as_bytes().get(1), Some(b'L' | b'[')),
            unsigned: false,
        }
    }

    /// The type of the name `type_name`. Those of arrays of primitives are known beforehand; any
    /// other is noted the first time an array of it is made.
    pub(crate) fn of(type_name: &str) -> &'static ArrayType {
        static BYTES: ArrayType = ArrayType::of_primitives("[B", 1);
        static BOOLEANS: ArrayType = ArrayType::of_primitives("[Z", 1);
        static SHORTS: ArrayType = ArrayType::of_primitives("[S", 2);
        static CHARS: ArrayType = ArrayType {
            unsigned: true,
            ..ArrayType::of_primitives("[C", 2)
        };
        static INTS: ArrayType = ArrayType::of_primitives("[I", 4);
        static FLOATS: ArrayType = ArrayType::of_primitives("[F", 4);
        static LONGS: ArrayType = ArrayType::of_primitives("[J", 8);
        static DOUBLES: ArrayType = ArrayType::of_primitives("[D", 8);
        /// The types of arrays of references, by name.
        static OTHERS: LazyLock<DashMap<&'static str, &'static ArrayType>> =
            LazyLock::new(DashMap::new);

        match type_name {
            "[B" => &BYTES,
            "[Z" => &BOOLEANS,
            "[S" => &SHORTS,
            "[C" => &CHARS,
            "[I" => &INTS,
            "[F" => &FLOATS,
            "[J" => &LONGS,
            "[D" => &DOUBLES,
            _ => {
                if let Some(known) = OTHERS.get(type_name) {
                    return *known;
                }
                let name: &'static str = Box::leak(type_name.into());
                *OTHERS
                    .entry(name)
                    .or_insert_with(|| Box::leak(Box::new(ArrayType::of_others(name))))
            }
        }
    }
}

impl Array {
    pub fn new(type_name: &str, len: i32) -> Self {
        let of = ArrayType::of(type_name);
        Self {
            of,
            data: vec![0; len as usize * of.element_bytes],
        }
    }

    /// What an array of `length` elements of the type `type_name` takes of the heap
    /// ([`object_size`]).
    pub(crate) fn size_of(type_name: &str, length: usize) -> u64 {
        object_size::of_array(element_bytes(type_name) as u64, length as u64)
    }

    /// What this array takes of the heap.
    pub(crate) fn size(&self) -> u64 {
        object_size::of_array(1, self.data.len() as u64)
    }

    pub fn new_with_values(type_name: &str, array: &[i32]) -> Self {
        let of = ArrayType::of(type_name);
        let size = of.element_bytes;
        let converted_arr: Vec<u8> = array
            .iter()
            .flat_map(|&value| {
                let bytes = value.to_ne_bytes();
                if cfg!(target_endian = "big") {
                    bytes[4 - size..4].to_vec()
                } else {
                    bytes[0..size].to_vec()
                }
            })
            .collect();

        Self {
            of,
            data: converted_arr,
        }
    }

    pub fn get_value(&self, index: i32) -> Result<Vec<i32>> {
        let size = self.of.element_bytes;
        let offset = index as usize * size;

        self.get_value_by_raw_offset(offset, size)
    }

    pub fn get_value_by_raw_offset(&self, offset: usize, size: usize) -> Result<Vec<i32>> {
        let src = self.data.get(offset..offset + size)
            .ok_or_else(|| Error::new_execution(&format!(
                "get_value_by_raw_offset: offset out of bounds: offset={offset}, size={size}, data_len={}",
                self.data.len()
            )))?;

        match size {
            1 => Ok(vec![src[0] as i8 as i32]),
            2 => {
                let bytes: [u8; 2] = src.try_into()?;
                let value = if self.of.unsigned {
                    u16::from_ne_bytes(bytes) as i32
                } else {
                    i16::from_ne_bytes(bytes) as i32
                };
                Ok(vec![value])
            }
            4 => {
                let bytes: [u8; 4] = src.try_into()?;
                Ok(vec![i32::from_ne_bytes(bytes)])
            }
            8 => {
                let bytes: [u8; 8] = src.try_into()?;
                let (high, low) = bytes.split_at(4);
                let high = i32::from_ne_bytes(high.try_into()?);
                let low = i32::from_ne_bytes(low.try_into()?);
                if cfg!(target_endian = "big") {
                    Ok(vec![high, low])
                } else {
                    Ok(vec![low, high])
                }
            }
            _ => Err(Error::new_execution(&format!("Invalid size: {size}"))),
        }
    }

    pub fn set_value(&mut self, index: i32, value: Vec<i32>) -> Result<()> {
        let size = self.of.element_bytes;
        let offset = index as usize * size;

        self.set_array_value_by_raw_offset(offset, value, size)
    }

    pub fn set_array_value_by_raw_offset(
        &mut self,
        offset: usize,
        value: Vec<i32>,
        size: usize,
    ) -> Result<()> {
        let data_len = self.data.len();
        match size {
            1..=4 => {
                let bytes = value[0].to_ne_bytes();
                let slice = if cfg!(target_endian = "big") {
                    &bytes[4 - size..]
                } else {
                    &bytes[..size]
                };
                self.data
                    .get_mut(offset..offset + size)
                    .ok_or_else(|| Error::new_execution(&format!(
                        "set_array_value_by_raw_offset: offset out of bounds (offset={offset}, size={size}, data_len={data_len})"
                    )))?
                    .copy_from_slice(slice);
            }
            8 => {
                let mut buf = [0u8; 8];
                if cfg!(target_endian = "big") {
                    buf[..4].copy_from_slice(&value[0].to_ne_bytes());
                    buf[4..].copy_from_slice(&value[1].to_ne_bytes());
                } else {
                    buf[..4].copy_from_slice(&value[1].to_ne_bytes());
                    buf[4..].copy_from_slice(&value[0].to_ne_bytes());
                }

                self.data
                    .get_mut(offset..offset + 8)
                    .ok_or_else(|| Error::new_execution(&format!(
                        "set_array_value_by_raw_offset: offset out of bounds (offset={offset}, size=8, data_len={data_len})"
                    )))?
                    .copy_from_slice(&buf);
            }
            _ => return Err(Error::new_execution(&format!("Invalid size: {size}"))),
        }

        Ok(())
    }

    pub fn set_entire_value(&mut self, value: Array) -> Result<()> {
        self.data = value.data;
        Ok(())
    }

    pub fn get_entire_value(&self) -> Vec<Vec<i32>> {
        let size = self.of.element_bytes;
        let mut result = Vec::new();
        for i in 0..self.data.len() / size {
            let value = self.get_value(i as i32).unwrap();
            result.push(value);
        }
        result
    }

    /// Whether the elements are references: the array is one of objects or of arrays.
    pub(crate) fn holds_references(&self) -> bool {
        self.of.references
    }

    /// The objects the elements refer to, null ones included as zero; nothing for an array of
    /// primitives.
    pub(crate) fn references(&self) -> impl Iterator<Item = i32> + '_ {
        let elements: &[u8] = if self.holds_references() {
            &self.data
        } else {
            &[]
        };
        elements
            .chunks_exact(4)
            .map(|chunk| i32::from_ne_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
    }

    pub fn get_length(&self) -> i32 {
        let length = self.data.len() / self.of.element_bytes;
        length as i32
    }

    pub fn type_name(&self) -> &str {
        self.of.name
    }

    pub fn raw_data(&self) -> &Vec<u8> {
        &self.data
    }

    pub fn raw_data_mut(&mut self) -> &mut Vec<u8> {
        &mut self.data
    }
}

#[derive(Debug, Serialize, Clone)]
pub(crate) enum HeapValue {
    Object(JavaInstance),
    Arr(Array),
}

impl HeapValue {
    /// What the object takes of the heap, in bytes ([`object_size`]).
    pub(crate) fn size(&self) -> u64 {
        match self {
            HeapValue::Object(instance) => instance.size(),
            HeapValue::Arr(array) => array.size(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::heap::layout::testing::layout;

    #[test]
    fn should_tell_the_references_of_an_array_of_objects() {
        let array = Array::new_with_values("[Ljava/lang/String;", &[7, 0, 300_000]);
        assert!(array.holds_references());
        assert_eq!(array.references().collect::<Vec<_>>(), vec![7, 0, 300_000]);

        let nested = Array::new_with_values("[[I", &[9]);
        assert!(nested.holds_references());
        assert_eq!(nested.references().collect::<Vec<_>>(), vec![9]);
    }

    #[test]
    fn should_size_an_array_by_its_elements() {
        for (type_name, length, size) in [
            ("[B", 0, 16),
            ("[B", 100, 120),
            ("[C", 3, 24),
            ("[I", 10, 56),
            ("[J", 10, 96),
            ("[Ljava/lang/Object;", 10, 56),
            ("[[D", 1, 24),
        ] {
            assert_eq!(Array::size_of(type_name, length), size, "{type_name}");
            assert_eq!(
                HeapValue::Arr(Array::new(type_name, length as i32)).size(),
                size,
                "{type_name}"
            );
        }
    }

    /// An instance of `Child`, which extends `Parent`; both declare a `name`.
    fn child() -> JavaInstance {
        JavaInstance::new(layout(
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
                ("Child", &[("name", "Ljava/lang/Object;"), ("ratio", "D")]),
            ],
        ))
    }

    #[test]
    fn should_take_the_size_and_the_class_of_an_instance_from_its_layout() {
        let instance = child();
        assert_eq!(instance.size(), 40);
        assert_eq!(instance.klass_id(), 7);
        assert_eq!(instance.mirrored_klass_id(), None);
        assert_eq!(HeapValue::Object(instance).size(), 40);
    }

    #[test]
    fn should_start_with_every_field_at_zero() {
        let instance = child();
        assert_eq!(instance.get_field_value("Child", "count").unwrap(), vec![0]);
        assert_eq!(instance.get_field_value("Child", "name").unwrap(), vec![0]);
        assert_eq!(
            instance.get_field_value("Child", "stamp").unwrap(),
            vec![0, 0]
        );
        assert_eq!(
            instance.get_field_value("Child", "ratio").unwrap(),
            vec![0, 0]
        );
    }

    #[test]
    fn should_find_a_field_by_the_class_that_declares_it() {
        let instance = child();
        instance.set_field_value("Parent", "name", vec![7]).unwrap();
        instance.set_field_value("Child", "name", vec![9]).unwrap();

        assert!(instance.is_instance_of("Parent"));
        assert!(instance.is_instance_of("java/lang/Object"));
        assert!(!instance.is_instance_of("Stranger"));

        // each class has its own, and a class that declares none means the one it inherits
        assert_eq!(instance.get_field_value("Parent", "name").unwrap(), vec![7]);
        assert_eq!(instance.get_field_value("Child", "name").unwrap(), vec![9]);
        instance
            .set_field_value("Child", "count", vec![-3])
            .unwrap();
        assert_eq!(
            instance.get_field_value("Parent", "count").unwrap(),
            vec![-3]
        );

        assert_eq!(instance.field_word("Parent", "name"), Some(2));
        assert_eq!(instance.field_word("Child", "name"), Some(4));
        assert_eq!(instance.field_word("Child", "count"), None);
        assert_eq!(instance.field_word("Stranger", "name"), None);

        assert_eq!(instance.reference_words(), &[2, 4]);
        assert_eq!(instance.reference_at(2).unwrap(), 7);
        assert_eq!(instance.reference_at(4).unwrap(), 9);
        assert!(instance.reference_at(40).is_err());
        let mut found = Vec::new();
        instance.references(&[4, 2], &mut found).unwrap();
        assert_eq!(found, vec![9, 7]);

        assert!(instance.get_field_value("Parent", "ratio").is_err());
        assert!(instance
            .set_field_value("Stranger", "name", vec![1])
            .is_err());
    }

    #[test]
    fn should_keep_a_long_and_a_double_in_one_word_each() {
        let instance = child();
        let stamp = i64_to_vec(-5_000_000_000);
        instance
            .set_field_value("Parent", "stamp", stamp.clone())
            .unwrap();
        assert_eq!(instance.get_field_value("Parent", "stamp").unwrap(), stamp);

        let ratio = i64_to_vec(1.5f64.to_bits() as i64);
        instance
            .set_field_value("Child", "ratio", ratio.clone())
            .unwrap();
        assert_eq!(instance.get_field_value("Child", "ratio").unwrap(), ratio);

        // its neighbours are as they were
        assert_eq!(instance.get_field_value("Parent", "name").unwrap(), vec![0]);
        assert_eq!(instance.get_field_value("Child", "name").unwrap(), vec![0]);
        // a negative int does not spill into the upper half of its word
        instance
            .set_field_value("Parent", "count", vec![-1])
            .unwrap();
        assert_eq!(
            instance.get_field_value("Parent", "count").unwrap(),
            vec![-1]
        );
        assert_eq!(
            instance.words[1].load(Ordering::Relaxed),
            u64::from(u32::MAX)
        );
    }

    #[test]
    fn should_take_a_value_of_the_wrong_number_of_chunks_for_what_it_says() {
        let instance = child();
        // one chunk for a long is the number
        instance
            .set_field_value("Parent", "stamp", vec![-2])
            .unwrap();
        assert_eq!(
            instance.get_field_value("Parent", "stamp").unwrap(),
            i64_to_vec(-2)
        );
        // two for an int are a long, of which the int is the lower half
        instance
            .set_field_value("Parent", "count", i64_to_vec(0x1_0000_0005))
            .unwrap();
        assert_eq!(
            instance.get_field_value("Parent", "count").unwrap(),
            vec![5]
        );
    }

    #[test]
    fn should_set_a_field_only_if_it_holds_what_is_expected() {
        let instance = child();
        instance
            .set_field_value("Parent", "count", vec![5])
            .unwrap();

        let exchange = |expected: i32, new: i32| {
            instance
                .compare_and_exchange("Parent", "count", &[expected], &[new])
                .unwrap()
        };
        assert_eq!(exchange(4, 9), (vec![5], false));
        assert_eq!(
            instance.get_field_value("Parent", "count").unwrap(),
            vec![5]
        );
        assert_eq!(exchange(5, 9), (vec![5], true));
        assert_eq!(
            instance.get_field_value("Parent", "count").unwrap(),
            vec![9]
        );

        // a long is compared and set whole
        let (one, two) = (i64_to_vec(1 << 40), i64_to_vec(2 << 40));
        instance
            .set_field_value("Parent", "stamp", one.clone())
            .unwrap();
        let exchanged = instance
            .compare_and_exchange("Parent", "stamp", &i64_to_vec(1), &two)
            .unwrap();
        assert_eq!(exchanged, (one.clone(), false));
        let exchanged = instance
            .compare_and_exchange("Parent", "stamp", &one, &two)
            .unwrap();
        assert_eq!(exchanged, (one, true));
        assert_eq!(instance.get_field_value("Parent", "stamp").unwrap(), two);
        assert!(instance
            .compare_and_exchange("Parent", "missing", &[0], &[1])
            .is_err());
    }

    #[test]
    fn should_copy_the_fields_of_an_instance_into_its_clone() {
        let instance = child();
        instance
            .set_field_value("Parent", "count", vec![5])
            .unwrap();
        let copy = instance.clone();
        instance
            .set_field_value("Parent", "count", vec![6])
            .unwrap();

        assert_eq!(copy.klass_id(), 7);
        assert_eq!(copy.get_field_value("Parent", "count").unwrap(), vec![5]);
        assert_eq!(
            instance.get_field_value("Parent", "count").unwrap(),
            vec![6]
        );
    }

    #[test]
    fn should_tell_a_class_mirror_by_its_header() {
        let of_class = layout(
            3,
            112,
            &[
                ("java/lang/Object", &[]),
                ("java/lang/Class", &[("name", "Ljava/lang/String;")]),
            ],
        );
        let mirror = JavaInstance::new_mirror(of_class, 0);
        assert_eq!(mirror.klass_id(), 3);
        assert_eq!(mirror.mirrored_klass_id(), Some(0));
        assert_eq!(
            JavaInstance::new_mirror(of_class, 4711).mirrored_klass_id(),
            Some(4711)
        );
        assert_eq!(JavaInstance::new(of_class).mirrored_klass_id(), None);
        // a copy mirrors the same class
        assert_eq!(mirror.clone().mirrored_klass_id(), Some(0));
    }

    #[test]
    fn should_write_an_instance_out_as_its_fields() {
        let instance = child();
        instance
            .set_field_value("Parent", "count", vec![5])
            .unwrap();
        instance.set_field_value("Child", "name", vec![9]).unwrap();
        assert_eq!(
            serde_json::to_value(&instance).unwrap(),
            serde_json::json!({
                "Parent.count": 5, "Parent.name": 0, "Parent.stamp": 0,
                "Child.name": 9, "Child.ratio": 0,
            })
        );
    }

    #[test]
    fn should_keep_what_the_arrays_of_a_type_have_in_common_once() {
        // one for every type, whoever asks and however often
        for type_name in ["[I", "[C", "[Ljava/lang/String;", "[[D"] {
            assert!(std::ptr::eq(
                ArrayType::of(type_name),
                ArrayType::of(type_name)
            ));
            assert!(std::ptr::eq(
                Array::new(type_name, 3).of,
                Array::new_with_values(type_name, &[1]).of
            ));
            assert_eq!(Array::new(type_name, 0).type_name(), type_name);
        }
        assert!(!std::ptr::eq(ArrayType::of("[I"), ArrayType::of("[F")));
        assert!(!std::ptr::eq(
            ArrayType::of("[Ljava/lang/String;"),
            ArrayType::of("[Ljava/lang/Object;")
        ));
    }

    #[test]
    fn should_know_the_elements_of_an_array_by_its_type() {
        for (type_name, bytes, references) in [
            ("[Z", 1, false),
            ("[B", 1, false),
            ("[C", 2, false),
            ("[S", 2, false),
            ("[I", 4, false),
            ("[F", 4, false),
            ("[J", 8, false),
            ("[D", 8, false),
            ("[Ljava/lang/Object;", 4, true),
            ("[[J", 4, true),
        ] {
            let of = ArrayType::of(type_name);
            assert_eq!(of.name, type_name);
            assert_eq!(of.element_bytes, bytes, "{type_name}");
            assert_eq!(of.references, references, "{type_name}");
            assert_eq!(Array::new(type_name, 5).raw_data().len(), 5 * bytes);
            assert_eq!(Array::new(type_name, 5).get_length(), 5);
        }
    }

    #[test]
    fn should_read_a_char_without_a_sign_and_a_short_with_one() {
        let chars = Array::new_with_values("[C", &[0xffff, 65]);
        assert_eq!(chars.get_value(0).unwrap(), vec![0xffff]);
        assert_eq!(chars.get_value(1).unwrap(), vec![65]);
        let shorts = Array::new_with_values("[S", &[0xffff, 65]);
        assert_eq!(shorts.get_value(0).unwrap(), vec![-1]);
        assert_eq!(shorts.get_value(1).unwrap(), vec![65]);
    }

    #[test]
    fn should_write_an_array_out_as_its_type_and_its_bytes() {
        let array = Array::new_with_values("[B", &[1, 2, 3]);
        assert_eq!(
            serde_json::to_value(&array).unwrap(),
            serde_json::json!({"type_name": "[B", "data": [1, 2, 3]})
        );
    }

    #[test]
    fn should_take_no_element_of_a_primitive_array_for_a_reference() {
        for type_name in ["[I", "[J", "[B", "[C", "[Z", "[S", "[F", "[D"] {
            let array = Array::new(type_name, 2);
            assert!(!array.holds_references(), "{type_name}");
            assert_eq!(array.references().count(), 0, "{type_name}");
        }
    }
}
