use crate::vm::execution_engine::executor::Executor;
use crate::vm::heap::heap::HEAP;
use crate::vm::jni::handles;
use crate::vm::jni::jni_invoke::jni_invoke;
use crate::vm::jni::jni_value::JNIValue;
use crate::vm::jni::utils::{
    get_instance_method_id_impl, resolve_method_id, set_pending_internal_error,
    set_pending_null_receiver_exception, transform_args_to_vec,
};
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::lookup;
use crate::vm::stack::stack_value::StackValueKind;
use jni_sys::{
    jboolean, jbyte, jchar, jclass, jdouble, jfloat, jint, jlong, jmethodID, jobject, jshort,
    jvalue, JNIEnv,
};
use std::ffi::c_char;
use std::sync::Arc;

pub(super) extern "system" fn get_method_id(
    _env: *mut JNIEnv,
    clazz: jclass,
    name: *const c_char,
    sig: *const c_char,
) -> jmethodID {
    get_instance_method_id_impl(clazz, name, sig)
}

macro_rules! call_method_a_impl {
    ($name:ident, $jni_ty:ty) => {
        pub(super) extern "system" fn $name(
            _env: *mut JNIEnv,
            this: jobject,
            method_id: jmethodID,
            args: *const jvalue,
        ) -> $jni_ty {
            match resolve_method_id(method_id) {
                Some(method) => call_method(this, &method, &transform_args_to_vec(&method, args)),
                None => Default::default(),
            }
        }
    };
}
call_method_a_impl!(call_object_method_a, jobject);
call_method_a_impl!(call_boolean_method_a, jboolean);
call_method_a_impl!(call_byte_method_a, jbyte);
call_method_a_impl!(call_char_method_a, jchar);
call_method_a_impl!(call_short_method_a, jshort);
call_method_a_impl!(call_int_method_a, jint);
call_method_a_impl!(call_long_method_a, jlong);
call_method_a_impl!(call_float_method_a, jfloat);
call_method_a_impl!(call_double_method_a, jdouble);
call_method_a_impl!(call_void_method_a, ());

/// Calls `method` on `this` like HotSpot's `jni_invoke_nonstatic` does for `Call<Type>Method`: the
/// implementation in the class of `this` runs, unless nothing can override `method`, which then
/// runs itself, as a private method has to.
pub(super) fn call_method<T: JNIValue>(
    this: jobject,
    method: &Arc<JavaMethod>,
    arguments: &[StackValueKind],
) -> T {
    let this_ref = handles::resolve(this);
    if this_ref == 0 {
        set_pending_null_receiver_exception();
        return T::default();
    }
    if method.is_never_overridden() {
        return invoke(this_ref, method, arguments);
    }

    // Perform virtual dispatch: find the concrete implementation in the actual instance's
    // class hierarchy (handles interface methods, abstract methods, and overridden methods).
    let instance_name = HEAP
        .get_instance_name(this_ref)
        .expect("Failed to get instance name from reference");
    let name_signature = method.name_signature();
    match lookup::lookup_instance_method(&instance_name, name_signature) {
        Ok(Some(implementation)) => invoke(this_ref, &implementation, arguments),
        Ok(None) => {
            set_pending_internal_error(&format!(
                "Failed to find implementation of {name_signature} for {instance_name}"
            ));
            T::default()
        }
        Err(error) => {
            set_pending_internal_error(&format!(
                "Failed to find implementation of {name_signature} for {instance_name}: {error}"
            ));
            T::default()
        }
    }
}

macro_rules! call_non_virtual_method_a_impl {
    ($name:ident, $jni_ty:ty) => {
        pub(super) extern "system" fn $name(
            _env: *mut JNIEnv,
            this: jobject,
            _target: jclass,
            method_id: jmethodID,
            args: *const jvalue,
        ) -> $jni_ty {
            match resolve_method_id(method_id) {
                Some(method) => {
                    call_non_virtual_method(this, &method, &transform_args_to_vec(&method, args))
                }
                None => Default::default(),
            }
        }
    };
}
call_non_virtual_method_a_impl!(call_non_virtual_object_method_a, jobject);
call_non_virtual_method_a_impl!(call_non_virtual_boolean_method_a, jboolean);
call_non_virtual_method_a_impl!(call_non_virtual_byte_method_a, jbyte);
call_non_virtual_method_a_impl!(call_non_virtual_char_method_a, jchar);
call_non_virtual_method_a_impl!(call_non_virtual_short_method_a, jshort);
call_non_virtual_method_a_impl!(call_non_virtual_int_method_a, jint);
call_non_virtual_method_a_impl!(call_non_virtual_long_method_a, jlong);
call_non_virtual_method_a_impl!(call_non_virtual_float_method_a, jfloat);
call_non_virtual_method_a_impl!(call_non_virtual_double_method_a, jdouble);
call_non_virtual_method_a_impl!(call_non_virtual_void_method_a, ());

/// Calls `method` itself on `this` like HotSpot's `jni_invoke_nonstatic` does for
/// `CallNonvirtual<Type>Method`, which ignores the class it is given, as the method ID already
/// names the method, inherited or not.
pub(super) fn call_non_virtual_method<T: JNIValue>(
    this: jobject,
    method: &Arc<JavaMethod>,
    arguments: &[StackValueKind],
) -> T {
    let this_ref = handles::resolve(this);
    if this_ref == 0 {
        set_pending_null_receiver_exception();
        return T::default();
    }
    invoke(this_ref, method, arguments)
}

fn invoke<T: JNIValue>(this_ref: i32, method: &JavaMethod, arguments: &[StackValueKind]) -> T {
    let context = format!("{}.{}", method.class_name(), method.name_signature());
    let result = Executor::invoke_non_static_method(
        method.class_name(),
        method.name_signature(),
        this_ref,
        arguments,
    );
    jni_invoke(result, &context)
}
