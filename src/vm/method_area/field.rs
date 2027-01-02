use crate::vm::error::Result;
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::layout::{chunks, to_word, Kind};
use crate::vm::helper::{clazz_ref, default_value};
use crate::vm::method_area::asking_loader::for_class;
use crate::vm::method_area::primitives_helper::name_of_type;
use getset::{CopyGetters, Getters};
use jdescriptor::TypeDescriptor;
use once_cell::sync::OnceCell;
use std::sync::atomic::{AtomicU64, Ordering};

/// The flags of a field (JVMS §4.5) that the VM goes by.
const ACC_STATIC: u16 = 0x0008;
const ACC_VOLATILE: u16 = 0x0040;

#[derive(Debug, Getters, CopyGetters)]
pub(crate) struct FieldInfo {
    #[get = "pub"]
    type_descriptor: TypeDescriptor,
    #[get_copy = "pub"]
    flags: u16,

    reflection_ref: OnceCell<i32>,
    class_name: String,
    name: String,
    /// The generic signature of the field, present only when its declared type uses generics.
    signature: Option<String>,
    /// Raw `RuntimeVisibleAnnotations` bytes, as reflection hands them back to Java unchanged.
    annotations_raw: Option<Vec<u8>>,
}

/// The value of a static field: one word, as a field of an instance has one
/// ([`Layout`](crate::vm::heap::layout::Layout)), read, written and compared and swapped with
/// no lock. It holds an `int`, a `float`, a reference or anything smaller in its lower half, and
/// a `long` or a `double` in all of it.
#[derive(Debug)]
pub(crate) struct FieldValue {
    word: AtomicU64,
    kind: Kind,
    /// Whether the field is `volatile`.
    is_volatile: bool,
}

impl FieldValue {
    pub fn new(type_descriptor: TypeDescriptor) -> Result<Self> {
        // a field of a type that has no value is none: the default of every other is zero
        default_value(&type_descriptor)?;
        Ok(Self {
            word: AtomicU64::new(0),
            kind: Kind::of(&type_descriptor),
            is_volatile: false,
        })
    }

    /// The same, of a field that is `volatile` if `is_volatile` is set.
    pub(crate) fn of_a_volatile_field(mut self, is_volatile: bool) -> Self {
        self.is_volatile = is_volatile;
        self
    }

    /// Whether the field is `volatile`.
    #[cfg_attr(not(feature = "jit"), allow(dead_code))]
    pub(crate) fn is_volatile(&self) -> bool {
        self.is_volatile
    }

    /// What the word holds.
    pub(crate) fn kind(&self) -> Kind {
        self.kind
    }

    /// The word, for whoever goes by its [kind](Self::kind): an instruction that found its
    /// field once ([`FieldRefs`](crate::vm::method_area::field_refs::FieldRefs)).
    pub(crate) fn word(&self) -> u64 {
        self.word.load(Ordering::SeqCst)
    }

    /// Sets the word to `word`.
    pub(crate) fn set_word(&self, word: u64) {
        self.word.store(word, Ordering::SeqCst);
    }

    /// Where the word is in memory, for code of the just-in-time compiler that reads and
    /// writes it there: 64 bits, read and written as one step that no other thread gets into,
    /// as [`Self::word`] and [`Self::set_word`] do. It stays there for as long as the field
    /// is kept, which is as long as the VM runs for a field that an instruction has found
    /// ([`FieldRefs`](crate::vm::method_area::field_refs::FieldRefs)).
    pub(crate) fn word_at(&self) -> usize {
        self.word.as_ptr() as usize
    }

    /// Sets the field to `value`, which is the chunks [`raw_value`](Self::raw_value) gives.
    pub fn set_raw_value(&self, value: Vec<i32>) -> Result<()> {
        self.set_word(to_word(self.kind, &value));
        Ok(())
    }

    /// The value of the field: one chunk of 32 bits, or the two of a `long` or a `double`, the
    /// upper one first.
    pub fn raw_value(&self) -> Result<Vec<i32>> {
        Ok(chunks(self.kind, self.word()))
    }

    /// The value of a field of a reference type: the object it refers to, zero for none.
    pub(crate) fn reference(&self) -> Result<i32> {
        Ok(self.word() as u32 as i32)
    }

    /// Sets the field to `new` if it holds `expected`, as one step that no other thread gets
    /// between: a genuine compare-and-swap. Returns `(old_value, swapped)`. Using this instead of
    /// a separate [`Self::raw_value`] + [`Self::set_raw_value`] is what keeps
    /// `Unsafe.compareAndSet*` on a static field race-free (two threads cannot both observe the
    /// same old value and both store).
    pub fn compare_and_exchange(&self, expected: &[i32], new: &[i32]) -> Result<(Vec<i32>, bool)> {
        let exchanged = self.word.compare_exchange(
            to_word(self.kind, expected),
            to_word(self.kind, new),
            Ordering::SeqCst,
            Ordering::SeqCst,
        );
        Ok(match exchanged {
            Ok(old) => (chunks(self.kind, old), true),
            Err(old) => (chunks(self.kind, old), false),
        })
    }
}

impl FieldInfo {
    pub fn new(
        type_descriptor: TypeDescriptor,
        flags: u16,
        class_name: String,
        name: String,
        signature: Option<String>,
        annotations_raw: Option<Vec<u8>>,
    ) -> Self {
        Self {
            type_descriptor,
            flags,
            reflection_ref: OnceCell::new(),
            class_name,
            name,
            signature,
            annotations_raw,
        }
    }

    /// Whether the field is `volatile` (JVMS §4.5).
    pub(crate) fn is_volatile(&self) -> bool {
        self.flags & ACC_VOLATILE != 0
    }

    /// Whether the field is static.
    pub(crate) fn is_static(&self) -> bool {
        self.flags & ACC_STATIC != 0
    }

    /// The root `Field` of this field, if it has been made: an object only the VM holds.
    pub(crate) fn made_reflection_ref(&self) -> Option<i32> {
        self.reflection_ref.get().copied()
    }

    /// The root `Field` of this field, which `Class` hands out copies of.
    ///
    /// It is made before the cell is touched, not inside it: making it runs Java, and a thread
    /// that waited on the cell meanwhile could not be stopped for a garbage collection. If two
    /// threads make one at once, the first to finish wins and the other's is garbage.
    pub fn reflection_ref(&self) -> Result<i32> {
        if let Some(reference) = self.reflection_ref.get() {
            return Ok(*reference);
        }
        let made = self.init_reflection_ref()?;
        Ok(*self.reflection_ref.get_or_init(|| made))
    }

    fn init_reflection_ref(&self) -> Result<i32> {
        self.new_reflection_ref()
    }

    /// A new `Field` of this field, which nothing else holds, like the one HotSpot's
    /// `Reflection::new_field` makes for `ToReflectedField`.
    pub fn new_reflection_ref(&self) -> Result<i32> {
        for_class(&self.class_name, || self.construct_field())
    }

    /// Invokes
    /// ```java
    /// Field(Class<?> declaringClass,
    ///     String name,
    ///     Class<?> type,
    ///     int modifiers,
    ///     boolean trustedFinal,
    ///     int slot,
    ///     String signature,
    ///     byte[] annotations);
    /// ```
    fn construct_field(&self) -> Result<i32> {
        let declaring_class_ref = clazz_ref(&self.class_name)?;

        let name_ref = StringPoolHelper::get_string(&self.name)?;
        let descr = self.type_descriptor.to_string();
        let type_ref = clazz_ref(name_of_type(&descr))?;

        let modifiers = self.flags as i32;
        let trusted_final = 0; // we don't support this yet
        let slot = 0; // we don't support this yet
        let signature_ref = self
            .signature
            .as_deref()
            .map(StringPoolHelper::get_string)
            .transpose()?
            .unwrap_or(0);
        let annotations = self
            .annotations_raw
            .as_ref()
            .map(|annotations_raw| HEAP.create_byte_array(annotations_raw))
            .unwrap_or(0);

        let args = &[
            declaring_class_ref.into(),
            name_ref.into(),
            type_ref.into(),
            modifiers.into(),
            trusted_final.into(),
            slot.into(),
            signature_ref.into(),
            annotations.into(),
        ];

        let method_ref = Executor::invoke_args_constructor(
            "java/lang/reflect/Field",
            "<init>:(Ljava/lang/Class;Ljava/lang/String;Ljava/lang/Class;IZILjava/lang/String;[B)V",
            args,
            None
        )?;

        Ok(method_ref)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::helper::i64_to_vec;

    fn value_of(descriptor: &str) -> FieldValue {
        FieldValue::new(descriptor.parse().unwrap()).unwrap()
    }

    #[test]
    fn should_start_a_field_of_every_type_at_its_default() {
        for descriptor in ["Z", "B", "C", "S", "I", "F", "Ljava/lang/Object;", "[I"] {
            assert_eq!(value_of(descriptor).raw_value().unwrap(), vec![0]);
        }
        for descriptor in ["J", "D"] {
            assert_eq!(value_of(descriptor).raw_value().unwrap(), vec![0, 0]);
        }
        assert!(FieldValue::new("V".parse().unwrap()).is_err());
    }

    #[test]
    fn should_tell_what_its_word_holds() {
        assert_eq!(value_of("I").kind(), Kind::Narrow);
        assert_eq!(value_of("F").kind(), Kind::Narrow);
        assert_eq!(value_of("J").kind(), Kind::Wide);
        assert_eq!(value_of("D").kind(), Kind::Wide);
        assert_eq!(value_of("Ljava/lang/String;").kind(), Kind::Reference);
        assert_eq!(value_of("[[J").kind(), Kind::Reference);
    }

    #[test]
    fn should_keep_a_narrow_value_as_it_was_set() {
        let value = value_of("I");
        for chunk in [1, -1, i32::MIN, i32::MAX] {
            value.set_raw_value(vec![chunk]).unwrap();
            assert_eq!(value.raw_value().unwrap(), vec![chunk]);
            // an instruction reads it in the lower half of the word
            assert_eq!(value.word() as u32 as i32, chunk);
        }
    }

    #[test]
    fn should_keep_a_wide_value_as_it_was_set_the_upper_chunk_first() {
        let value = value_of("J");
        for long in [1, -1, i64::MIN, i64::MAX, 0x1_0000_0005, -5_000_000_000] {
            value.set_raw_value(i64_to_vec(long)).unwrap();
            assert_eq!(value.raw_value().unwrap(), i64_to_vec(long));
            assert_eq!(value.word() as i64, long);
        }
        value.set_word(0x0000_0002_0000_0003);
        assert_eq!(value.raw_value().unwrap(), vec![2, 3]);
    }

    #[test]
    fn should_give_what_a_field_of_a_reference_type_refers_to() {
        let value = value_of("Ljava/lang/Object;");
        assert_eq!(value.reference().unwrap(), 0);
        value.set_raw_value(vec![77]).unwrap();
        assert_eq!(value.reference().unwrap(), 77);
        value.set_word(78);
        assert_eq!(value.reference().unwrap(), 78);
    }

    #[test]
    fn should_set_a_value_only_if_it_is_the_one_expected() {
        let count = value_of("I");
        count.set_raw_value(vec![5]).unwrap();
        assert_eq!(
            count.compare_and_exchange(&[4], &[9]).unwrap(),
            (vec![5], false)
        );
        assert_eq!(count.raw_value().unwrap(), vec![5]);
        assert_eq!(
            count.compare_and_exchange(&[5], &[-9]).unwrap(),
            (vec![5], true)
        );
        assert_eq!(count.raw_value().unwrap(), vec![-9]);

        let stamp = value_of("J");
        let (one, two) = (i64_to_vec(1 << 40), i64_to_vec(2 << 40));
        stamp.set_raw_value(one.clone()).unwrap();
        // the upper halves differ, and the lower ones do not
        assert_eq!(
            stamp.compare_and_exchange(&i64_to_vec(1), &two).unwrap(),
            (one.clone(), false)
        );
        assert_eq!(stamp.compare_and_exchange(&one, &two).unwrap(), (one, true));
        assert_eq!(stamp.raw_value().unwrap(), two);
    }

    /// Threads that add to one field by comparing and swapping lose no step of one another.
    #[test]
    fn should_compare_and_swap_as_one_step() {
        let count = std::sync::Arc::new(value_of("I"));
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let count = std::sync::Arc::clone(&count);
                std::thread::spawn(move || {
                    for _ in 0..10_000 {
                        loop {
                            let old = count.raw_value().unwrap();
                            let (_, swapped) =
                                count.compare_and_exchange(&old, &[old[0] + 1]).unwrap();
                            if swapped {
                                break;
                            }
                        }
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(count.raw_value().unwrap(), vec![40_000]);
    }
}
