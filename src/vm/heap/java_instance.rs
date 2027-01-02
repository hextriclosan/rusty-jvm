//! What is on the heap: instances and arrays.
//!
//! An instance is a block of words of 64 bits, a header and then a word for every field
//! ([`JavaInstance`]). Which field is in which word is the business of the class, which has a
//! [`Layout`] for all its instances; the block has the values and nothing else. An array is its
//! elements, one after the other in words of the same kind ([`Array`]). See
//! `docs/object_layout.md`.

use crate::vm::commons::tables::DashMap;
use crate::vm::error::{Error, Result};
use crate::vm::gc::Traced;
use crate::vm::heap::by_class::ByClass;
use crate::vm::heap::layout::{chunks, to_word, Field, Kind, Layout};
use crate::vm::heap::object_size;
use crate::vm::heap::table::Kept;
use crate::vm::heap::zeroed;
use crate::vm::helper::{i64_to_vec, vec_to_i64};
use crate::vm::method_area::loaded_classes::CLASSES;
use once_cell::race::OnceRef;
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use std::alloc;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicI32, AtomicU16, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{LazyLock, OnceLock};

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
///
/// An instance is one block of memory: what describes it, and then its words. So it has no
/// size the compiler knows, and is made in a box ([`JavaInstance::new`]).
///
/// What describes the instance comes first in it, for [`ObjectKind::of`].
#[derive(Debug)]
#[repr(C)]
pub(crate) struct JavaInstance {
    /// Of its class: where its fields are.
    layout: &'static Layout,
    /// The header, and then a word for every field.
    words: [AtomicU64],
}

/// The layout of what comes before the words in the block of an instance: the reference to
/// what describes it.
const HEAD_OF_INSTANCE: alloc::Layout = alloc::Layout::new::<&'static Layout>();

/// The layout of a block that has `words` words behind a head of the layout `head`.
fn block_of(head: alloc::Layout, words: usize) -> alloc::Layout {
    let behind = alloc::Layout::array::<AtomicU64>(words);
    let block = behind.and_then(|behind| head.extend(behind));
    let (block, _) = block.expect("an object too large for memory");
    block.pad_to_align()
}

/// How far the id of the mirrored class is shifted up in the header of a class mirror.
const MIRRORED_SHIFT: u32 = 32;

impl JavaInstance {
    /// Where the words of an instance are, from where its block starts: behind the reference
    /// to what describes it. For the code of the just-in-time compiler, which reads and
    /// writes a word where it is.
    pub(crate) const WORDS_AT: usize = HEAD_OF_INSTANCE
        .size()
        .next_multiple_of(align_of::<AtomicU64>());

    /// A new instance of the class `layout` is of, every field of it zero, null or false.
    pub(crate) fn new(layout: &'static Layout) -> Box<Self> {
        let words = layout.words();
        let block = block_of(HEAD_OF_INSTANCE, words);
        // SAFETY: the block is not of size zero: it has what comes before the words. It is
        // zeroed, so each of its words holds zero, and what comes before them is written
        // here: the instance is whole. Its pointer is that of the block with the number of
        // its words, and the box frees the block by the layout of the instance, which is the
        // layout the block was taken by.
        let instance = unsafe {
            let memory = zeroed::block(block);
            let instance = Self::with_words(memory.cast(), words).as_ptr();
            ptr::addr_of_mut!((*instance).layout).write(layout);
            Box::from_raw(instance)
        };
        debug_assert_eq!(alloc::Layout::for_value(&*instance), block);
        instance.words[0].store(layout.klass_id() as u64, Ordering::Relaxed);
        instance
    }

    /// The instance at `object`, which is the block of one of `words` words.
    fn with_words(object: NonNull<()>, words: usize) -> NonNull<Self> {
        let block = ptr::slice_from_raw_parts_mut(object.as_ptr().cast::<AtomicU64>(), words);
        // the pointer of an instance is that of its block with the number of its words, as
        // the pointer of the words alone would be
        // SAFETY: the pointer is not null, as `object` is not.
        unsafe { NonNull::new_unchecked(block as *mut Self) }
    }

    /// The instance at `object`, with as many words as the layout of its class says.
    ///
    /// # Safety
    ///
    /// `object` is where an instance is.
    unsafe fn at(object: NonNull<()>) -> NonNull<Self> {
        // SAFETY: an instance begins with the reference to its layout, by the contract of
        // this function.
        let layout = unsafe { *object.cast::<&'static Layout>().as_ref() };
        Self::with_words(object, layout.words())
    }

    /// A copy of the instance, a block with the same words: what `Object.clone()` makes.
    pub(crate) fn copy(&self) -> Box<Self> {
        let copy = Self::new(self.layout);
        for (to, from) in copy.words.iter().zip(&self.words) {
            to.store(from.load(Ordering::Relaxed), Ordering::Relaxed);
        }
        copy
    }

    /// A new instance of `java.lang.Class`, whose layout `layout` is, that mirrors the class of
    /// the id `mirrored_klass_id`.
    pub(crate) fn new_mirror(layout: &'static Layout, mirrored_klass_id: usize) -> Box<Self> {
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

    /// What tells the class of this instance from every other class.
    pub(crate) fn class_key(&self) -> ClassKey {
        ClassKey::of_layout(self.layout)
    }

    /// For a class mirror, the id of the class it mirrors; `None` for any other object.
    pub(crate) fn mirrored_klass_id(&self) -> Option<usize> {
        let mirrored = self.words[0].load(Ordering::Relaxed) >> MIRRORED_SHIFT;
        mirrored.checked_sub(1).map(|id| id as usize)
    }

    pub fn instance_name(&self) -> Result<String> {
        // the class is looked at where it is in the table: only its name is taken
        CLASSES
            .by_id(self.klass_id())
            .map(|klass| klass.this_class_name().clone()) // fixme!!! cloning string
    }

    /// What the instance takes of the heap, in bytes ([`object_size`]).
    pub(crate) fn size(&self) -> u64 {
        self.layout.size()
    }

    /// Whether the instance is one of the class `class_name`, or of a class below it.
    pub(crate) fn is_instance_of(&self, class_name: &str) -> bool {
        self.layout.has_class(class_name)
    }

    /// The name of the class of the instance that is `depth` classes below `java.lang.Object`
    /// ([`Layout::class_at`]).
    pub(crate) fn class_at(&self, depth: usize) -> Option<&'static str> {
        self.layout.class_at(depth)
    }

    /// Whether the instance is one to be finalized ([`Layout::has_finalizer`]).
    pub(crate) fn has_finalizer(&self) -> bool {
        self.layout.has_finalizer()
    }

    /// What the word `word` holds ([`Layout::kind_of_word`]).
    pub(crate) fn kind_of_word(&self, word: usize) -> Option<Kind> {
        self.layout.kind_of_word(word)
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

    /// What the collector keeps for the class of this instance.
    pub(crate) fn traced(&self) -> &'static OnceLock<Traced> {
        self.layout.traced()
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

    /// Sets the word `word` to `new` if it holds `expected`, as one step that no other thread
    /// gets between, for whoever knows which field is there. Returns what the word held, and
    /// whether it was set. `None` if the instance has no such word, or it is the header.
    pub(crate) fn exchange(&self, word: usize, expected: u64, new: u64) -> Option<(u64, bool)> {
        if word == 0 {
            return None;
        }
        let exchanged = self.words.get(word)?.compare_exchange(
            expected,
            new,
            Ordering::SeqCst,
            Ordering::SeqCst,
        );
        Some(match exchanged {
            Ok(held) => (held, true),
            Err(held) => (held, false),
        })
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

/// An array is written out as the name of its type and its bytes, for the dump of the heap.
impl Serialize for Array {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let mut array = serializer.serialize_map(Some(2))?;
        array.serialize_entry("type_name", self.of.name)?;
        array.serialize_entry("data", &self.read(0, self.bytes).unwrap_or_default())?;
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

/// An array: its elements, and what its type says of them.
///
/// The type is the same for every array of it, and is kept once ([`ArrayType`]). The array
/// itself has only its elements, one after the other, each in the bytes it takes: one for a
/// `byte` or a `boolean`, two for a `char` or a `short`, four for an `int`, a `float` or a
/// reference, eight for a `long` or a `double`. An `int[3]`:
///
/// ```text
///   byte 0        4        8        12       16
///      ┌────────┬────────┬────────┬ ─ ─ ─ ─ ┐
///      │ [0]    │ [1]    │ [2]    │
///      └────────┴────────┴────────┴ ─ ─ ─ ─ ┘
///        word 0            word 1
/// ```
///
/// The bytes are in words of 64 bits, so that an element of any size lies where the machine
/// reads and writes one at once, and the words are atomics. An element is read and written
/// through a shared reference to the array, by any number of threads at once, as Java allows it
/// of an element, and compared and swapped as one. Nothing here takes a lock.
///
/// **An element is read and written as a whole**, by an atomic of its own size: no thread sees
/// half of what another wrote. So is what `Unsafe` reads and writes in another size than the
/// elements have, a `long` in an array of bytes, wherever a whole one of its size lies, at a
/// multiple of that size. Anywhere else it goes byte by byte, and another thread may see half
/// of it, as it may on the machine itself.
///
/// Every read and write of an element is ordered as strictly as that of a `volatile` variable
/// has to be, for the reason [`JavaInstance`] gives. Bytes copied in and out by the lot
/// ([`read`](Self::read), [`write`](Self::write)) are not: no such copy is one a program can
/// declare `volatile`.
///
/// An array is one block of memory: what describes it, how many bytes its elements take, and
/// then the elements themselves. So it has no size the compiler knows, and is made in a box
/// ([`Array::zeroed`]):
///
/// ```text
/// ┌──────────────┬──────────────┬─────────────────┬─────────────────┐
/// │ its type     │ bytes        │ elements        │ elements        │ ...
/// └──────────────┴──────────────┴─────────────────┴─────────────────┘
/// ```
///
/// What describes the array comes first in it, for [`ObjectKind::of`].
#[derive(Debug)]
#[repr(C)]
pub(crate) struct Array {
    of: &'static ArrayType,
    /// How many bytes its elements take together.
    bytes: usize,
    /// The elements, from the first byte of the first word on.
    words: [AtomicU64],
}

/// The value of an element of an array, as an instruction puts it on the operand stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Element {
    /// One chunk: an `int`, the bits of a `float`, a reference, or anything smaller with its
    /// sign.
    Narrow(i32),
    /// The two chunks of a `long`, or the bits of a `double`.
    Wide(i64),
}

/// How an element is read and written.
const ELEMENT: Ordering = Ordering::SeqCst;
/// How bytes are copied in and out by the lot.
const BULK: Ordering = Ordering::Relaxed;

/// An atomic integer of one, two, four or eight bytes, by which an array is read and written. A
/// value goes in and out of it as the lowest of its bytes in a `u64`.
///
/// # Safety
///
/// It is to be what [`Array::atoms`] takes the bytes of an array for: [`BYTES`](Self::BYTES)
/// bytes, any bits of which are a value of it, aligned no more strictly than an `AtomicU64`,
/// and read and written through a shared reference.
unsafe trait Atom {
    /// How many bytes it is of.
    const BYTES: usize;

    fn get(&self, order: Ordering) -> u64;

    fn set(&self, value: u64, order: Ordering);

    /// Sets it to `new` if it holds `expected`. Returns what it held, and whether that was
    /// `expected`.
    fn exchange(&self, expected: u64, new: u64, order: Ordering) -> (u64, bool);

    /// The value whose bytes in memory are `bytes`, [`BYTES`](Self::BYTES) of them.
    fn of_bytes(bytes: &[u8]) -> u64;

    /// Writes the bytes `value` has in memory to `bytes`, [`BYTES`](Self::BYTES) of them.
    fn to_bytes(value: u64, bytes: &mut [u8]);
}

macro_rules! impl_atom {
    ($atomic:ty, $integer:ty) => {
        // SAFETY: an atomic integer has the size and the bits of its integer, and is aligned
        // to its size.
        unsafe impl Atom for $atomic {
            const BYTES: usize = size_of::<$integer>();

            fn get(&self, order: Ordering) -> u64 {
                self.load(order) as u64
            }

            fn set(&self, value: u64, order: Ordering) {
                self.store(value as $integer, order)
            }

            fn exchange(&self, expected: u64, new: u64, order: Ordering) -> (u64, bool) {
                match self.compare_exchange(expected as $integer, new as $integer, order, order) {
                    Ok(held) => (held as u64, true),
                    Err(held) => (held as u64, false),
                }
            }

            fn of_bytes(bytes: &[u8]) -> u64 {
                let mut value = [0; size_of::<$integer>()];
                value.copy_from_slice(bytes);
                <$integer>::from_ne_bytes(value) as u64
            }

            fn to_bytes(value: u64, bytes: &mut [u8]) {
                bytes.copy_from_slice(&(value as $integer).to_ne_bytes())
            }
        }
    };
}
impl_atom!(AtomicU8, u8);
impl_atom!(AtomicU16, u16);
impl_atom!(AtomicU32, u32);
impl_atom!(AtomicU64, u64);

/// What all the arrays of one type have in common. There is one for each type an array was ever
/// made of, and it lives as long as the VM does.
///
/// It says first that what it describes is an array, for [`ObjectKind::of`].
#[derive(Debug)]
#[repr(C)]
pub(crate) struct ArrayType {
    kind: ObjectKind,
    /// The `Class` object of the type, as `Layout::mirror` is that of a class. It is in the same
    /// place.
    mirror: AtomicI32,
    /// The name of the type as a descriptor: `[I`, `[Ljava/lang/String;`, `[[D`.
    name: &'static str,
    /// How many bytes an element takes.
    element_bytes: usize,
    /// Whether the elements are references: the type is one of arrays of objects or of arrays.
    references: bool,
    /// Whether an element of two bytes is a `char`, which has no sign, and not a `short`.
    unsigned: bool,
    /// The type of the elements, where they are arrays themselves, once it was asked for.
    of_elements: OnceRef<'static, ArrayType>,
    /// Whether the elements are of the class `Object`: an array of this type takes every
    /// object there is.
    of_any_object: bool,
    /// Whether an array of this type takes an object as an element, by the class of the
    /// object: what `aastore` and a copy of an array check before they store a reference.
    taken: ByClass,
    /// Whether an array of this type takes every element that an array of another type can
    /// have, by the type of the other array: what a copy of one array into another asks, to
    /// copy the elements by the lot.
    taken_by_the_lot: ByClass,
}

// The types of arrays of primitives, which are known beforehand.
static BYTES: ArrayType = ArrayType::of_primitives("[B", 1, false);
static BOOLEANS: ArrayType = ArrayType::of_primitives("[Z", 1, false);
static SHORTS: ArrayType = ArrayType::of_primitives("[S", 2, false);
static CHARS: ArrayType = ArrayType::of_primitives("[C", 2, true);
static INTS: ArrayType = ArrayType::of_primitives("[I", 4, false);
static FLOATS: ArrayType = ArrayType::of_primitives("[F", 4, false);
static LONGS: ArrayType = ArrayType::of_primitives("[J", 8, false);
static DOUBLES: ArrayType = ArrayType::of_primitives("[D", 8, false);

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
    /// Where a type of arrays has its kind, a byte, how many bytes an element takes, and
    /// whether an element of two bytes has no sign, a byte that is one or zero: for the code
    /// of the just-in-time compiler, which asks an array all three before it reads or writes
    /// an element of it.
    pub(crate) const KIND_AT: usize = std::mem::offset_of!(ArrayType, kind);
    pub(crate) const MIRROR_AT: usize = std::mem::offset_of!(ArrayType, mirror);
    pub(crate) const ELEMENT_BYTES_AT: usize = std::mem::offset_of!(ArrayType, element_bytes);
    pub(crate) const UNSIGNED_AT: usize = std::mem::offset_of!(ArrayType, unsigned);

    /// A type of arrays of primitives, whose elements take `element_bytes` each and have no
    /// sign if they are `unsigned`.
    const fn of_primitives(name: &'static str, element_bytes: usize, unsigned: bool) -> Self {
        Self {
            kind: ObjectKind::Array,
            mirror: AtomicI32::new(0),
            name,
            element_bytes,
            references: false,
            unsigned,
            of_elements: OnceRef::new(),
            of_any_object: false,
            taken: ByClass::new(),
            taken_by_the_lot: ByClass::new(),
        }
    }

    /// A type of arrays of anything else: of references, if the name says so.
    fn of_others(name: &'static str) -> Self {
        Self {
            kind: ObjectKind::Array,
            mirror: AtomicI32::new(0),
            name,
            element_bytes: element_bytes(name),
            references: matches!(name.as_bytes().get(1), Some(b'L' | b'[')),
            unsigned: false,
            of_elements: OnceRef::new(),
            of_any_object: name == "[Ljava/lang/Object;",
            taken: ByClass::new(),
            taken_by_the_lot: ByClass::new(),
        }
    }

    /// The type of the name `type_name`. Those of arrays of primitives are known beforehand; any
    /// other is noted the first time an array of it is made.
    pub(crate) fn of(type_name: &str) -> &'static ArrayType {
        /// The types of arrays of references, by name.
        static OTHERS: LazyLock<DashMap<&'static str, &'static ArrayType>> =
            LazyLock::new(DashMap::default);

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

    /// The type of the arrays of primitives that `newarray` means by the number `atype`
    /// (JVMS §6.5): `None` for a number that means none.
    pub(crate) fn of_atype(atype: u8) -> Option<&'static ArrayType> {
        match atype {
            4 => Some(&BOOLEANS),
            5 => Some(&CHARS),
            6 => Some(&FLOATS),
            7 => Some(&DOUBLES),
            8 => Some(&BYTES),
            9 => Some(&SHORTS),
            10 => Some(&INTS),
            11 => Some(&LONGS),
            _ => None,
        }
    }

    /// The type of the arrays whose elements are of the class `class_name`, named as a constant
    /// names a class (JVMS §4.4.1): a class or an interface by its name, a class of arrays by
    /// its descriptor.
    pub(crate) fn of_class(class_name: &str) -> &'static ArrayType {
        if class_name.starts_with('[') {
            Self::of(&format!("[{class_name}"))
        } else {
            Self::of(&format!("[L{class_name};"))
        }
    }

    /// The type of the elements of an array of this type, where they are arrays themselves:
    /// `[I` for `[[I`, and `None` for `[I`. It is found by its name the first time, and kept.
    pub(crate) fn of_elements(&self) -> Option<&'static ArrayType> {
        let of_elements = &self.name[1..];
        of_elements
            .starts_with('[')
            .then(|| self.of_elements.get_or_init(|| Self::of(of_elements)))
    }

    /// The name of the type as a descriptor.
    pub(crate) fn name(&self) -> &'static str {
        self.name
    }

    /// The type of the elements as the name of the type has it, after its first `[`:
    /// `Ljava/lang/String;` for `[Ljava/lang/String;`, and `[I` for `[[I`.
    pub(crate) fn element_type_name(&self) -> &'static str {
        &self.name[1..]
    }

    /// Whether an array of this type takes every object there is as an element: its elements
    /// are of the class `Object`. Nothing of an object has to be looked at then.
    #[cfg_attr(optimized, inline(always))]
    pub(crate) fn takes_any_object(&self) -> bool {
        self.of_any_object
    }

    /// Whether an array of this type takes an object of the class `of_object` as an element,
    /// if that was kept.
    #[cfg_attr(optimized, inline(always))]
    pub(crate) fn takes(&self, of_object: ClassKey) -> Option<bool> {
        self.taken.get(of_object)
    }

    /// Keeps whether an array of this type takes an object of the class `of_object` as an
    /// element.
    pub(crate) fn keep_takes(&self, of_object: ClassKey, takes: bool) {
        self.taken.keep(of_object, takes);
    }

    /// Whether the elements of an array of this type are references: it is a type of arrays
    /// of objects or of arrays.
    pub(crate) fn holds_references(&self) -> bool {
        self.references
    }

    /// What tells this type from every other class.
    pub(crate) fn class_key(&self) -> ClassKey {
        ClassKey::Array(ptr::from_ref(self) as usize)
    }

    /// Whether an array of this type takes every element that an array of the type `of_other`
    /// can have, if that was kept.
    pub(crate) fn takes_all_of(&self, of_other: &ArrayType) -> Option<bool> {
        self.taken_by_the_lot.get(of_other.class_key())
    }

    /// Keeps whether an array of this type takes every element that an array of the type
    /// `of_other` can have.
    pub(crate) fn keep_takes_all_of(&self, of_other: &ArrayType, takes: bool) {
        self.taken_by_the_lot.keep(of_other.class_key(), takes);
    }

    /// What an array of this type with `length` elements takes of the heap ([`object_size`]).
    pub(crate) fn size_of(&self, length: usize) -> u64 {
        object_size::of_array(self.element_bytes as u64, length as u64)
    }
}

impl Array {
    /// Where an array has the number of bytes that its elements take together, and where
    /// its elements start, from where its block starts: for the code of the just-in-time
    /// compiler, which reads and writes an element where it is.
    pub(crate) const BYTES_AT: usize = std::mem::offset_of!(HeadOfArray, bytes);
    pub(crate) const ELEMENTS_AT: usize = HEAD_OF_ARRAY
        .size()
        .next_multiple_of(align_of::<AtomicU64>());

    pub fn new(type_name: &str, len: i32) -> Box<Self> {
        Self::of_type(ArrayType::of(type_name), len)
    }

    /// An array of the type `of` with `len` elements, each of them zero.
    pub(crate) fn of_type(of: &'static ArrayType, len: i32) -> Box<Self> {
        Self::zeroed(of, len as usize * of.element_bytes)
    }

    /// An array of the type `of` whose elements take `bytes` bytes together, each of them zero.
    fn zeroed(of: &'static ArrayType, bytes: usize) -> Box<Self> {
        let words = Self::words_of(bytes);
        let layout = block_of(HEAD_OF_ARRAY, words);
        // SAFETY: the block is not of size zero: it has what comes before the elements. It is
        // zeroed, so each of its words holds zero, and what comes before them is written
        // here: the array is whole. Its pointer is that of the block with the number of its
        // words, and the box frees the block by the layout of the array, which is the layout
        // the block was taken by.
        unsafe {
            // of memory the allocator hands out zeroed: an array of any length is made
            // without a write to its words, and takes its memory as it is written to
            let block = zeroed::block(layout);
            let array = Self::with_words(block.cast(), words).as_ptr();
            ptr::addr_of_mut!((*array).of).write(of);
            ptr::addr_of_mut!((*array).bytes).write(bytes);
            let array = Box::from_raw(array);
            debug_assert_eq!(alloc::Layout::for_value(&*array), layout);
            array
        }
    }

    /// How many words the elements of an array take that take `bytes` bytes together.
    fn words_of(bytes: usize) -> usize {
        bytes.div_ceil(size_of::<AtomicU64>())
    }

    /// The array at `object`, which is the block of one whose elements take `words` words.
    fn with_words(object: NonNull<()>, words: usize) -> NonNull<Self> {
        let block = ptr::slice_from_raw_parts_mut(object.as_ptr().cast::<AtomicU64>(), words);
        // the pointer of an array is that of its block with the number of its words, as
        // the pointer of the words alone would be
        // SAFETY: the pointer is not null, as `object` is not.
        unsafe { NonNull::new_unchecked(block as *mut Self) }
    }

    /// The array at `object`, with as many words as it says its elements take.
    ///
    /// # Safety
    ///
    /// `object` is where an array is.
    unsafe fn at(object: NonNull<()>) -> NonNull<Self> {
        // SAFETY: an array begins with what comes before its elements, by the contract of
        // this function.
        let bytes = unsafe { object.cast::<HeadOfArray>().as_ref().bytes };
        Self::with_words(object, Self::words_of(bytes))
    }

    /// What this array takes of the heap.
    pub(crate) fn size(&self) -> u64 {
        object_size::of_array(1, self.bytes as u64)
    }

    /// An array of the type `type_name` with an element for each of `array`.
    pub fn new_with_values(type_name: &str, array: &[i32]) -> Box<Self> {
        let new = Self::new(type_name, array.len() as i32);
        let size = new.of.element_bytes;
        for (index, value) in array.iter().enumerate() {
            new.store(index * size, size, *value as i64 as u64, BULK);
        }
        new
    }

    /// An array of the type `type_name` whose elements are `bytes`, as they lie in memory.
    pub(crate) fn new_with_bytes(type_name: &str, bytes: &[u8]) -> Box<Self> {
        let new = Self::zeroed(ArrayType::of(type_name), bytes.len());
        new.write(0, bytes);
        new
    }

    /// The array as atomics of the size of `A`: as many as there are whole ones in its bytes.
    ///
    /// The elements of an array are only ever got at as atomics of their own size, so the
    /// threads of a program that reads and writes them never get in each other's way. Bytes of
    /// an array that `Unsafe` reads and writes in another size while another thread writes them
    /// are a matter of the machine, as they are on HotSpot: one whole store or the other, on
    /// every machine this runs on.
    fn atoms<A: Atom>(&self) -> &[A] {
        // SAFETY: the words are at least `self.bytes` bytes that `self` owns, and the slice
        // borrows `self`. They are aligned for an `AtomicU64`, and so for any `Atom`, any bits
        // of whose bytes are a value of it. The words are atomics themselves: nothing reads or
        // writes them but through a shared reference to an atomic.
        unsafe {
            std::slice::from_raw_parts(self.words.as_ptr().cast::<A>(), self.bytes / A::BYTES)
        }
    }

    /// What the `size` bytes at `offset` hold, as [`Atom`] has it. `None` if they are not bytes
    /// of the array, or the size is that of no value.
    fn load(&self, offset: usize, size: usize, order: Ordering) -> Option<u64> {
        match size {
            1 => self.load_as::<AtomicU8>(offset, order),
            2 => self.load_as::<AtomicU16>(offset, order),
            4 => self.load_as::<AtomicU32>(offset, order),
            8 => self.load_as::<AtomicU64>(offset, order),
            _ => None,
        }
    }

    fn load_as<A: Atom>(&self, offset: usize, order: Ordering) -> Option<u64> {
        if offset % A::BYTES == 0 {
            return Some(self.atoms::<A>().get(offset / A::BYTES)?.get(order));
        }
        // not where a whole one lies: byte by byte
        let atoms = self.atoms::<AtomicU8>();
        let atoms = atoms.get(offset..offset.checked_add(A::BYTES)?)?;
        let mut bytes = [0; 8];
        for (byte, atom) in bytes.iter_mut().zip(atoms) {
            *byte = atom.load(order);
        }
        Some(A::of_bytes(&bytes[..A::BYTES]))
    }

    /// Sets the `size` bytes at `offset` to the lowest bytes of `value`. `None` if they are not
    /// bytes of the array, or the size is that of no value.
    fn store(&self, offset: usize, size: usize, value: u64, order: Ordering) -> Option<()> {
        match size {
            1 => self.store_as::<AtomicU8>(offset, value, order),
            2 => self.store_as::<AtomicU16>(offset, value, order),
            4 => self.store_as::<AtomicU32>(offset, value, order),
            8 => self.store_as::<AtomicU64>(offset, value, order),
            _ => None,
        }
    }

    fn store_as<A: Atom>(&self, offset: usize, value: u64, order: Ordering) -> Option<()> {
        if offset % A::BYTES == 0 {
            self.atoms::<A>().get(offset / A::BYTES)?.set(value, order);
            return Some(());
        }
        // not where a whole one lies: byte by byte
        let atoms = self.atoms::<AtomicU8>();
        let atoms = atoms.get(offset..offset.checked_add(A::BYTES)?)?;
        let mut bytes = [0; 8];
        A::to_bytes(value, &mut bytes[..A::BYTES]);
        for (byte, atom) in bytes.iter().zip(atoms) {
            atom.store(*byte, order);
        }
        Some(())
    }

    /// Sets the `size` bytes at `offset` to `new` if they hold `expected`, at once: returns what
    /// they held, and whether that was `expected`. `None` if they are not bytes of the array, or
    /// do not lie where a whole value of the size does: there is no doing it at once then.
    fn exchange(
        &self,
        offset: usize,
        size: usize,
        expected: u64,
        new: u64,
    ) -> Option<(u64, bool)> {
        match size {
            1 => self.exchange_as::<AtomicU8>(offset, expected, new),
            2 => self.exchange_as::<AtomicU16>(offset, expected, new),
            4 => self.exchange_as::<AtomicU32>(offset, expected, new),
            8 => self.exchange_as::<AtomicU64>(offset, expected, new),
            _ => None,
        }
    }

    fn exchange_as<A: Atom>(&self, offset: usize, expected: u64, new: u64) -> Option<(u64, bool)> {
        if offset % A::BYTES != 0 {
            return None;
        }
        let atom = self.atoms::<A>().get(offset / A::BYTES)?;
        Some(atom.exchange(expected, new, ELEMENT))
    }

    /// The value of `size` bytes that `held` is. A value of two bytes has no sign in an array
    /// of `char`.
    fn value(&self, held: u64, size: usize) -> Element {
        match size {
            1 => Element::Narrow(held as u8 as i8 as i32),
            2 if self.of.unsigned => Element::Narrow(held as u16 as i32),
            2 => Element::Narrow(held as u16 as i16 as i32),
            4 => Element::Narrow(held as u32 as i32),
            _ => Element::Wide(held as i64),
        }
    }

    /// The value of `size` bytes that `held` is, as the VM hands values about: one `i32`, or two
    /// for a value of eight bytes, the upper half first.
    fn chunks(&self, held: u64, size: usize) -> Vec<i32> {
        match self.value(held, size) {
            Element::Narrow(value) => vec![value],
            Element::Wide(value) => i64_to_vec(value),
        }
    }

    /// The element at `index`, for an instruction that loads one: `None` if the array has no
    /// such element.
    pub(crate) fn element(&self, index: i32) -> Option<Element> {
        let size = self.of.element_bytes;
        let offset = usize::try_from(index).ok()?.checked_mul(size)?;
        Some(self.value(self.load(offset, size, ELEMENT)?, size))
    }

    /// Whether the array has an element at `index`.
    pub(crate) fn has_element(&self, index: i32) -> bool {
        usize::try_from(index)
            .ok()
            .and_then(|index| index.checked_mul(self.of.element_bytes))
            .is_some_and(|offset| offset < self.bytes)
    }

    /// Sets the element at `index` to the lowest of the bytes of `word`, as many as an element
    /// takes, for an instruction that stores one: `None` if the array has no such element.
    pub(crate) fn set_element(&self, index: i32, word: u64) -> Option<()> {
        let size = self.of.element_bytes;
        let offset = usize::try_from(index).ok()?.checked_mul(size)?;
        self.store(offset, size, word, ELEMENT)
    }

    /// What `chunks` are to an [`Atom`] of `size` bytes: the reverse of [`chunks`](Self::chunks).
    fn value_of(chunks: &[i32], size: usize) -> Result<u64> {
        match (size, chunks) {
            (8, [_, _]) => Ok(vec_to_i64(chunks) as u64),
            (1 | 2 | 4, [value, ..]) => Ok(*value as u32 as u64),
            _ => Err(Error::new_execution(&format!(
                "{chunks:?} is no value of {size} bytes for an array"
            ))),
        }
    }

    pub fn get_value(&self, index: i32) -> Result<Vec<i32>> {
        let size = self.of.element_bytes;
        let offset = index as usize * size;

        self.get_value_by_raw_offset(offset, size)
    }

    /// What the `size` bytes at `offset` hold, in the lowest bytes of what is returned, for
    /// code that goes by an offset and not by an index. `None` if they are not bytes of the
    /// array, or the size is that of no value.
    pub(crate) fn load_at(&self, offset: usize, size: usize) -> Option<u64> {
        self.load(offset, size, ELEMENT)
    }

    /// Sets the `size` bytes at `offset` to the lowest bytes of `value`. `None` if they are
    /// not bytes of the array, or the size is that of no value.
    pub(crate) fn store_at(&self, offset: usize, size: usize, value: u64) -> Option<()> {
        self.store(offset, size, value, ELEMENT)
    }

    /// Sets the `size` bytes at `offset` to `new` if they hold `expected`, at once. Returns
    /// what they held, and whether they were set. `None` if they are not bytes of the array,
    /// or do not lie where a whole value of the size does.
    pub(crate) fn exchange_at(
        &self,
        offset: usize,
        size: usize,
        expected: u64,
        new: u64,
    ) -> Option<(u64, bool)> {
        self.exchange(offset, size, expected, new)
    }

    pub fn get_value_by_raw_offset(&self, offset: usize, size: usize) -> Result<Vec<i32>> {
        let held = self
            .load(offset, size, ELEMENT)
            .ok_or_else(|| self.out_of_bounds("get_value_by_raw_offset", offset, size))?;
        Ok(self.chunks(held, size))
    }

    pub fn set_value(&self, index: i32, value: Vec<i32>) -> Result<()> {
        let size = self.of.element_bytes;
        let offset = index as usize * size;

        self.set_array_value_by_raw_offset(offset, value, size)
    }

    pub fn set_array_value_by_raw_offset(
        &self,
        offset: usize,
        value: Vec<i32>,
        size: usize,
    ) -> Result<()> {
        let value = Self::value_of(&value, size)?;
        self.store(offset, size, value, ELEMENT)
            .ok_or_else(|| self.out_of_bounds("set_array_value_by_raw_offset", offset, size))
    }

    /// Sets the value of `size` bytes at `offset` to `new` if it is `expected`, at once, as a
    /// thread that compares and swaps expects it. Returns the value it was, and whether it was
    /// swapped.
    pub(crate) fn compare_and_exchange_by_raw_offset(
        &self,
        offset: usize,
        size: usize,
        expected: &[i32],
        new: &[i32],
    ) -> Result<(Vec<i32>, bool)> {
        let expected = Self::value_of(expected, size)?;
        let new = Self::value_of(new, size)?;
        let (held, swapped) = self.exchange(offset, size, expected, new).ok_or_else(|| {
            self.out_of_bounds("compare_and_exchange_by_raw_offset", offset, size)
        })?;
        Ok((self.chunks(held, size), swapped))
    }

    /// The error of `operation` on `size` bytes at `offset` that are not there to do it on.
    fn out_of_bounds(&self, operation: &str, offset: usize, size: usize) -> Error {
        Error::new_execution(&format!(
            "{operation}: no value of {size} bytes at offset {offset} of an array of {} bytes",
            self.bytes
        ))
    }

    /// The `len` bytes from `offset` on, as they lie in memory: a copy of them. `None` if they
    /// are not all bytes of the array.
    ///
    /// Whole elements are read as elements are, each at once.
    pub(crate) fn read(&self, offset: usize, len: usize) -> Option<Vec<u8>> {
        let end = offset.checked_add(len).filter(|end| *end <= self.bytes)?;
        let mut bytes = vec![0; len];
        match self.element_size_for(offset, len) {
            2 => self.read_as::<AtomicU16>(offset, end, &mut bytes),
            4 => self.read_as::<AtomicU32>(offset, end, &mut bytes),
            8 => self.read_as::<AtomicU64>(offset, end, &mut bytes),
            _ => self.read_as::<AtomicU8>(offset, end, &mut bytes),
        }
        Some(bytes)
    }

    fn read_as<A: Atom>(&self, offset: usize, end: usize, bytes: &mut [u8]) {
        let atoms = &self.atoms::<A>()[offset / A::BYTES..end / A::BYTES];
        for (atom, bytes) in atoms.iter().zip(bytes.chunks_exact_mut(A::BYTES)) {
            A::to_bytes(atom.get(BULK), bytes);
        }
    }

    /// Sets the bytes from `offset` on to `bytes`, as they lie in memory. `None`, with nothing
    /// written, if they are not all bytes of the array.
    ///
    /// Whole elements are written as elements are, each at once.
    pub(crate) fn write(&self, offset: usize, bytes: &[u8]) -> Option<()> {
        let end = offset
            .checked_add(bytes.len())
            .filter(|end| *end <= self.bytes)?;
        match self.element_size_for(offset, bytes.len()) {
            2 => self.write_as::<AtomicU16>(offset, end, bytes),
            4 => self.write_as::<AtomicU32>(offset, end, bytes),
            8 => self.write_as::<AtomicU64>(offset, end, bytes),
            _ => self.write_as::<AtomicU8>(offset, end, bytes),
        }
        Some(())
    }

    fn write_as<A: Atom>(&self, offset: usize, end: usize, bytes: &[u8]) {
        let atoms = &self.atoms::<A>()[offset / A::BYTES..end / A::BYTES];
        for (atom, bytes) in atoms.iter().zip(bytes.chunks_exact(A::BYTES)) {
            atom.set(A::of_bytes(bytes), BULK);
        }
    }

    /// The size bytes are copied in and out by, `len` of them from `offset` on: that of an
    /// element if they are whole elements, and one byte if they are not.
    fn element_size_for(&self, offset: usize, len: usize) -> usize {
        let size = self.of.element_bytes;
        if offset % size == 0 && len % size == 0 {
            size
        } else {
            1
        }
    }

    /// How many bytes the elements take together.
    pub(crate) fn byte_len(&self) -> usize {
        self.bytes
    }

    pub fn get_entire_value(&self) -> Vec<Vec<i32>> {
        let size = self.of.element_bytes;
        let mut result = Vec::new();
        for i in 0..self.bytes / size {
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
        let elements: &[AtomicU32] = if self.holds_references() {
            self.atoms()
        } else {
            &[]
        };
        elements.iter().map(|element| element.load(BULK) as i32)
    }

    pub fn get_length(&self) -> i32 {
        let length = self.bytes / self.of.element_bytes;
        length as i32
    }

    pub fn type_name(&self) -> &str {
        self.of.name
    }

    /// What this array has in common with every array of its type.
    pub(crate) fn array_type(&self) -> &'static ArrayType {
        self.of
    }

    /// What tells the type of this array from every other class.
    pub(crate) fn class_key(&self) -> ClassKey {
        self.of.class_key()
    }
}

impl Array {
    /// A copy of the array, with the same elements: what `Object.clone()` makes.
    pub(crate) fn copy(&self) -> Box<Self> {
        let copy = Self::zeroed(self.of, self.bytes);
        let copied = copy.copy_elements_from(0, self, 0, self.get_length() as usize);
        debug_assert!(copied.is_some(), "an array is as long as its copy");
        copy
    }

    /// Copies `length` elements of the array `from`, from the one at `from_index` on, to this
    /// array, from the one at `index` on. Each element is read and written at once, as an
    /// instruction reads and writes it, and goes from one array to the other with no memory
    /// taken in between.
    ///
    /// Where the two are one array, the elements are copied as if by way of another array:
    /// from the last one back, when those that are written lie after those that are read.
    ///
    /// `None`, with nothing copied, if one of the arrays has no such elements, or the elements
    /// of the two are not of one size.
    pub(crate) fn copy_elements_from(
        &self,
        index: usize,
        from: &Array,
        from_index: usize,
        length: usize,
    ) -> Option<()> {
        let size = self.of.element_bytes;
        if from.of.element_bytes != size {
            return None;
        }
        let backward = ptr::addr_eq(self, from) && index > from_index;
        match size {
            1 => self.copy_as::<AtomicU8>(index, from, from_index, length, backward),
            2 => self.copy_as::<AtomicU16>(index, from, from_index, length, backward),
            4 => self.copy_as::<AtomicU32>(index, from, from_index, length, backward),
            _ => self.copy_as::<AtomicU64>(index, from, from_index, length, backward),
        }
    }

    /// Copies references of the array `from`, from the one at `from_index` on, to this array,
    /// from the one at `index` on, one after the other, for as long as `takes` says of each
    /// that this array takes it, and `length` of them at the most. Returns how many it copied:
    /// those before the first that `takes` did not let by.
    ///
    /// It is for two arrays that are not one: the first reference is copied first.
    ///
    /// `None`, with nothing copied, if one of the arrays has no such elements, or has elements
    /// that are no references.
    pub(crate) fn copy_references_from(
        &self,
        index: usize,
        from: &Array,
        from_index: usize,
        length: usize,
        mut takes: impl FnMut(i32) -> bool,
    ) -> Option<usize> {
        if !self.holds_references() || !from.holds_references() {
            return None;
        }
        let to = self.atoms::<AtomicU32>();
        let to = to.get(index..index.checked_add(length)?)?;
        let from = from.atoms::<AtomicU32>();
        let from = from.get(from_index..from_index.checked_add(length)?)?;
        for (copied, (to, from)) in to.iter().zip(from).enumerate() {
            let reference = from.load(BULK);
            if !takes(reference as i32) {
                return Some(copied);
            }
            to.store(reference, BULK);
        }
        Some(length)
    }

    fn copy_as<A: Atom>(
        &self,
        index: usize,
        from: &Array,
        from_index: usize,
        length: usize,
        backward: bool,
    ) -> Option<()> {
        let to = self.atoms::<A>();
        let to = to.get(index..index.checked_add(length)?)?;
        let from = from.atoms::<A>();
        let from = from.get(from_index..from_index.checked_add(length)?)?;
        if backward {
            for (to, from) in to.iter().zip(from).rev() {
                to.set(from.get(BULK), BULK);
            }
        } else {
            for (to, from) in to.iter().zip(from) {
                to.set(from.get(BULK), BULK);
            }
        }
        Some(())
    }
}

/// What comes before the elements in the block of an [`Array`]: the fields of one, in their
/// order.
#[repr(C)]
struct HeadOfArray {
    of: &'static ArrayType,
    bytes: usize,
}

/// The layout of what comes before the elements in the block of an array.
const HEAD_OF_ARRAY: alloc::Layout = alloc::Layout::new::<HeadOfArray>();

/// What an object on the heap is: an instance of a class, or an array.
///
/// An object tells it itself, to whoever has no more than where the object is. What describes
/// an object comes first in it, the [`Layout`] of its class or its [`ArrayType`], and what
/// describes it says first which of the two it is:
///
/// ```text
///   where the object is ──▶ ┌──────────────┬────────
///                           │ described by │ ...          a JavaInstance, or an Array
///                           └──────┬───────┴────────
///                                  ▼
///                           ┌──────────────┬────────
///                           │ ObjectKind   │ ...          a Layout, or an ArrayType
///                           └──────────────┴────────
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(crate) enum ObjectKind {
    Instance = 1,
    Array = 2,
}

/// The kind of an instance, as the byte that a layout begins with: for the code of the
/// just-in-time compiler.
pub(crate) const KIND_OF_AN_INSTANCE: u8 = ObjectKind::Instance as u8;
/// The kind of an array, as the byte that a type of arrays begins with.
pub(crate) const KIND_OF_AN_ARRAY: u8 = ObjectKind::Array as u8;

impl ObjectKind {
    /// What the object at `object` is.
    ///
    /// # Safety
    ///
    /// `object` is where a [`JavaInstance`] or an [`Array`] is.
    unsafe fn of(object: NonNull<()>) -> Self {
        // SAFETY: both are laid out as C lays out a structure, and begin with a reference to
        // what describes them. A `Layout` and an `ArrayType` are laid out the same way, and
        // begin with their kind.
        unsafe { **object.cast::<&'static ObjectKind>().as_ref() }
    }
}

/// An object as the heap keeps it: where the object is, and nothing besides. It owns the
/// object, and frees it when it is dropped.
pub(crate) struct Block(NonNull<()>);

// SAFETY: a block is an instance or an array that it owns, and both may go to another thread.
unsafe impl Send for Block {}
// SAFETY: what a block lends is a shared reference to an instance or to an array, and both
// may be read and written by any number of threads.
unsafe impl Sync for Block {}

impl Block {
    /// The object, as what it is.
    pub(crate) fn value(&self) -> HeapValue<'_> {
        // SAFETY: the pointer is one a block was made of, and the block is borrowed for as
        // long as the value is.
        unsafe { Self::lend(self.0.as_ptr()) }
    }
}

impl From<Box<JavaInstance>> for Block {
    fn from(instance: Box<JavaInstance>) -> Self {
        Self(NonNull::from(Box::leak(instance)).cast())
    }
}

impl From<Box<Array>> for Block {
    fn from(array: Box<Array>) -> Self {
        Self(NonNull::from(Box::leak(array)).cast())
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: the pointer is of a box of an instance or of an array, as the object tells,
        // and nothing else owns the object.
        unsafe {
            match ObjectKind::of(self.0) {
                ObjectKind::Instance => drop(Box::from_raw(JavaInstance::at(self.0).as_ptr())),
                ObjectKind::Array => drop(Box::from_raw(Array::at(self.0).as_ptr())),
            }
        }
    }
}

// SAFETY: a block is one pointer, that of its object, which is not null. What it lends refers
// to the object, which is where it is until the block is dropped.
unsafe impl Kept for Block {
    type Lent<'a> = HeapValue<'a>;

    fn into_raw(self) -> *mut () {
        let object = self.0.as_ptr();
        std::mem::forget(self);
        object
    }

    unsafe fn from_raw(raw: *mut ()) -> Self {
        // SAFETY: `into_raw` made the pointer of a block, whose pointer is not null.
        Self(unsafe { NonNull::new_unchecked(raw) })
    }

    unsafe fn lend<'a>(raw: *mut ()) -> HeapValue<'a> {
        // SAFETY: `into_raw` made the pointer of a block, which is of an instance or of an
        // array, as the object tells. The caller sees to it that the object is there for `'a`.
        unsafe {
            let object = NonNull::new_unchecked(raw);
            match ObjectKind::of(object) {
                ObjectKind::Instance => HeapValue::Object(JavaInstance::at(object).as_ref()),
                ObjectKind::Array => HeapValue::Arr(Array::at(object).as_ref()),
            }
        }
    }
}

/// An object on the heap as what it is, lent by the heap for as long as a function of it has
/// the object in hand.
#[derive(Debug, Serialize, Clone, Copy)]
pub(crate) enum HeapValue<'a> {
    Object(&'a JavaInstance),
    Arr(&'a Array),
}

impl HeapValue<'_> {
    /// What the object takes of the heap, in bytes ([`object_size`]).
    pub(crate) fn size(self) -> u64 {
        match self {
            HeapValue::Object(instance) => instance.size(),
            HeapValue::Arr(array) => array.size(),
        }
    }

    /// What tells the class of the object from every other class.
    pub(crate) fn class_key(self) -> ClassKey {
        match self {
            HeapValue::Object(instance) => instance.class_key(),
            HeapValue::Arr(array) => array.class_key(),
        }
    }

    /// The `Class` object of the class of the object, kept by what describes the object: zero until
    /// it was asked for.
    pub(crate) fn mirror(self) -> &'static AtomicI32 {
        match self {
            HeapValue::Object(instance) => instance.layout.mirror(),
            HeapValue::Arr(array) => &array.of.mirror,
        }
    }

    /// A copy of the object, with the same fields or elements: what `Object.clone()` makes.
    pub(crate) fn copy(self) -> Block {
        match self {
            HeapValue::Object(instance) => instance.copy().into(),
            HeapValue::Arr(array) => array.copy().into(),
        }
    }
}

/// What tells the class of an object from every other class, for as long as the VM runs: where what
/// describes the object is. An object begins with that address. No class is ever unloaded, and no
/// type of arrays forgotten. It is at hand with the object, where the name of the class is a class
/// away, and a text to compare.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum ClassKey {
    /// Of an instance: where the [`Layout`] of its class is, one place for all its instances.
    Instance(usize),
    /// Of an array: where its [`ArrayType`] is kept, one place for all the arrays of the type.
    Array(usize),
}

impl ClassKey {
    /// How many of the last bits of an address say little of its place in a table: two things that
    /// describe objects are further from each other than this, so those that were made one after
    /// the other have places of their own.
    pub(crate) const BITS_BELOW_A_PLACE: u32 = 6;

    /// Of the instances that `layout` describes.
    pub(crate) fn of_layout(layout: &'static Layout) -> Self {
        ClassKey::Instance(ptr::from_ref(layout) as usize)
    }

    /// The address: what compiled code reads from the object, and compares.
    pub(crate) fn address(self) -> usize {
        let (ClassKey::Instance(address) | ClassKey::Array(address)) = self;
        address
    }

    /// Which place of a table with `places` places, a power of two, is that of the class. Others
    /// have the same one.
    pub(crate) fn place(self, places: usize) -> usize {
        (self.address() >> Self::BITS_BELOW_A_PLACE) % places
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
            assert_eq!(
                ArrayType::of(type_name).size_of(length),
                size,
                "{type_name}"
            );
            assert_eq!(
                HeapValue::Arr(&Array::new(type_name, length as i32)).size(),
                size,
                "{type_name}"
            );
        }
    }

    /// An instance of `Child`, which extends `Parent`; both declare a `name`.
    fn child() -> Box<JavaInstance> {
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
        assert_eq!(HeapValue::Object(&instance).size(), 40);
    }

    #[test]
    fn should_have_its_words_and_what_describes_it_where_generated_code_reads_them() {
        let of_a_point = layout(990_400, 24, &[("Point", &[("x", "I"), ("y", "J")])]);
        let instance = JavaInstance::new(of_a_point);
        let y = of_a_point.field("Point", "y").unwrap();
        instance.store(y.word, 0x1234_5678_9abc_def0).unwrap();
        let block = std::ptr::from_ref(&*instance).cast::<u8>();
        // SAFETY: the block of the instance, which is there to the end of the test: what
        // describes it first, a pointer, and then its words; and the layout, which has its
        // kind and the number of its words where it says.
        unsafe {
            let word = block.add(JavaInstance::WORDS_AT + 8 * y.word);
            assert_eq!(word.cast::<u64>().read(), 0x1234_5678_9abc_def0);

            let described_by = block.cast::<*const u8>().read();
            assert_eq!(described_by, std::ptr::from_ref(of_a_point).cast());
            let kind = described_by.add(Layout::KIND_AT).read();
            assert_eq!(kind, KIND_OF_AN_INSTANCE);
            assert_eq!(described_by as usize, instance.class_key().address());
            let words = described_by.add(Layout::WORDS_AT).cast::<usize>().read();
            assert_eq!(words, of_a_point.words());
            assert_eq!(words, 3);
        }
        // an array says another kind in the same place
        let array = Array::new_with_values("[I", &[1, 2]);
        let block = std::ptr::from_ref(&*array).cast::<*const u8>();
        // SAFETY: an array begins with a pointer to what describes it, as an instance does,
        // and that begins with its kind.
        let kind = unsafe { block.read().add(Layout::KIND_AT).read() };
        assert_ne!(kind, KIND_OF_AN_INSTANCE);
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
    fn should_set_a_word_only_if_it_holds_what_is_expected() {
        // by the word of a field, as code that knows the field by its offset does it
        let instance = child();
        assert_eq!(instance.field_word("Parent", "count"), Some(1));
        instance
            .set_field_value("Parent", "count", vec![-5])
            .unwrap();
        let minus_five = -5_i32 as u32 as u64;

        assert_eq!(instance.exchange(1, 4, 9), Some((minus_five, false)));
        assert_eq!(instance.load(1), Some(minus_five));
        assert_eq!(
            instance.exchange(1, minus_five, 9),
            Some((minus_five, true))
        );
        assert_eq!(
            instance.get_field_value("Parent", "count").unwrap(),
            vec![9]
        );

        // a long is all of its word
        assert_eq!(instance.field_word("Parent", "stamp"), Some(3));
        let (one, two) = ((1_i64 << 40) as u64, (-2_i64 << 40) as u64);
        instance.store(3, one).unwrap();
        assert_eq!(instance.exchange(3, 1, two), Some((one, false)));
        assert_eq!(instance.exchange(3, one, two), Some((one, true)));
        assert_eq!(
            instance.get_field_value("Parent", "stamp").unwrap(),
            i64_to_vec(-2 << 40)
        );

        // the header is no field, and there is no word behind the last one
        assert_eq!(instance.exchange(0, 0, 1), None);
        assert_eq!(instance.exchange(6, 0, 1), None);
    }

    #[test]
    fn should_read_write_and_exchange_the_bytes_of_an_array_at_an_offset() {
        let ints = Array::new("[I", 4);
        ints.store_at(4, 4, -7_i32 as u32 as u64).unwrap();
        assert_eq!(ints.load_at(4, 4), Some(-7_i32 as u32 as u64));
        assert_eq!(ints.get_value(1).unwrap(), vec![-7]);
        // only as many of the lowest bytes as the size
        ints.store_at(8, 4, 0x1_0000_0002).unwrap();
        assert_eq!(ints.get_value(2).unwrap(), vec![2]);

        assert_eq!(
            ints.exchange_at(4, 4, 1, 9),
            Some((-7_i32 as u32 as u64, false))
        );
        assert_eq!(
            ints.exchange_at(4, 4, -7_i32 as u32 as u64, 9),
            Some((-7_i32 as u32 as u64, true))
        );
        assert_eq!(ints.get_value(1).unwrap(), vec![9]);

        // a long over two elements, and a byte of one
        ints.store_at(8, 8, 0x0102_0304_0506_0708).unwrap();
        assert_eq!(ints.load_at(8, 8), Some(0x0102_0304_0506_0708));
        assert_eq!(
            ints.load_at(8, 1),
            Some(0x0102_0304_0506_0708_u64.to_ne_bytes()[0] as u64)
        );

        // what is not bytes of the array, and a size of no value
        assert_eq!(ints.load_at(16, 4), None);
        assert_eq!(ints.load_at(13, 4), None);
        assert_eq!(ints.store_at(16, 1, 1), None);
        assert_eq!(ints.exchange_at(16, 4, 0, 1), None);
        assert_eq!(ints.load_at(0, 3), None);
        // a value is exchanged at once only where a whole one of its size lies
        assert_eq!(ints.exchange_at(2, 4, 0, 1), None);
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
        let copy = instance.copy();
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
    fn should_begin_with_what_describes_it_and_that_with_its_kind() {
        // what `ObjectKind::of` reads: the first word of an object, and the first byte of
        // what that refers to
        assert_eq!(std::mem::offset_of!(JavaInstance, layout), 0);
        assert_eq!(std::mem::offset_of!(Array, of), 0);
        assert_eq!(std::mem::offset_of!(ArrayType, kind), 0);
        for type_name in ["[Z", "[C", "[J", "[Ljava/lang/Object;", "[[I"] {
            assert_eq!(ArrayType::of(type_name).kind, ObjectKind::Array);
        }
    }

    #[test]
    fn should_tell_what_an_object_is_by_where_it_is() {
        let instance = Block::from(child());
        assert!(matches!(
            instance.value(),
            HeapValue::Object(instance) if instance.klass_id() == 7
        ));
        // a class mirror is an instance like any other
        let of_class = layout(3, 16, &[("java/lang/Object", &[])]);
        let mirror = Block::from(JavaInstance::new_mirror(of_class, 9));
        assert!(matches!(
            mirror.value(),
            HeapValue::Object(mirror) if mirror.mirrored_klass_id() == Some(9)
        ));
        // an array of any type is an array, one without elements too
        for (type_name, length) in [("[Z", 1), ("[J", 4), ("[Ljava/lang/Object;", 0), ("[[I", 2)] {
            let array = Block::from(Array::new(type_name, length));
            assert!(
                matches!(
                    array.value(),
                    HeapValue::Arr(array)
                        if array.type_name() == type_name && array.get_length() == length
                ),
                "{type_name}"
            );
        }
    }

    #[test]
    fn should_have_an_object_back_from_its_pointer() {
        let raw = Block::from(Array::new_with_values("[I", &[1, 2, 3])).into_raw();
        assert!(!raw.is_null());

        // SAFETY: the pointer is of a block that is not had back before the value is done with.
        let lent = unsafe { Block::lend(raw) };
        assert!(matches!(lent, HeapValue::Arr(array) if array.get_length() == 3));
        // SAFETY: the pointer is of a block that was not had back, and nothing of it is in use.
        let back = unsafe { Block::from_raw(raw) };
        assert!(matches!(
            back.value(),
            HeapValue::Arr(array) if array.get_value(1).unwrap() == vec![2]
        ));

        let raw = Block::from(child()).into_raw();
        // SAFETY: as above.
        let back = unsafe { Block::from_raw(raw) };
        assert!(matches!(back.value(), HeapValue::Object(instance) if instance.klass_id() == 7));
    }

    #[test]
    fn should_copy_an_object_as_what_it_is() {
        let instance = child();
        instance
            .set_field_value("Parent", "count", vec![5])
            .unwrap();
        let copy = HeapValue::Object(&instance).copy();
        instance
            .set_field_value("Parent", "count", vec![6])
            .unwrap();
        let HeapValue::Object(copied) = copy.value() else {
            panic!("the copy of an instance is no instance");
        };
        assert_eq!(copied.klass_id(), 7);
        assert_eq!(copied.get_field_value("Parent", "count").unwrap(), vec![5]);

        let array = Array::new_with_values("[S", &[1, 2]);
        let copy = HeapValue::Arr(&array).copy();
        array.set_value(0, vec![9]).unwrap();
        let HeapValue::Arr(copied) = copy.value() else {
            panic!("the copy of an array is no array");
        };
        assert_eq!(copied.type_name(), "[S");
        assert_eq!(copied.get_entire_value(), vec![vec![1], vec![2]]);
        assert_eq!(copy.value().size(), HeapValue::Arr(&array).size());
        assert_eq!(copy.value().class_key(), array.class_key());
    }

    #[test]
    fn should_keep_an_instance_in_one_block_with_its_words_behind_its_layout() {
        for (of, words) in [
            (layout(1, 16, &[("java/lang/Object", &[])]), 1),
            (layout(2, 24, &[("Point", &[("x", "I"), ("y", "I")])]), 3),
            (child().layout, 6),
        ] {
            let instance = JavaInstance::new(of);
            assert_eq!(instance.words.len(), words);
            // the words begin where the reference to the layout ends, in the block of the
            // instance
            let block = std::ptr::from_ref(&*instance).cast::<u8>() as usize;
            assert_eq!(
                instance.words.as_ptr() as usize - block,
                size_of::<&'static Layout>()
            );
            // and the block is what the box of the instance frees it by
            assert_eq!(
                alloc::Layout::for_value(&*instance),
                block_of(HEAD_OF_INSTANCE, words)
            );
            assert_eq!(size_of_val(&*instance), 8 + 8 * words);
        }
    }

    #[test]
    fn should_find_an_instance_with_all_its_words_by_where_it_is() {
        let instance = child();
        instance
            .set_field_value("Child", "ratio", vec![1, 2])
            .unwrap();
        let object = NonNull::from(&*instance).cast::<()>();

        // SAFETY: an instance is there, for as long as `instance` is.
        let found = unsafe { JavaInstance::at(object).as_ref() };
        assert_eq!(found.klass_id(), 7);
        assert_eq!(found.words.len(), 6);
        assert_eq!(found.get_field_value("Child", "ratio").unwrap(), vec![1, 2]);
        // it has its last word and none after it, by any way to it
        assert!(found.load(5).is_some());
        assert!(found.load(6).is_none());

        // an instance with no field has its header and nothing else
        let plain = JavaInstance::new(layout(3, 16, &[("java/lang/Object", &[])]));
        let object = NonNull::from(&*plain).cast::<()>();
        // SAFETY: as above.
        let found = unsafe { JavaInstance::at(object).as_ref() };
        assert_eq!((found.klass_id(), found.words.len()), (3, 1));
        assert!(found.load(1).is_none());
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
        assert_eq!(mirror.copy().mirrored_klass_id(), Some(0));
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
    fn should_keep_what_a_type_of_arrays_takes_by_the_class_of_the_object() {
        // a type of its own for this test: the types are those of the whole process
        let shapes = ArrayType::of("[Ltest/taken/Shape;");
        let circle = ClassKey::Instance(0x7001);
        let text = ClassKey::Instance(0x7002);
        assert!(!shapes.takes_any_object());
        assert_eq!(shapes.takes(circle), None);

        shapes.keep_takes(circle, true);
        shapes.keep_takes(text, false);
        assert_eq!(shapes.takes(circle), Some(true));
        assert_eq!(shapes.takes(text), Some(false));
        // the answer is that of the type: the same from wherever the type is taken
        assert_eq!(
            Array::new("[Ltest/taken/Shape;", 1)
                .array_type()
                .takes(circle),
            Some(true)
        );
        // and of this type alone
        assert_eq!(ArrayType::of("[Ltest/taken/Square;").takes(circle), None);
        // an array as an element is of a class of its own
        let of_arrays = ArrayType::of("[[Ltest/taken/Shape;");
        let array_of_shapes = Array::new("[Ltest/taken/Shape;", 1).class_key();
        assert_eq!(of_arrays.takes(array_of_shapes), None);
        of_arrays.keep_takes(array_of_shapes, true);
        assert_eq!(of_arrays.takes(array_of_shapes), Some(true));
        assert_eq!(of_arrays.takes(circle), None);
    }

    #[test]
    fn should_keep_what_a_type_of_arrays_takes_by_the_lot_by_the_type_of_the_other_array() {
        // types of their own for this test: the types are those of the whole process
        let shapes = ArrayType::of("[Ltest/lot/Shape;");
        let circles = ArrayType::of("[Ltest/lot/Circle;");
        let texts = ArrayType::of("[Ltest/lot/Text;");
        assert_eq!(shapes.takes_all_of(circles), None);

        shapes.keep_takes_all_of(circles, true);
        shapes.keep_takes_all_of(texts, false);
        assert_eq!(shapes.takes_all_of(circles), Some(true));
        assert_eq!(shapes.takes_all_of(texts), Some(false));
        // of this type alone, and not the other way round
        assert_eq!(circles.takes_all_of(shapes), None);
        assert_eq!(texts.takes_all_of(circles), None);
        // and apart from what the type takes as one element
        assert_eq!(shapes.takes(circles.class_key()), None);
        shapes.keep_takes(texts.class_key(), true);
        assert_eq!(shapes.takes_all_of(texts), Some(false));
    }

    #[test]
    fn should_tell_a_type_of_arrays_of_references_from_one_of_primitives() {
        for type_name in ["[Ljava/lang/Object;", "[Ltest/lot/Shape;", "[[I", "[[[J"] {
            assert!(ArrayType::of(type_name).holds_references(), "{type_name}");
        }
        for type_name in ["[Z", "[B", "[S", "[C", "[I", "[F", "[J", "[D"] {
            assert!(!ArrayType::of(type_name).holds_references(), "{type_name}");
        }
        // one key for all the arrays of a type, and another for another type
        let ints = ArrayType::of("[I");
        assert_eq!(ints.class_key(), Array::new("[I", 3).class_key());
        assert_ne!(ints.class_key(), ArrayType::of("[F").class_key());
    }

    #[test]
    fn should_tell_a_type_of_arrays_that_takes_every_object() {
        assert!(ArrayType::of("[Ljava/lang/Object;").takes_any_object());
        // an array of arrays of objects takes arrays only, and an array of anything else
        // only what is of its class
        for type_name in [
            "[[Ljava/lang/Object;",
            "[Ljava/lang/String;",
            "[Ljava/lang/Objects;",
            "[I",
            "[[I",
        ] {
            assert!(!ArrayType::of(type_name).takes_any_object(), "{type_name}");
        }
    }

    #[test]
    fn should_tell_the_type_of_the_elements_by_its_name() {
        for (type_name, of_elements) in [
            ("[Ljava/lang/String;", "Ljava/lang/String;"),
            ("[[Ljava/lang/String;", "[Ljava/lang/String;"),
            ("[[I", "[I"),
            ("[J", "J"),
        ] {
            assert_eq!(ArrayType::of(type_name).element_type_name(), of_elements);
        }
    }

    #[test]
    fn should_tell_whether_an_array_has_an_element() {
        for (type_name, length) in [("[Ljava/lang/String;", 3), ("[J", 3), ("[B", 3), ("[C", 3)] {
            let array = Array::new(type_name, length);
            for index in 0..length {
                assert!(array.has_element(index), "{type_name} at {index}");
            }
            for index in [length, length + 1, -1, i32::MIN, i32::MAX] {
                assert!(!array.has_element(index), "{type_name} at {index}");
            }
        }
        // an array of no elements has none
        assert!(!Array::new("[Ljava/lang/Object;", 0).has_element(0));
        assert!(!Array::new("[B", 0).has_element(0));
    }

    #[test]
    fn should_tell_the_type_newarray_means_by_its_number() {
        // JVMS §6.5, newarray: T_BOOLEAN is 4, and so on to T_LONG, which is 11
        for (atype, type_name) in [
            (4, "[Z"),
            (5, "[C"),
            (6, "[F"),
            (7, "[D"),
            (8, "[B"),
            (9, "[S"),
            (10, "[I"),
            (11, "[J"),
        ] {
            let of = ArrayType::of_atype(atype).unwrap();
            assert_eq!(of.name(), type_name);
            // the same one that its name gives
            assert!(std::ptr::eq(of, ArrayType::of(type_name)));
        }
        for atype in [0, 3, 12, u8::MAX] {
            assert!(ArrayType::of_atype(atype).is_none(), "{atype}");
        }
    }

    #[test]
    fn should_tell_the_type_of_the_arrays_of_a_class_by_its_name() {
        for (class_name, type_name) in [
            ("java/lang/String", "[Ljava/lang/String;"),
            ("Shape", "[LShape;"),
            // a class of arrays is named by its descriptor
            ("[I", "[[I"),
            ("[Ljava/lang/String;", "[[Ljava/lang/String;"),
            ("[[D", "[[[D"),
        ] {
            let of = ArrayType::of_class(class_name);
            assert_eq!(of.name(), type_name);
            assert!(std::ptr::eq(of, ArrayType::of(type_name)));
            assert!(of.references);
        }
    }

    #[test]
    fn should_tell_the_type_of_the_elements_where_they_are_arrays() {
        let cube = ArrayType::of("[[[J");
        let square = cube.of_elements().unwrap();
        assert!(std::ptr::eq(square, ArrayType::of("[[J")));
        let row = square.of_elements().unwrap();
        assert!(std::ptr::eq(row, ArrayType::of("[J")));
        // its elements are no arrays
        assert!(row.of_elements().is_none());
        assert!(ArrayType::of("[Ljava/lang/String;").of_elements().is_none());
        // and it is the same one each time it is asked for
        assert!(std::ptr::eq(cube.of_elements().unwrap(), square));
        assert!(std::ptr::eq(
            ArrayType::of("[[Ljava/lang/String;").of_elements().unwrap(),
            ArrayType::of("[Ljava/lang/String;")
        ));
    }

    #[test]
    fn should_make_an_array_by_its_type_as_by_the_name_of_the_type() {
        for type_name in ["[Z", "[C", "[J", "[Ljava/lang/Object;", "[[I"] {
            let of = ArrayType::of(type_name);
            let by_type = Array::of_type(of, 7);
            let by_name = Array::new(type_name, 7);
            assert!(std::ptr::eq(by_type.of, by_name.of));
            assert_eq!(by_type.get_length(), 7);
            assert_eq!(by_type.byte_len(), by_name.byte_len());
            assert_eq!(by_type.class_key(), by_name.class_key());
            // each of its elements is zero
            assert_eq!(by_type.get_entire_value(), by_name.get_entire_value());
            assert_eq!(by_type.size(), by_name.size());
        }
    }

    #[test]
    fn should_keep_an_array_in_one_block_with_its_elements_behind_its_length() {
        // what comes before the elements is what `Array::at` reads it as
        assert_eq!(
            std::mem::offset_of!(Array, of),
            std::mem::offset_of!(HeadOfArray, of)
        );
        assert_eq!(
            std::mem::offset_of!(Array, bytes),
            std::mem::offset_of!(HeadOfArray, bytes)
        );
        for (type_name, length, words) in [
            ("[B", 0, 0),
            ("[B", 1, 1),
            ("[B", 8, 1),
            ("[B", 9, 2),
            ("[C", 5, 2),
            ("[I", 3, 2),
            ("[J", 3, 3),
            ("[Ljava/lang/Object;", 16, 8),
            ("[[D", 1, 1),
        ] {
            let array = Array::new(type_name, length);
            assert_eq!(array.words.len(), words, "{type_name}");
            // the elements begin where what comes before them ends, in the block of the array
            let block = std::ptr::from_ref(&*array).cast::<u8>() as usize;
            assert_eq!(
                array.words.as_ptr() as usize - block,
                size_of::<HeadOfArray>(),
                "{type_name}"
            );
            // and the block is what the box of the array frees it by
            assert_eq!(
                alloc::Layout::for_value(&*array),
                block_of(HEAD_OF_ARRAY, words),
                "{type_name}"
            );
            assert_eq!(
                size_of_val(&*array),
                size_of::<HeadOfArray>() + 8 * words,
                "{type_name}"
            );
        }
    }

    #[test]
    fn should_find_an_array_with_all_its_words_by_where_it_is() {
        for length in [0, 1, 7, 8, 9, 1000] {
            let array = Array::new("[B", length);
            if length > 0 {
                array.set_value(length - 1, vec![5]).unwrap();
            }
            let object = NonNull::from(&*array).cast::<()>();

            // SAFETY: an array is there, for as long as `array` is.
            let found = unsafe { Array::at(object).as_ref() };
            assert_eq!(found.get_length(), length);
            assert_eq!(found.words.len(), array.words.len());
            if length > 0 {
                assert_eq!(found.get_value(length - 1).unwrap(), vec![5]);
            }
            // it has no element past its last, by any way to it
            assert!(found.get_value(length).is_err());
        }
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
            assert_eq!(Array::new(type_name, 5).byte_len(), 5 * bytes);
            assert_eq!(Array::new(type_name, 5).get_length(), 5);
        }
    }

    #[test]
    fn should_read_an_element_of_any_type_as_it_was_written() {
        for (type_name, value) in [
            ("[Z", vec![1]),
            ("[B", vec![-128]),
            ("[C", vec![0xfffe]),
            ("[S", vec![-32768]),
            ("[I", vec![i32::MIN + 7]),
            ("[F", vec![f32::MIN.to_bits() as i32]),
            ("[J", vec![i32::MIN + 7, -9]),
            ("[D", vec![0x7ff0_0000, 1]),
            ("[Ljava/lang/Object;", vec![i32::MAX]),
        ] {
            let array = Array::new(type_name, 3);
            array.set_value(1, value.clone()).unwrap();
            assert_eq!(array.get_value(1).unwrap(), value, "{type_name}");
            // and its neighbours are as they were
            let zero = vec![0; value.len()];
            assert_eq!(array.get_value(0).unwrap(), zero, "{type_name}");
            assert_eq!(array.get_value(2).unwrap(), zero, "{type_name}");
            // there is no element past the last
            assert!(array.get_value(3).is_err(), "{type_name}");
            assert!(array.set_value(3, value).is_err(), "{type_name}");
        }
    }

    /// An instruction takes an element as one value and gives one, and they are what the rest
    /// of the VM takes and gives in chunks.
    #[test]
    fn should_load_and_store_an_element_as_one_value() {
        use Element::{Narrow, Wide};
        for (type_name, word, element, chunks) in [
            ("[Z", 1, Narrow(1), vec![1]),
            // the sign of a byte and of a short, and none for a char
            ("[B", 0x80, Narrow(-128), vec![-128]),
            ("[B", 0x1_7f, Narrow(127), vec![127]),
            ("[C", 0xfffe, Narrow(0xfffe), vec![0xfffe]),
            ("[S", 0x8000, Narrow(-32768), vec![-32768]),
            (
                "[I",
                (i32::MIN + 7) as u32 as u64,
                Narrow(i32::MIN + 7),
                vec![i32::MIN + 7],
            ),
            (
                "[F",
                f32::MIN.to_bits() as u64,
                Narrow(f32::MIN.to_bits() as i32),
                vec![f32::MIN.to_bits() as i32],
            ),
            (
                "[J",
                (i64::MIN + 9) as u64,
                Wide(i64::MIN + 9),
                i64_to_vec(i64::MIN + 9),
            ),
            (
                "[D",
                f64::MAX.to_bits(),
                Wide(f64::MAX.to_bits() as i64),
                i64_to_vec(f64::MAX.to_bits() as i64),
            ),
            (
                "[Ljava/lang/Object;",
                i32::MAX as u64,
                Narrow(i32::MAX),
                vec![i32::MAX],
            ),
            ("[[I", 77, Narrow(77), vec![77]),
        ] {
            let array = Array::new(type_name, 3);
            assert_eq!(array.set_element(1, word), Some(()), "{type_name}");
            assert_eq!(array.element(1), Some(element), "{type_name}");
            assert_eq!(array.get_value(1).unwrap(), chunks, "{type_name}");
            // and its neighbours are as they were
            let zero = if matches!(element, Wide(_)) {
                Wide(0)
            } else {
                Narrow(0)
            };
            assert_eq!(array.element(0), Some(zero), "{type_name}");
            assert_eq!(array.element(2), Some(zero), "{type_name}");
            // what is set in chunks is loaded as one value
            array.set_value(2, chunks).unwrap();
            assert_eq!(array.element(2), Some(element), "{type_name}");
        }
    }

    /// There is no element before the first or past the last, however the index would come out
    /// as an offset.
    #[test]
    fn should_have_no_element_out_of_its_bounds() {
        for type_name in ["[B", "[C", "[I", "[J", "[Ljava/lang/Object;"] {
            let array = Array::new(type_name, 3);
            for index in [3, 4, -1, -2, i32::MAX, i32::MIN, i32::MIN / 2, 0x2000_0000] {
                assert_eq!(array.element(index), None, "{type_name} at {index}");
                assert_eq!(array.set_element(index, 7), None, "{type_name} at {index}");
            }
            // and nothing was written by trying
            for index in 0..3 {
                assert_eq!(array.get_value(index).unwrap().iter().sum::<i32>(), 0);
            }
            let none = Array::new(type_name, 0);
            assert_eq!(none.element(0), None, "{type_name}");
            assert_eq!(none.set_element(0, 7), None, "{type_name}");
        }
    }

    #[test]
    fn should_make_an_array_of_any_length_with_every_element_zero() {
        for length in [0, 1, 7, 8, 9, 1000] {
            let array = Array::new("[B", length);
            assert_eq!(array.get_length(), length);
            assert_eq!(
                array.read(0, length as usize).unwrap(),
                vec![0; length as usize]
            );
        }
        let longs = Array::new("[J", 100_000);
        assert!(longs
            .get_entire_value()
            .iter()
            .all(|value| value == &[0, 0]));
    }

    #[test]
    fn should_have_its_elements_as_they_lie_in_memory() {
        let ints = Array::new_with_values("[I", &[1, -2, 0x0102_0304]);
        let bytes: Vec<u8> = [1i32, -2, 0x0102_0304]
            .iter()
            .flat_map(|value| value.to_ne_bytes())
            .collect();
        assert_eq!(ints.read(0, 12).unwrap(), bytes);
        // a part of them: whole elements, and bytes of them that are none
        assert_eq!(ints.read(4, 8).unwrap(), bytes[4..]);
        assert_eq!(ints.read(1, 9).unwrap(), bytes[1..10]);
        assert_eq!(ints.read(12, 0).unwrap(), Vec::<u8>::new());
        // nothing that is not all there
        assert!(ints.read(8, 5).is_none());
        assert!(ints.read(13, 0).is_none());
        assert!(ints.read(usize::MAX, 2).is_none());

        // and made of its bytes, it is what it was
        let copy = Array::new_with_bytes("[I", &bytes);
        assert_eq!(copy.get_entire_value(), ints.get_entire_value());
        let longs = Array::new_with_bytes("[J", &0x0102_0304_0506_0708_i64.to_ne_bytes());
        assert_eq!(longs.get_value(0).unwrap(), vec![0x0102_0304, 0x0506_0708]);
    }

    #[test]
    fn should_write_the_bytes_of_its_elements() {
        let shorts = Array::new_with_values("[S", &[1, 2, 3, 4]);
        // whole elements
        let two: Vec<u8> = [-5i16, 600]
            .iter()
            .flat_map(|value| value.to_ne_bytes())
            .collect();
        shorts.write(2, &two).unwrap();
        assert_eq!(
            shorts.get_entire_value(),
            vec![vec![1], vec![-5], vec![600], vec![4]]
        );
        // bytes that are no whole elements
        shorts.write(1, &[0xff, 0xff, 0xff]).unwrap();
        let mut bytes: Vec<u8> = [1i16, -5, 600, 4]
            .iter()
            .flat_map(|value| value.to_ne_bytes())
            .collect();
        bytes[1..4].fill(0xff);
        assert_eq!(shorts.read(0, 8).unwrap(), bytes);
        // nothing is written of what does not all fit
        assert!(shorts.write(6, &[9, 9, 9]).is_none());
        assert_eq!(shorts.read(0, 8).unwrap(), bytes);
    }

    #[test]
    fn should_read_and_write_a_value_of_another_size_than_its_elements() {
        // a long, an int and a short in an array of bytes, where a whole one of the size lies
        let bytes = Array::new("[B", 16);
        let long = 0x0102_0304_0506_0708_i64;
        bytes
            .set_array_value_by_raw_offset(8, i64_to_vec(long), 8)
            .unwrap();
        bytes.set_array_value_by_raw_offset(4, vec![-7], 4).unwrap();
        bytes.set_array_value_by_raw_offset(2, vec![-3], 2).unwrap();
        let mut memory = vec![0; 2];
        memory.extend((-3i16).to_ne_bytes());
        memory.extend((-7i32).to_ne_bytes());
        memory.extend(long.to_ne_bytes());
        assert_eq!(bytes.read(0, 16).unwrap(), memory);
        assert_eq!(
            bytes.get_value_by_raw_offset(8, 8).unwrap(),
            i64_to_vec(long)
        );
        assert_eq!(bytes.get_value_by_raw_offset(4, 4).unwrap(), vec![-7]);
        assert_eq!(bytes.get_value_by_raw_offset(2, 2).unwrap(), vec![-3]);

        // and where none does
        bytes
            .set_array_value_by_raw_offset(3, i64_to_vec(long), 8)
            .unwrap();
        assert_eq!(bytes.read(3, 8).unwrap(), long.to_ne_bytes());
        assert_eq!(
            bytes.get_value_by_raw_offset(3, 8).unwrap(),
            i64_to_vec(long)
        );
        bytes
            .set_array_value_by_raw_offset(13, vec![0x0a0b], 2)
            .unwrap();
        assert_eq!(bytes.get_value_by_raw_offset(13, 2).unwrap(), vec![0x0a0b]);

        // a byte of an int
        let ints = Array::new_with_values("[I", &[0x0102_0304]);
        let first = 0x0102_0304_i32.to_ne_bytes()[0] as i32;
        assert_eq!(ints.get_value_by_raw_offset(0, 1).unwrap(), vec![first]);

        // not past the end, and in no size a value has none of
        assert!(bytes.get_value_by_raw_offset(9, 8).is_err());
        assert!(bytes.get_value_by_raw_offset(16, 1).is_err());
        assert!(bytes.get_value_by_raw_offset(0, 3).is_err());
        assert!(bytes.set_array_value_by_raw_offset(15, vec![1], 2).is_err());
        assert!(Array::new("[B", 13).get_value_by_raw_offset(8, 8).is_err());
    }

    #[test]
    fn should_compare_and_swap_an_element() {
        for (type_name, size, held, new) in [
            ("[B", 1, vec![-1], vec![5]),
            ("[C", 2, vec![0xffff], vec![5]),
            ("[S", 2, vec![-1], vec![5]),
            ("[I", 4, vec![-1], vec![5]),
            ("[J", 8, vec![-1, 7], vec![5, -6]),
            ("[Ljava/lang/Object;", 4, vec![77], vec![0]),
        ] {
            let array = Array::new(type_name, 4);
            array.set_value(2, held.clone()).unwrap();
            let offset = 2 * size;

            // not swapped for a value it does not hold, which it tells
            let other = vec![3; held.len()];
            let (was, swapped) = array
                .compare_and_exchange_by_raw_offset(offset, size, &other, &new)
                .unwrap();
            assert_eq!((was, swapped), (held.clone(), false), "{type_name}");
            assert_eq!(array.get_value(2).unwrap(), held, "{type_name}");

            // swapped for the one it does hold
            let (was, swapped) = array
                .compare_and_exchange_by_raw_offset(offset, size, &held, &new)
                .unwrap();
            assert_eq!((was, swapped), (held, true), "{type_name}");
            assert_eq!(array.get_value(2).unwrap(), new, "{type_name}");
        }

        let ints = Array::new("[I", 2);
        // not where no whole value lies, nor past the end
        assert!(ints
            .compare_and_exchange_by_raw_offset(2, 4, &[0], &[1])
            .is_err());
        assert!(ints
            .compare_and_exchange_by_raw_offset(8, 4, &[0], &[1])
            .is_err());
        assert_eq!(ints.get_entire_value(), vec![vec![0], vec![0]]);
    }

    #[test]
    fn should_compare_and_swap_at_once_for_any_number_of_threads() {
        let array = Array::new("[I", 3);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..20_000 {
                        loop {
                            let held = array.get_value(1).unwrap();
                            let more = [held[0] + 1];
                            let (_, swapped) = array
                                .compare_and_exchange_by_raw_offset(4, 4, &held, &more)
                                .unwrap();
                            if swapped {
                                break;
                            }
                        }
                    }
                });
            }
        });
        // no count was lost, and none went into a neighbour
        assert_eq!(
            array.get_entire_value(),
            vec![vec![0], vec![80_000], vec![0]]
        );
    }

    #[test]
    fn should_write_an_element_without_a_care_for_its_neighbours() {
        // eight bytes of one word, each written by a thread of its own
        let array = Array::new("[B", 8);
        std::thread::scope(|scope| {
            for index in 0..8 {
                let array = &array;
                scope.spawn(move || {
                    for round in 0..20_000 {
                        let value = round % 100 + index;
                        array.set_value(index, vec![value]).unwrap();
                        assert_eq!(array.get_value(index).unwrap(), vec![value]);
                    }
                });
            }
        });
        let last = |index: i32| vec![99 + index];
        assert_eq!(
            array.get_entire_value(),
            (0..8).map(last).collect::<Vec<_>>()
        );
    }

    #[test]
    fn should_copy_an_array_with_its_elements() {
        let array = Array::new_with_values("[C", &[65, 66, 67]);
        let copy = array.copy();
        array.set_value(0, vec![90]).unwrap();

        assert_eq!(copy.type_name(), "[C");
        assert_eq!(copy.get_entire_value(), vec![vec![65], vec![66], vec![67]]);
        assert_eq!(array.get_value(0).unwrap(), vec![90]);
        assert_eq!(Array::new("[J", 0).copy().get_length(), 0);

        // of each size of element, with every byte of an element in use
        for (type_name, values) in [
            ("[B", vec![-128, -1, 127]),
            ("[S", vec![-32768, -1, 32767]),
            ("[I", vec![i32::MIN, -1, i32::MAX]),
            ("[Ljava/lang/Object;", vec![7, 0, 300_000]),
        ] {
            let array = Array::new_with_values(type_name, &values);
            let copy = array.copy();
            let copied: Vec<i32> = copy.get_entire_value().into_iter().flatten().collect();
            assert_eq!(copied, values, "{type_name}");
            assert_eq!(copy.type_name(), type_name);
        }
        let longs = Array::new("[J", 2);
        longs.set_element(0, 0x0102_0304_0506_0708).unwrap();
        longs.set_element(1, u64::MAX).unwrap();
        let copy = longs.copy();
        assert_eq!(copy.element(0), Some(Element::Wide(0x0102_0304_0506_0708)));
        assert_eq!(copy.element(1), Some(Element::Wide(-1)));
    }

    /// The elements of `array`, each as a number.
    fn numbers(array: &Array) -> Vec<i64> {
        (0..array.get_length())
            .map(|index| match array.element(index).unwrap() {
                Element::Narrow(value) => value as i64,
                Element::Wide(value) => value,
            })
            .collect()
    }

    /// An array of the type `type_name` whose elements are 1, 2, 3 and so on.
    fn numbered(type_name: &str, length: i32) -> Box<Array> {
        let array = Array::new(type_name, length);
        for index in 0..length {
            array.set_element(index, (index + 1) as u64).unwrap();
        }
        array
    }

    #[test]
    fn should_copy_elements_from_one_array_to_another() {
        for type_name in [
            "[Z",
            "[B",
            "[S",
            "[C",
            "[I",
            "[F",
            "[J",
            "[D",
            "[Ltest/Text;",
            "[[I",
        ] {
            let from = numbered(type_name, 6);
            let to = Array::new(type_name, 8);
            to.copy_elements_from(3, &from, 1, 4).unwrap();
            assert_eq!(numbers(&to), vec![0, 0, 0, 2, 3, 4, 5, 0], "{type_name}");
            assert_eq!(numbers(&from), vec![1, 2, 3, 4, 5, 6], "{type_name}");

            // all of them, one, and none, at the end of both as well
            let all = Array::new(type_name, 6);
            all.copy_elements_from(0, &from, 0, 6).unwrap();
            assert_eq!(numbers(&all), vec![1, 2, 3, 4, 5, 6], "{type_name}");
            to.copy_elements_from(7, &from, 5, 1).unwrap();
            to.copy_elements_from(8, &from, 6, 0).unwrap();
            to.copy_elements_from(0, &from, 3, 0).unwrap();
            assert_eq!(numbers(&to), vec![0, 0, 0, 2, 3, 4, 5, 6], "{type_name}");
        }
    }

    #[test]
    fn should_copy_the_elements_of_an_array_onto_itself_as_if_by_way_of_another() {
        for type_name in ["[B", "[C", "[I", "[J", "[Ljava/lang/Object;"] {
            // towards its end, by one and by more than there are between
            let up = numbered(type_name, 6);
            up.copy_elements_from(1, &up, 0, 5).unwrap();
            assert_eq!(numbers(&up), vec![1, 1, 2, 3, 4, 5], "{type_name}");
            let up = numbered(type_name, 6);
            up.copy_elements_from(4, &up, 0, 2).unwrap();
            assert_eq!(numbers(&up), vec![1, 2, 3, 4, 1, 2], "{type_name}");
            // towards its start
            let down = numbered(type_name, 6);
            down.copy_elements_from(0, &down, 1, 5).unwrap();
            assert_eq!(numbers(&down), vec![2, 3, 4, 5, 6, 6], "{type_name}");
            let down = numbered(type_name, 6);
            down.copy_elements_from(0, &down, 2, 4).unwrap();
            assert_eq!(numbers(&down), vec![3, 4, 5, 6, 5, 6], "{type_name}");
            // and where they are
            let same = numbered(type_name, 6);
            same.copy_elements_from(2, &same, 2, 3).unwrap();
            assert_eq!(numbers(&same), vec![1, 2, 3, 4, 5, 6], "{type_name}");
        }
    }

    #[test]
    fn should_copy_references_one_by_one_as_far_as_they_are_taken() {
        let from = Array::new_with_values("[Ljava/lang/Object;", &[11, 12, 0, 14, 15, 16]);
        let to = Array::new_with_values("[Ltest/Text;", &[1, 2, 3, 4, 5, 6, 7, 8]);

        // all of them
        let mut asked = Vec::new();
        let copied = to.copy_references_from(1, &from, 0, 6, |reference| {
            asked.push(reference);
            true
        });
        assert_eq!(copied, Some(6));
        assert_eq!(asked, vec![11, 12, 0, 14, 15, 16]);
        assert_eq!(numbers(&to), vec![1, 11, 12, 0, 14, 15, 16, 8]);

        // as far as the first that is not taken: those before it are copied, and no reference
        // after it is asked about
        let to = Array::new_with_values("[Ltest/Text;", &[1, 2, 3, 4, 5, 6, 7, 8]);
        let mut asked = Vec::new();
        let copied = to.copy_references_from(0, &from, 1, 5, |reference| {
            asked.push(reference);
            reference != 14
        });
        assert_eq!(copied, Some(2));
        assert_eq!(asked, vec![12, 0, 14]);
        assert_eq!(numbers(&to), vec![12, 0, 3, 4, 5, 6, 7, 8]);

        // the first is not taken, and none is asked for
        assert_eq!(to.copy_references_from(0, &from, 0, 6, |_| false), Some(0));
        assert_eq!(to.copy_references_from(8, &from, 6, 0, |_| false), Some(0));
        assert_eq!(numbers(&to), vec![12, 0, 3, 4, 5, 6, 7, 8]);
        assert_eq!(numbers(&from), vec![11, 12, 0, 14, 15, 16]);
    }

    #[test]
    fn should_copy_no_references_that_an_array_does_not_have() {
        let from = Array::new_with_values("[Ljava/lang/Object;", &[11, 12, 13]);
        let to = Array::new("[Ltest/Text;", 4);
        // past the end of either
        assert_eq!(to.copy_references_from(0, &from, 1, 3, |_| true), None);
        assert_eq!(to.copy_references_from(2, &from, 0, 3, |_| true), None);
        assert_eq!(
            to.copy_references_from(0, &from, usize::MAX, 2, |_| true),
            None
        );
        assert_eq!(
            to.copy_references_from(1, &from, 1, usize::MAX, |_| true),
            None
        );
        // of arrays whose elements are no references, whatever their size
        for primitives in ["[I", "[F", "[B", "[J"] {
            let other = numbered(primitives, 4);
            assert_eq!(to.copy_references_from(0, &other, 0, 1, |_| true), None);
            assert_eq!(other.copy_references_from(0, &from, 0, 1, |_| true), None);
            assert_eq!(numbers(&other), vec![1, 2, 3, 4]);
        }
        assert_eq!(numbers(&to), vec![0; 4]);
    }

    #[test]
    fn should_copy_no_elements_that_an_array_does_not_have() {
        let from = numbered("[I", 6);
        let to = Array::new("[I", 8);
        // past the end of the one that is read, and of the one that is written
        assert_eq!(to.copy_elements_from(0, &from, 3, 4), None);
        assert_eq!(to.copy_elements_from(0, &from, 7, 0), None);
        assert_eq!(to.copy_elements_from(5, &from, 0, 4), None);
        assert_eq!(to.copy_elements_from(9, &from, 0, 0), None);
        // so far that the last of them cannot be counted
        assert_eq!(to.copy_elements_from(usize::MAX, &from, 0, 2), None);
        assert_eq!(to.copy_elements_from(0, &from, usize::MAX, 2), None);
        assert_eq!(to.copy_elements_from(1, &from, 1, usize::MAX), None);
        assert_eq!(numbers(&to), vec![0; 8]);

        // elements of another size
        for other in ["[B", "[S", "[J"] {
            assert_eq!(
                Array::new(other, 8).copy_elements_from(0, &from, 0, 1),
                None
            );
            assert_eq!(to.copy_elements_from(0, &numbered(other, 8), 0, 1), None);
        }
        assert_eq!(numbers(&to), vec![0; 8]);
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
