use crate::vm::error::Result;
use crate::vm::execution_engine::executor::Executor;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::{i64_to_vec, vec_to_i64};
use crate::vm::method_area::java_class::JavaClass;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::known_field::KnownField;
use crate::vm::method_area::loaded_classes::CLASSES;
use getset::CopyGetters;
use std::sync::Arc;

const RESOLVED_METHOD_NAME: &str = "java/lang/invoke/ResolvedMethodName";

static VMHOLDER: KnownField = KnownField::new(RESOLVED_METHOD_NAME, "vmholder");
static VMTARGET: KnownField = KnownField::new(RESOLVED_METHOD_NAME, "vmtarget");

#[derive(Debug, CopyGetters)]
#[get_copy = "pub"]
pub struct ResolvedMethodName {
    resolved_method_name_ref: i32,
    vmholder: i32,
    vmtarget: i64,
}

impl ResolvedMethodName {
    pub fn new_create_instance(vmholder: i32, vmtarget: i64) -> Result<Self> {
        let resolved_method_name_ref = Executor::invoke_default_constructor(RESOLVED_METHOD_NAME)?;
        Ok(Self {
            resolved_method_name_ref,
            vmholder,
            vmtarget,
        })
    }

    /// The method the `ResolvedMethodName` that `resolved_method_name_ref` refers to stands
    /// for, with the class that declares it: the class its `vmholder` mirrors, and the method
    /// its `vmtarget` numbers there. Both are read by where they are in the object, with no
    /// name looked up.
    ///
    /// The class and the method are given where they are: a class is never unloaded, so they
    /// are there for as long as the VM runs, and a call takes no count on them.
    pub(crate) fn method_of(
        resolved_method_name_ref: i32,
    ) -> Result<(&'static Arc<JavaClass>, &'static Arc<JavaMethod>)> {
        let holder_id = HEAP.get_mirror_klass_id(VMHOLDER.reference(resolved_method_name_ref)?)?;
        let holder = CLASSES.by_id(holder_id)?;
        let method = holder.method_by_index(VMTARGET.long(resolved_method_name_ref)?)?;
        Ok((holder, method))
    }

    pub fn new_load_by_ref(resolved_method_name_ref: i32) -> Result<Self> {
        let vmholder = load_vmholder(resolved_method_name_ref)?;
        let vmtarget = load_vmtarget(resolved_method_name_ref)?;
        Ok(Self {
            resolved_method_name_ref,
            vmholder,
            vmtarget,
        })
    }

    /// Writes to the underlying java instance the values of vmholder and vmtarget:
    /// - vmholder = methodName.clazz;
    /// - vmtarget = ref to the target method's vtable (Method* in HotSpot), index in the IndexMap in our case
    pub fn propagate_all(&self) -> Result<()> {
        self.propagate_vmholder()?;
        self.propagate_vmtarget()?;
        Ok(())
    }

    fn propagate_vmholder(&self) -> Result<()> {
        HEAP.set_object_field_value(
            self.resolved_method_name_ref,
            RESOLVED_METHOD_NAME,
            "vmholder",
            vec![self.vmholder],
        )
    }

    fn propagate_vmtarget(&self) -> Result<()> {
        HEAP.set_object_field_value(
            self.resolved_method_name_ref,
            RESOLVED_METHOD_NAME,
            "vmtarget",
            i64_to_vec(self.vmtarget),
        )
    }
}

fn load_vmholder(resolved_method_name_ref: i32) -> Result<i32> {
    let vmholder_class_ref =
        HEAP.get_object_field_value(resolved_method_name_ref, RESOLVED_METHOD_NAME, "vmholder")?
            [0];
    Ok(vmholder_class_ref)
}

fn load_vmtarget(resolved_method_name_ref: i32) -> Result<i64> {
    let vmtarget_raw =
        HEAP.get_object_field_value(resolved_method_name_ref, RESOLVED_METHOD_NAME, "vmtarget")?;
    Ok(vec_to_i64(&vmtarget_raw))
}
