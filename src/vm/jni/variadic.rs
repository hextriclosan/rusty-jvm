use crate::vm::jni::jni_value::JNIValue;
use crate::vm::jni::utils::{
    resolve_method_id, resolve_stack_kind_value, set_pending_internal_error,
};
use crate::vm::jni::{
    instance_methods_impl as instance, object_operations_impl, static_methods_impl as static_,
};
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::safepoint;
use crate::vm::stack::stack_value::StackValueKind;
use jdescriptor::TypeDescriptor;
use jni_sys::{
    jboolean, jbyte, jchar, jclass, jdouble, jfloat, jint, jlong, jmethodID, jobject, jshort,
    jvalue, va_list, JNIEnv,
};
use num_enum::TryFromPrimitive;
use std::ffi::{c_char, c_void};
use std::sync::Arc;

/// How to invoke a method. `InvocationKind` in `variadic.c` has the same values.
#[derive(Clone, Copy, TryFromPrimitive)]
#[repr(i32)]
enum InvocationKind {
    Virtual = 0,
    Nonvirtual = 1,
    Static = 2,
    Constructor = 3,
}

extern "C" {
    fn rusty_jvm_next_argument(arguments: *mut c_void, tag: c_char, output: *mut jvalue);
}

#[no_mangle]
unsafe extern "C" fn rusty_jvm_invoke_variadic(
    env: *mut JNIEnv,
    receiver: jobject,
    target: jclass,
    method_id: jmethodID,
    arguments: *mut c_void,
    kind: jint,
) -> jvalue {
    // what native code calls of the table for a variadic function is C, which calls this
    let _in_vm = safepoint::in_vm();
    let Ok(kind) = InvocationKind::try_from(kind) else {
        set_pending_internal_error("Unknown JNI invocation kind");
        return jvalue { j: 0 };
    };
    let Some(method) = resolve_method_id(method_id) else {
        return jvalue { j: 0 };
    };
    let descriptor = method.get_method_descriptor();
    let values: Vec<StackValueKind> = descriptor
        .parameter_types()
        .iter()
        .map(|parameter| {
            let tag = match parameter {
                TypeDescriptor::Boolean => b'Z',
                TypeDescriptor::Byte => b'B',
                TypeDescriptor::Char => b'C',
                TypeDescriptor::Short => b'S',
                TypeDescriptor::Integer => b'I',
                TypeDescriptor::Long => b'J',
                TypeDescriptor::Float => b'F',
                TypeDescriptor::Double => b'D',
                TypeDescriptor::Object(_) | TypeDescriptor::Array(_, _) => b'L',
                TypeDescriptor::Void => unreachable!(),
            };
            let mut value = jvalue { j: 0 };
            rusty_jvm_next_argument(arguments, tag as c_char, &mut value);
            resolve_stack_kind_value(value, parameter)
        })
        .collect();
    let call = Call {
        env,
        kind,
        receiver,
        target,
        method: &method,
        arguments: &values,
    };
    match descriptor.return_type() {
        TypeDescriptor::Boolean => call.invoke::<jboolean>(),
        TypeDescriptor::Byte => call.invoke::<jbyte>(),
        TypeDescriptor::Char => call.invoke::<jchar>(),
        TypeDescriptor::Short => call.invoke::<jshort>(),
        TypeDescriptor::Integer => call.invoke::<jint>(),
        TypeDescriptor::Long => call.invoke::<jlong>(),
        TypeDescriptor::Float => call.invoke::<jfloat>(),
        TypeDescriptor::Double => call.invoke::<jdouble>(),
        TypeDescriptor::Object(_) | TypeDescriptor::Array(_, _) => call.invoke::<jobject>(),
        TypeDescriptor::Void => call.invoke::<()>(),
    }
}

/// A variadic call, with its method resolved and its arguments read.
struct Call<'a> {
    env: *mut JNIEnv,
    kind: InvocationKind,
    receiver: jobject,
    target: jclass,
    method: &'a Arc<JavaMethod>,
    arguments: &'a [StackValueKind],
}

impl Call<'_> {
    /// Makes the call, for a method that returns a `T`.
    fn invoke<T: JNIValue>(&self) -> jvalue {
        let (method, arguments) = (self.method, self.arguments);
        match self.kind {
            InvocationKind::Virtual => {
                instance::call_method::<T>(self.receiver, method, arguments).to_jvalue()
            }
            InvocationKind::Nonvirtual => {
                instance::call_non_virtual_method::<T>(self.receiver, method, arguments)
                    .to_jvalue()
            }
            InvocationKind::Static => {
                static_::call_static_method::<T>(method, arguments).to_jvalue()
            }
            InvocationKind::Constructor => {
                object_operations_impl::new_object(self.env, self.target, method, arguments)
                    .to_jvalue()
            }
        }
    }
}

macro_rules! declare_call {
    ($plain:ident, $list:ident, ($($parameter:ty),*) -> $result:ty) => {
        extern "C" {
            pub(super) fn $plain(env: *mut JNIEnv, $(_: $parameter),*, ...) -> $result;
        }
        extern "system" {
            pub(super) fn $list(env: *mut JNIEnv, $(_: $parameter),*, arguments: va_list) -> $result;
        }
    };
}
declare_call!(rusty_jvm_NewObject, rusty_jvm_NewObjectV, (jclass, jmethodID) -> jobject);
declare_call!(rusty_jvm_CallObjectMethod, rusty_jvm_CallObjectMethodV, (jobject, jmethodID) -> jobject);
declare_call!(rusty_jvm_CallNonvirtualObjectMethod, rusty_jvm_CallNonvirtualObjectMethodV, (jobject, jclass, jmethodID) -> jobject);
declare_call!(rusty_jvm_CallStaticObjectMethod, rusty_jvm_CallStaticObjectMethodV, (jclass, jmethodID) -> jobject);
declare_call!(rusty_jvm_CallBooleanMethod, rusty_jvm_CallBooleanMethodV, (jobject, jmethodID) -> jboolean);
declare_call!(rusty_jvm_CallNonvirtualBooleanMethod, rusty_jvm_CallNonvirtualBooleanMethodV, (jobject, jclass, jmethodID) -> jboolean);
declare_call!(rusty_jvm_CallStaticBooleanMethod, rusty_jvm_CallStaticBooleanMethodV, (jclass, jmethodID) -> jboolean);
declare_call!(rusty_jvm_CallByteMethod, rusty_jvm_CallByteMethodV, (jobject, jmethodID) -> jbyte);
declare_call!(rusty_jvm_CallNonvirtualByteMethod, rusty_jvm_CallNonvirtualByteMethodV, (jobject, jclass, jmethodID) -> jbyte);
declare_call!(rusty_jvm_CallStaticByteMethod, rusty_jvm_CallStaticByteMethodV, (jclass, jmethodID) -> jbyte);
declare_call!(rusty_jvm_CallCharMethod, rusty_jvm_CallCharMethodV, (jobject, jmethodID) -> jchar);
declare_call!(rusty_jvm_CallNonvirtualCharMethod, rusty_jvm_CallNonvirtualCharMethodV, (jobject, jclass, jmethodID) -> jchar);
declare_call!(rusty_jvm_CallStaticCharMethod, rusty_jvm_CallStaticCharMethodV, (jclass, jmethodID) -> jchar);
declare_call!(rusty_jvm_CallShortMethod, rusty_jvm_CallShortMethodV, (jobject, jmethodID) -> jshort);
declare_call!(rusty_jvm_CallNonvirtualShortMethod, rusty_jvm_CallNonvirtualShortMethodV, (jobject, jclass, jmethodID) -> jshort);
declare_call!(rusty_jvm_CallStaticShortMethod, rusty_jvm_CallStaticShortMethodV, (jclass, jmethodID) -> jshort);
declare_call!(rusty_jvm_CallIntMethod, rusty_jvm_CallIntMethodV, (jobject, jmethodID) -> jint);
declare_call!(rusty_jvm_CallNonvirtualIntMethod, rusty_jvm_CallNonvirtualIntMethodV, (jobject, jclass, jmethodID) -> jint);
declare_call!(rusty_jvm_CallStaticIntMethod, rusty_jvm_CallStaticIntMethodV, (jclass, jmethodID) -> jint);
declare_call!(rusty_jvm_CallLongMethod, rusty_jvm_CallLongMethodV, (jobject, jmethodID) -> jlong);
declare_call!(rusty_jvm_CallNonvirtualLongMethod, rusty_jvm_CallNonvirtualLongMethodV, (jobject, jclass, jmethodID) -> jlong);
declare_call!(rusty_jvm_CallStaticLongMethod, rusty_jvm_CallStaticLongMethodV, (jclass, jmethodID) -> jlong);
declare_call!(rusty_jvm_CallFloatMethod, rusty_jvm_CallFloatMethodV, (jobject, jmethodID) -> jfloat);
declare_call!(rusty_jvm_CallNonvirtualFloatMethod, rusty_jvm_CallNonvirtualFloatMethodV, (jobject, jclass, jmethodID) -> jfloat);
declare_call!(rusty_jvm_CallStaticFloatMethod, rusty_jvm_CallStaticFloatMethodV, (jclass, jmethodID) -> jfloat);
declare_call!(rusty_jvm_CallDoubleMethod, rusty_jvm_CallDoubleMethodV, (jobject, jmethodID) -> jdouble);
declare_call!(rusty_jvm_CallNonvirtualDoubleMethod, rusty_jvm_CallNonvirtualDoubleMethodV, (jobject, jclass, jmethodID) -> jdouble);
declare_call!(rusty_jvm_CallStaticDoubleMethod, rusty_jvm_CallStaticDoubleMethodV, (jclass, jmethodID) -> jdouble);
declare_call!(rusty_jvm_CallVoidMethod, rusty_jvm_CallVoidMethodV, (jobject, jmethodID) -> ());
declare_call!(rusty_jvm_CallNonvirtualVoidMethod, rusty_jvm_CallNonvirtualVoidMethodV, (jobject, jclass, jmethodID) -> ());
declare_call!(rusty_jvm_CallStaticVoidMethod, rusty_jvm_CallStaticVoidMethodV, (jclass, jmethodID) -> ());
