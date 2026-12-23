use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::static_init::StaticInit;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::klass;
use crate::vm::jni::handles;
use crate::vm::jni::utils::{
    encode_method_id, resolve_method_id, set_pending_from_error, set_pending_internal_error,
};
use crate::vm::jni::{object_fields_impl, static_fields_impl};
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::system_native::object_offset::offset_utils::{
    declared_field_offset_by_refs, DeclaredField,
};
use jni_sys::{jboolean, jclass, jfieldID, jmethodID, jobject, JNIEnv};
use std::ptr::null_mut;

pub(super) extern "system" fn from_reflected_field(
    _env: *mut JNIEnv,
    reflected: jobject,
) -> jfieldID {
    match from_reflected_field_impl(handles::resolve(reflected)) {
        Ok(field) => field,
        Err(error) => {
            set_pending_from_error(&error, "Failed to convert reflected field");
            null_mut()
        }
    }
}

fn from_reflected_field_impl(reflected: i32) -> Result<jfieldID> {
    let class_ref = HEAP.get_object_field_value(reflected, "java/lang/reflect/Field", "clazz")?[0];
    let name_ref = HEAP.get_object_field_value(reflected, "java/lang/reflect/Field", "name")?[0];
    // like HotSpot, and like GetFieldID and GetStaticFieldID: a field set by this ID is not then
    // set again by the initializer of its class
    let class = klass(class_ref)?;
    StaticInit::initialize_java_class(&class)?;
    match declared_field_offset_by_refs(class_ref, name_ref)? {
        DeclaredField::Instance(offset) => Ok(object_fields_impl::encode_field_id(offset)),
        DeclaredField::Static(offset) => {
            Ok(static_fields_impl::encode_field_id(class_ref, offset))
        }
        DeclaredField::NotFound => Err(Error::new_execution(
            "Reflected field is missing from its declaring class",
        )),
    }
}

/// `is_static` is a byte, not the `bool` that `jni_sys` makes `jboolean`, as C may pass any
/// nonzero value for true, such as `(jboolean)(modifiers & ACC_STATIC)`.
pub(super) extern "system" fn to_reflected_field(
    _env: *mut JNIEnv,
    target: jclass,
    field_id: jfieldID,
    is_static: u8,
) -> jobject {
    // like HotSpot's `Reflection::new_field`, a new `Field` every time, as the caller may change it,
    // e.g. with `setAccessible`
    let result = if is_static != 0 {
        let (class_ref, offset) = static_fields_impl::decode_field_id(field_id);
        klass(class_ref).and_then(|class| {
            class
                .get_static_field_info_by_offset(offset)?
                .new_reflection_ref()
        })
    } else {
        klass(handles::resolve(target)).and_then(|class| {
            let (owner, name) =
                class.get_field_name_by_offset(object_fields_impl::decode_field_id(field_id))?;
            let owner = CLASSES.get(&owner)?;
            owner
                .field_info(&name)
                .ok_or_else(|| {
                    Error::new_execution("JNI field is missing from its declaring class")
                })?
                .new_reflection_ref()
        })
    };
    match result {
        Ok(reference) => handles::new_local(reference),
        Err(error) => {
            set_pending_from_error(&error, "Failed to create reflected field");
            null_mut()
        }
    }
}

pub(super) extern "system" fn from_reflected_method(
    _env: *mut JNIEnv,
    reflected: jobject,
) -> jmethodID {
    let reflected_ref = handles::resolve(reflected);
    let result = HEAP
        .get_instance_name(reflected_ref)
        .and_then(|class_name| {
            let declaring_class =
                HEAP.get_object_field_value(reflected_ref, &class_name, "clazz")?;
            let slot = HEAP.get_object_field_value(reflected_ref, &class_name, "slot")?;
            Ok(encode_method_id(declaring_class[0], slot[0] as usize) as jmethodID)
        });
    match result {
        Ok(method_id) => method_id,
        Err(error) => {
            set_pending_internal_error(&format!("Failed to convert reflected method: {error}"));
            null_mut()
        }
    }
}

pub(super) extern "system" fn to_reflected_method(
    _env: *mut JNIEnv,
    _clazz: jclass,
    method_id: jmethodID,
    _is_static: jboolean,
) -> jobject {
    let Some(method) = resolve_method_id(method_id) else {
        return null_mut();
    };
    match method.reflection_ref() {
        Ok(reference) => handles::new_local(reference),
        Err(error) => {
            set_pending_internal_error(&format!("Failed to create reflected method: {error}"));
            null_mut()
        }
    }
}
