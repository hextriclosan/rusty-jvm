use crate::vm::error::Result;
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::{clazz_ref, default_value};
use getset::{CopyGetters, Getters};
use jdescriptor::TypeDescriptor;
use once_cell::sync::OnceCell;
use serde::Serialize;
use std::sync::RwLock;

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

#[derive(Debug, Serialize)]
pub(crate) struct FieldValue {
    value: RwLock<Vec<i32>>,
}

impl FieldValue {
    pub fn new(type_descriptor: TypeDescriptor) -> Result<Self> {
        let value = default_value(&type_descriptor)?;
        Ok(Self {
            value: RwLock::new(value),
        })
    }

    pub fn set_raw_value(&self, value: Vec<i32>) -> Result<()> {
        let mut guard = self.value.write()?;
        *guard = value;
        Ok(())
    }

    pub fn raw_value(&self) -> Result<Vec<i32>> {
        let guard = self.value.read()?;
        Ok(guard.clone())
    }

    /// The value of a field of a reference type: the object it refers to, zero for none.
    pub(crate) fn reference(&self) -> Result<i32> {
        Ok(self.value.read()?.first().copied().unwrap_or(0))
    }

    /// Atomically compares the raw value against `expected` and, if equal, stores `new` — all under
    /// a single write lock, so it is a genuine compare-and-swap. Returns `(old_value, swapped)`.
    /// Using this instead of a separate [`Self::raw_value`] + [`Self::set_raw_value`] is what keeps
    /// `Unsafe.compareAndSet*` on a static field race-free (two threads cannot both observe the same
    /// old value and both store).
    pub fn compare_and_exchange(&self, expected: &[i32], new: &[i32]) -> Result<(Vec<i32>, bool)> {
        let mut guard = self.value.write()?;
        let swapped = guard.as_slice() == expected;
        let old = guard.clone();
        if swapped {
            *guard = new.to_vec();
        }
        Ok((old, swapped))
    }
}

impl Clone for FieldValue {
    fn clone(&self) -> Self {
        Self {
            value: RwLock::new(self.value.read().unwrap().clone()),
        }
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
        self.construct_field()
    }

    /// A new `Field` of this field, which nothing else holds, like the one HotSpot's
    /// `Reflection::new_field` makes for `ToReflectedField`.
    pub fn new_reflection_ref(&self) -> Result<i32> {
        self.construct_field()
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
        let type_ref = clazz_ref(&descr)?;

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
