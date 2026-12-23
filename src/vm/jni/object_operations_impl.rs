use crate::vm::error::Result;
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::static_init::StaticInit;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::{clazz_ref, klass};
use crate::vm::jni::handles;
use crate::vm::jni::jni_invoke::jni_invoke_scalar;
use crate::vm::jni::utils::{
    resolve_method_id, set_pending_from_error, set_pending_illegal_access_exception,
    set_pending_instantiation_exception, set_pending_internal_error,
    set_pending_null_pointer_exception, transform_args_to_vec,
};
use crate::vm::method_area::instance_checker::InstanceChecker;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::method_area::with_method_area;
use crate::vm::stack::stack_value::StackValueKind;
use crate::vm::system_native::class::class_is_instance;
use jclassmodel::modifiers::ClassModifier;
use jni_sys::{jboolean, jclass, jmethodID, jobject, jobjectRefType, jvalue, JNIEnv};
use std::ptr::null_mut;

pub(super) extern "system" fn get_object_class(_env: *mut JNIEnv, obj: jobject) -> jclass {
    let obj_ref = handles::resolve(obj);
    if obj_ref == 0 {
        set_pending_null_pointer_exception("Object is null");
        return null_mut();
    }
    let instance_name = HEAP
        .get_instance_name(obj_ref)
        .expect("Failed to get instance name from reference");
    handles::new_local(
        clazz_ref(&instance_name).expect("Failed to get class reference from instance name"),
    )
}

/// Whether the two references are to the same object, or both to none: a weak global reference
/// whose object is gone is the same as null.
pub(super) extern "system" fn is_same_object(
    _env: *mut JNIEnv,
    first: jobject,
    second: jobject,
) -> jboolean {
    (handles::resolve(first) == handles::resolve(second)) as jboolean
}

pub(super) extern "system" fn get_object_ref_type(
    _env: *mut JNIEnv,
    object: jobject,
) -> jobjectRefType {
    handles::ref_type(object)
}

pub(super) extern "system" fn is_instance_of(
    _env: *mut JNIEnv,
    obj: jobject,
    clazz: jclass,
) -> jboolean {
    let obj_ref = handles::resolve(obj);
    if obj_ref == 0 {
        return true as jboolean;
    }

    match class_is_instance(handles::resolve(clazz), obj_ref) {
        Ok(matches) => matches as jboolean,
        Err(error) => {
            set_pending_internal_error(&format!("Failed to check object instance: {error}"));
            false as jboolean
        }
    }
}

pub(super) extern "system" fn is_virtual_thread(_env: *mut JNIEnv, thread: jobject) -> jboolean {
    let thread_ref = handles::resolve(thread);
    if thread_ref == 0 {
        return false as jboolean;
    }

    match HEAP.get_instance_name(thread_ref).and_then(|class_name| {
        InstanceChecker::checkcast(&class_name, "java/lang/BaseVirtualThread")
    }) {
        Ok(is_virtual) => is_virtual as jboolean,
        Err(error) => {
            set_pending_internal_error(&format!("Failed to inspect thread type: {error}"));
            false as jboolean
        }
    }
}

pub(super) extern "system" fn alloc_object(_env: *mut JNIEnv, clazz: jclass) -> jobject {
    let class_ref = handles::resolve(clazz);
    if class_ref == 0 {
        set_pending_null_pointer_exception("Class is null");
        return null_mut();
    }

    match alloc_object_impl(class_ref) {
        Ok(obj_ref) => handles::new_local(obj_ref),
        Err(error) => {
            set_pending_from_error(&error, "Failed to allocate object");
            null_mut()
        }
    }
}

/// Returns `0` with an exception pending when the class cannot be instantiated, like HotSpot's
/// `check_valid_for_instantiation`.
fn alloc_object_impl(clazz_ref: i32) -> Result<i32> {
    let target = klass(clazz_ref)?;
    // Primitive and array classes are synthetic and carry the `Abstract` modifier too.
    if target
        .class_modifiers()
        .intersects(ClassModifier::Interface | ClassModifier::Abstract)
    {
        set_pending_instantiation_exception(target.external_name());
        return Ok(0);
    }
    if target.this_class_name() == "java/lang/Class" {
        set_pending_illegal_access_exception(target.external_name());
        return Ok(0);
    }

    StaticInit::initialize_java_class(&target)?;
    let instance = with_method_area(|method_area| {
        method_area.create_instance_with_default_fields(target.this_class_name())
    })?;
    Ok(HEAP.create_instance(instance))
}

pub(super) extern "system" fn new_object_a(
    env: *mut JNIEnv,
    clazz: jclass,
    method_id: jmethodID,
    args: *const jvalue,
) -> jobject {
    match resolve_method_id(method_id) {
        Some(constructor) => new_object(
            env,
            clazz,
            &constructor,
            &transform_args_to_vec(&constructor, args),
        ),
        None => null_mut(),
    }
}

/// Allocates like [`alloc_object`] and then runs `constructor` on the new object, like HotSpot's
/// `NewObjectA`.
pub(super) fn new_object(
    env: *mut JNIEnv,
    clazz: jclass,
    constructor: &JavaMethod,
    arguments: &[StackValueKind],
) -> jobject {
    let obj = alloc_object(env, clazz);
    if obj.is_null() {
        return null_mut();
    }

    let context = format!(
        "{}.{}",
        constructor.class_name(),
        constructor.name_signature()
    );
    let result = Executor::invoke_non_static_method(
        constructor.class_name(),
        constructor.name_signature(),
        handles::resolve(obj),
        arguments,
    );
    match result {
        Ok(_) => obj,
        Err(error) => {
            // the object is given up, and so is the reference `alloc_object` made to it
            handles::delete_local(obj);
            jni_invoke_scalar(Err(error), &context)
        }
    }
}
