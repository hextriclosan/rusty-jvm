use crate::vm::execution_engine::executor::Executor;
use crate::vm::jni::jni_invoke::jni_invoke;
use crate::vm::jni::jni_value::JNIValue;
use crate::vm::jni::utils::{get_static_method_id_impl, resolve_method_id, transform_args_to_vec};
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::stack::stack_value::StackValueKind;
use jni_sys::{
    jboolean, jbyte, jchar, jclass, jdouble, jfloat, jint, jlong, jmethodID, jobject, jshort,
    jvalue, JNIEnv,
};
use std::ffi::c_char;
use std::sync::Arc;

pub(super) extern "system" fn get_static_method_id(
    _env: *mut JNIEnv,
    clazz: jclass,
    name: *const c_char,
    sig: *const c_char,
) -> jmethodID {
    get_static_method_id_impl(clazz, name, sig)
}

macro_rules! get_static_method_a_impl {
    ($name:ident, $jni_ty:ty) => {
        pub(super) extern "system" fn $name(
            _env: *mut JNIEnv,
            _clazz: jclass,
            method_id: jmethodID,
            args: *const jvalue,
        ) -> $jni_ty {
            match resolve_method_id(method_id) {
                Some(method) => call_static_method(&method, &transform_args_to_vec(&method, args)),
                None => Default::default(),
            }
        }
    };
}
get_static_method_a_impl!(call_static_object_method_a, jobject);
get_static_method_a_impl!(call_static_boolean_method_a, jboolean);
get_static_method_a_impl!(call_static_byte_method_a, jbyte);
get_static_method_a_impl!(call_static_char_method_a, jchar);
get_static_method_a_impl!(call_static_short_method_a, jshort);
get_static_method_a_impl!(call_static_int_method_a, jint);
get_static_method_a_impl!(call_static_long_method_a, jlong);
get_static_method_a_impl!(call_static_float_method_a, jfloat);
get_static_method_a_impl!(call_static_double_method_a, jdouble);
get_static_method_a_impl!(call_static_void_method_a, ());

pub(super) fn call_static_method<T: JNIValue>(
    method: &Arc<JavaMethod>,
    arguments: &[StackValueKind],
) -> T {
    let context = format!("{}.{}", method.class_name(), method.name_signature());
    let result =
        Executor::invoke_static_method(method.class_name(), method.name_signature(), arguments);
    jni_invoke(result, &context)
}
