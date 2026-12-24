use crate::vm::jni::array_operations_impl::{
    get_array_length, get_boolean_array_elements, get_boolean_array_region,
    get_byte_array_elements, get_byte_array_region, get_char_array_elements,
    get_char_array_region, get_double_array_elements, get_double_array_region,
    get_float_array_elements, get_float_array_region, get_int_array_elements,
    get_int_array_region, get_long_array_elements, get_long_array_region,
    get_object_array_element, get_primitive_array_critical, get_short_array_elements,
    get_short_array_region, new_boolean_array, new_byte_array, new_char_array, new_double_array,
    new_float_array, new_int_array, new_long_array, new_object_array, new_short_array,
    release_boolean_array_elements, release_byte_array_elements, release_char_array_elements,
    release_double_array_elements, release_float_array_elements, release_int_array_elements,
    release_long_array_elements, release_primitive_array_critical, release_short_array_elements,
    set_boolean_array_region, set_byte_array_region, set_char_array_region,
    set_double_array_region, set_float_array_region, set_int_array_region, set_long_array_region,
    set_object_array_element, set_short_array_region,
};
use crate::vm::jni::class_operations_impl::{
    define_class, find_class, get_module, get_superclass, is_assignable_from,
};
use crate::vm::jni::direct_buffer_impl::{
    get_direct_buffer_address, get_direct_buffer_capacity, new_direct_byte_buffer,
};
use crate::vm::jni::entry::entry;
use crate::vm::jni::exception_impl::{
    exception_check, exception_clear, exception_describe, exception_occurred, fatal_error, throw,
    throw_new,
};
use crate::vm::jni::global_and_local_references_impl::{
    delete_global_ref, delete_local_ref, delete_weak_global_ref, ensure_local_capacity,
    new_global_ref, new_local_ref, new_weak_global_ref, pop_local_frame, push_local_frame,
};
use crate::vm::jni::instance_methods_impl::{
    call_boolean_method_a, call_byte_method_a, call_char_method_a, call_double_method_a,
    call_float_method_a, call_int_method_a, call_long_method_a, call_non_virtual_boolean_method_a,
    call_non_virtual_byte_method_a, call_non_virtual_char_method_a,
    call_non_virtual_double_method_a, call_non_virtual_float_method_a,
    call_non_virtual_int_method_a, call_non_virtual_long_method_a,
    call_non_virtual_object_method_a, call_non_virtual_short_method_a,
    call_non_virtual_void_method_a, call_object_method_a, call_short_method_a, call_void_method_a,
    get_method_id,
};
use crate::vm::jni::java_vm_interface_impl::get_java_vm;
use crate::vm::jni::monitor_impl::{monitor_enter, monitor_exit};
use crate::vm::jni::native_registration_impl::{register_natives, unregister_natives};
use crate::vm::jni::object_fields_impl::{
    get_boolean_field, get_byte_field, get_char_field, get_double_field, get_field_id,
    get_float_field, get_int_field, get_long_field, get_object_field, get_short_field,
    set_boolean_field, set_byte_field, set_char_field, set_double_field, set_float_field,
    set_int_field, set_long_field, set_object_field, set_short_field,
};
use crate::vm::jni::object_operations_impl::{
    alloc_object, get_object_class, get_object_ref_type, is_instance_of, is_same_object,
    is_virtual_thread, new_object_a,
};
use crate::vm::jni::reflection_impl::{
    from_reflected_field, from_reflected_method, to_reflected_field, to_reflected_method,
};
use crate::vm::jni::static_fields_impl::{
    get_static_boolean_field, get_static_byte_field, get_static_char_field,
    get_static_double_field, get_static_field_id, get_static_float_field, get_static_int_field,
    get_static_long_field, get_static_object_field, get_static_short_field,
    set_static_boolean_field, set_static_byte_field, set_static_char_field,
    set_static_double_field, set_static_float_field, set_static_int_field, set_static_long_field,
    set_static_object_field, set_static_short_field,
};
use crate::vm::jni::static_methods_impl::{
    call_static_boolean_method_a, call_static_byte_method_a, call_static_char_method_a,
    call_static_double_method_a, call_static_float_method_a, call_static_int_method_a,
    call_static_long_method_a, call_static_object_method_a, call_static_short_method_a,
    call_static_void_method_a, get_static_method_id,
};
use crate::vm::jni::string_operations_impl::{
    get_string_chars, get_string_critical, get_string_length, get_string_region,
    get_string_utf_chars, get_string_utf_length, get_string_utf_length_as_long,
    get_string_utf_region, new_string, new_string_utf8, release_string_chars,
    release_string_critical, release_string_utf_chars,
};
use crate::vm::jni::variadic::{
    rusty_jvm_CallBooleanMethod, rusty_jvm_CallBooleanMethodV, rusty_jvm_CallByteMethod,
    rusty_jvm_CallByteMethodV, rusty_jvm_CallCharMethod, rusty_jvm_CallCharMethodV,
    rusty_jvm_CallDoubleMethod, rusty_jvm_CallDoubleMethodV, rusty_jvm_CallFloatMethod,
    rusty_jvm_CallFloatMethodV, rusty_jvm_CallIntMethod, rusty_jvm_CallIntMethodV,
    rusty_jvm_CallLongMethod, rusty_jvm_CallLongMethodV, rusty_jvm_CallNonvirtualBooleanMethod,
    rusty_jvm_CallNonvirtualBooleanMethodV, rusty_jvm_CallNonvirtualByteMethod,
    rusty_jvm_CallNonvirtualByteMethodV, rusty_jvm_CallNonvirtualCharMethod,
    rusty_jvm_CallNonvirtualCharMethodV, rusty_jvm_CallNonvirtualDoubleMethod,
    rusty_jvm_CallNonvirtualDoubleMethodV, rusty_jvm_CallNonvirtualFloatMethod,
    rusty_jvm_CallNonvirtualFloatMethodV, rusty_jvm_CallNonvirtualIntMethod,
    rusty_jvm_CallNonvirtualIntMethodV, rusty_jvm_CallNonvirtualLongMethod,
    rusty_jvm_CallNonvirtualLongMethodV, rusty_jvm_CallNonvirtualObjectMethod,
    rusty_jvm_CallNonvirtualObjectMethodV, rusty_jvm_CallNonvirtualShortMethod,
    rusty_jvm_CallNonvirtualShortMethodV, rusty_jvm_CallNonvirtualVoidMethod,
    rusty_jvm_CallNonvirtualVoidMethodV, rusty_jvm_CallObjectMethod, rusty_jvm_CallObjectMethodV,
    rusty_jvm_CallShortMethod, rusty_jvm_CallShortMethodV, rusty_jvm_CallStaticBooleanMethod,
    rusty_jvm_CallStaticBooleanMethodV, rusty_jvm_CallStaticByteMethod,
    rusty_jvm_CallStaticByteMethodV, rusty_jvm_CallStaticCharMethod,
    rusty_jvm_CallStaticCharMethodV, rusty_jvm_CallStaticDoubleMethod,
    rusty_jvm_CallStaticDoubleMethodV, rusty_jvm_CallStaticFloatMethod,
    rusty_jvm_CallStaticFloatMethodV, rusty_jvm_CallStaticIntMethod,
    rusty_jvm_CallStaticIntMethodV, rusty_jvm_CallStaticLongMethod,
    rusty_jvm_CallStaticLongMethodV, rusty_jvm_CallStaticObjectMethod,
    rusty_jvm_CallStaticObjectMethodV, rusty_jvm_CallStaticShortMethod,
    rusty_jvm_CallStaticShortMethodV, rusty_jvm_CallStaticVoidMethod,
    rusty_jvm_CallStaticVoidMethodV, rusty_jvm_CallVoidMethod, rusty_jvm_CallVoidMethodV,
    rusty_jvm_NewObject, rusty_jvm_NewObjectV,
};
use crate::vm::jni::version_information_impl::get_version;
use jni_sys::{
    jboolean, jclass, jfieldID, jint, jobject, JNIEnv, JNIInvokeInterface_, JNINativeInterface_,
    JavaVM,
};
use std::ffi::c_void;

/// Returns a pointer to the global JNI function table.
///
/// Used to initialise [`crate::vm::jni::java_thread::JavaThread::env`] in thread-local storage.
pub(super) fn jni_native_interface() -> *const JNINativeInterface_ {
    &VTABLE.0
}

pub(crate) fn get_jni_env() -> *mut JNIEnv {
    use crate::vm::jni::java_thread::JavaThread;
    JavaThread::get_env_ptr()
}

pub(crate) fn get_jni_vm() -> *mut JavaVM {
    static mut ENV: *const JNIInvokeInterface_ = &VTABLE.1;
    std::ptr::addr_of_mut!(ENV).cast()
}

macro_rules! jni_vm_stub {
    ($name:ident ( $($arg:ty),*) -> $ret:ty) => {
        #[allow(non_snake_case)]
        unsafe extern "system" fn $name(
            _vm: *mut JavaVM,
            $(_: $arg),*
        ) -> $ret {
            unimplemented!(concat!(
                "JNI ",
                stringify!($name),
                "(",
                stringify!($($arg),*),
                ") -> ",
                stringify!($ret)
            ));
        }
    };
}

jni_vm_stub!(DestroyJavaVM() -> jint);
jni_vm_stub!(AttachCurrentThread(*mut *mut c_void, *mut c_void) -> jint);
jni_vm_stub!(DetachCurrentThread() -> jint);
jni_vm_stub!(GetEnv(*mut *mut c_void, jint) -> jint);
jni_vm_stub!(AttachCurrentThreadAsDaemon(*mut *mut c_void, *mut c_void) -> jint);

struct Wrapper(JNINativeInterface_, JNIInvokeInterface_);
unsafe impl Sync for Wrapper {}
static VTABLE: Wrapper = {
    let mut ni: JNINativeInterface_ = unsafe { std::mem::zeroed() };
    // Every function goes in by its `entry`, which is what gets the thread running again when
    // native code calls it. The variadic ones go in as they are: they are C (`variadic.c`), which
    // reads the arguments and calls `rusty_jvm_invoke_variadic`, where the thread gets running.
    ni.v24.GetVersion = entry(get_version);
    ni.v24.DefineClass = entry(define_class);
    ni.v24.FindClass = entry(find_class);
    ni.v24.FromReflectedMethod = entry(from_reflected_method);
    ni.v24.FromReflectedField = entry(from_reflected_field);
    ni.v24.ToReflectedMethod = entry(to_reflected_method);
    ni.v24.GetSuperclass = entry(get_superclass);
    ni.v24.IsAssignableFrom = entry(is_assignable_from);
    // it takes `isStatic` as the byte it is in C
    ni.v24.ToReflectedField = unsafe {
        std::mem::transmute::<
            unsafe extern "system" fn(*mut JNIEnv, jclass, jfieldID, u8) -> jobject,
            unsafe extern "system" fn(*mut JNIEnv, jclass, jfieldID, jboolean) -> jobject,
        >(entry(to_reflected_field))
    };
    ni.v24.Throw = entry(throw);
    ni.v24.ThrowNew = entry(throw_new);
    ni.v24.ExceptionOccurred = entry(exception_occurred);
    ni.v24.ExceptionDescribe = entry(exception_describe);
    ni.v24.ExceptionClear = entry(exception_clear);
    ni.v24.FatalError = entry(fatal_error);
    ni.v24.PushLocalFrame = entry(push_local_frame);
    ni.v24.PopLocalFrame = entry(pop_local_frame);
    ni.v24.NewGlobalRef = entry(new_global_ref);
    ni.v24.DeleteGlobalRef = entry(delete_global_ref);
    ni.v24.DeleteLocalRef = entry(delete_local_ref);
    ni.v24.IsSameObject = entry(is_same_object);
    ni.v24.NewLocalRef = entry(new_local_ref);
    ni.v24.EnsureLocalCapacity = entry(ensure_local_capacity);
    ni.v24.AllocObject = entry(alloc_object);
    ni.v24.NewObject = rusty_jvm_NewObject;
    ni.v24.NewObjectV = rusty_jvm_NewObjectV;
    ni.v24.NewObjectA = entry(new_object_a);
    ni.v24.GetObjectClass = entry(get_object_class);
    ni.v24.IsInstanceOf = entry(is_instance_of);
    ni.v24.GetMethodID = entry(get_method_id);
    ni.v24.CallObjectMethod = rusty_jvm_CallObjectMethod;
    ni.v24.CallObjectMethodV = rusty_jvm_CallObjectMethodV;
    ni.v24.CallObjectMethodA = entry(call_object_method_a);
    ni.v24.CallBooleanMethod = rusty_jvm_CallBooleanMethod;
    ni.v24.CallBooleanMethodV = rusty_jvm_CallBooleanMethodV;
    ni.v24.CallBooleanMethodA = entry(call_boolean_method_a);
    ni.v24.CallByteMethod = rusty_jvm_CallByteMethod;
    ni.v24.CallByteMethodV = rusty_jvm_CallByteMethodV;
    ni.v24.CallByteMethodA = entry(call_byte_method_a);
    ni.v24.CallCharMethod = rusty_jvm_CallCharMethod;
    ni.v24.CallCharMethodV = rusty_jvm_CallCharMethodV;
    ni.v24.CallCharMethodA = entry(call_char_method_a);
    ni.v24.CallShortMethod = rusty_jvm_CallShortMethod;
    ni.v24.CallShortMethodV = rusty_jvm_CallShortMethodV;
    ni.v24.CallShortMethodA = entry(call_short_method_a);
    ni.v24.CallIntMethod = rusty_jvm_CallIntMethod;
    ni.v24.CallIntMethodV = rusty_jvm_CallIntMethodV;
    ni.v24.CallIntMethodA = entry(call_int_method_a);
    ni.v24.CallLongMethod = rusty_jvm_CallLongMethod;
    ni.v24.CallLongMethodV = rusty_jvm_CallLongMethodV;
    ni.v24.CallLongMethodA = entry(call_long_method_a);
    ni.v24.CallFloatMethod = rusty_jvm_CallFloatMethod;
    ni.v24.CallFloatMethodV = rusty_jvm_CallFloatMethodV;
    ni.v24.CallFloatMethodA = entry(call_float_method_a);
    ni.v24.CallDoubleMethod = rusty_jvm_CallDoubleMethod;
    ni.v24.CallDoubleMethodV = rusty_jvm_CallDoubleMethodV;
    ni.v24.CallDoubleMethodA = entry(call_double_method_a);
    ni.v24.CallVoidMethod = rusty_jvm_CallVoidMethod;
    ni.v24.CallVoidMethodV = rusty_jvm_CallVoidMethodV;
    ni.v24.CallVoidMethodA = entry(call_void_method_a);
    ni.v24.CallNonvirtualObjectMethod = rusty_jvm_CallNonvirtualObjectMethod;
    ni.v24.CallNonvirtualObjectMethodV = rusty_jvm_CallNonvirtualObjectMethodV;
    ni.v24.CallNonvirtualObjectMethodA = entry(call_non_virtual_object_method_a);
    ni.v24.CallNonvirtualBooleanMethod = rusty_jvm_CallNonvirtualBooleanMethod;
    ni.v24.CallNonvirtualBooleanMethodV = rusty_jvm_CallNonvirtualBooleanMethodV;
    ni.v24.CallNonvirtualBooleanMethodA = entry(call_non_virtual_boolean_method_a);
    ni.v24.CallNonvirtualByteMethod = rusty_jvm_CallNonvirtualByteMethod;
    ni.v24.CallNonvirtualByteMethodV = rusty_jvm_CallNonvirtualByteMethodV;
    ni.v24.CallNonvirtualByteMethodA = entry(call_non_virtual_byte_method_a);
    ni.v24.CallNonvirtualCharMethod = rusty_jvm_CallNonvirtualCharMethod;
    ni.v24.CallNonvirtualCharMethodV = rusty_jvm_CallNonvirtualCharMethodV;
    ni.v24.CallNonvirtualCharMethodA = entry(call_non_virtual_char_method_a);
    ni.v24.CallNonvirtualShortMethod = rusty_jvm_CallNonvirtualShortMethod;
    ni.v24.CallNonvirtualShortMethodV = rusty_jvm_CallNonvirtualShortMethodV;
    ni.v24.CallNonvirtualShortMethodA = entry(call_non_virtual_short_method_a);
    ni.v24.CallNonvirtualIntMethod = rusty_jvm_CallNonvirtualIntMethod;
    ni.v24.CallNonvirtualIntMethodV = rusty_jvm_CallNonvirtualIntMethodV;
    ni.v24.CallNonvirtualIntMethodA = entry(call_non_virtual_int_method_a);
    ni.v24.CallNonvirtualLongMethod = rusty_jvm_CallNonvirtualLongMethod;
    ni.v24.CallNonvirtualLongMethodV = rusty_jvm_CallNonvirtualLongMethodV;
    ni.v24.CallNonvirtualLongMethodA = entry(call_non_virtual_long_method_a);
    ni.v24.CallNonvirtualFloatMethod = rusty_jvm_CallNonvirtualFloatMethod;
    ni.v24.CallNonvirtualFloatMethodV = rusty_jvm_CallNonvirtualFloatMethodV;
    ni.v24.CallNonvirtualFloatMethodA = entry(call_non_virtual_float_method_a);
    ni.v24.CallNonvirtualDoubleMethod = rusty_jvm_CallNonvirtualDoubleMethod;
    ni.v24.CallNonvirtualDoubleMethodV = rusty_jvm_CallNonvirtualDoubleMethodV;
    ni.v24.CallNonvirtualDoubleMethodA = entry(call_non_virtual_double_method_a);
    ni.v24.CallNonvirtualVoidMethod = rusty_jvm_CallNonvirtualVoidMethod;
    ni.v24.CallNonvirtualVoidMethodV = rusty_jvm_CallNonvirtualVoidMethodV;
    ni.v24.CallNonvirtualVoidMethodA = entry(call_non_virtual_void_method_a);
    ni.v24.GetFieldID = entry(get_field_id);
    ni.v24.GetObjectField = entry(get_object_field);
    ni.v24.GetBooleanField = entry(get_boolean_field);
    ni.v24.GetByteField = entry(get_byte_field);
    ni.v24.GetCharField = entry(get_char_field);
    ni.v24.GetShortField = entry(get_short_field);
    ni.v24.GetIntField = entry(get_int_field);
    ni.v24.GetLongField = entry(get_long_field);
    ni.v24.GetFloatField = entry(get_float_field);
    ni.v24.GetDoubleField = entry(get_double_field);
    ni.v24.SetObjectField = entry(set_object_field);
    ni.v24.SetBooleanField = entry(set_boolean_field);
    ni.v24.SetByteField = entry(set_byte_field);
    ni.v24.SetCharField = entry(set_char_field);
    ni.v24.SetShortField = entry(set_short_field);
    ni.v24.SetIntField = entry(set_int_field);
    ni.v24.SetLongField = entry(set_long_field);
    ni.v24.SetFloatField = entry(set_float_field);
    ni.v24.SetDoubleField = entry(set_double_field);
    ni.v24.GetStaticMethodID = entry(get_static_method_id);
    ni.v24.CallStaticObjectMethod = rusty_jvm_CallStaticObjectMethod;
    ni.v24.CallStaticObjectMethodV = rusty_jvm_CallStaticObjectMethodV;
    ni.v24.CallStaticObjectMethodA = entry(call_static_object_method_a);
    ni.v24.CallStaticBooleanMethod = rusty_jvm_CallStaticBooleanMethod;
    ni.v24.CallStaticBooleanMethodV = rusty_jvm_CallStaticBooleanMethodV;
    ni.v24.CallStaticBooleanMethodA = entry(call_static_boolean_method_a);
    ni.v24.CallStaticByteMethod = rusty_jvm_CallStaticByteMethod;
    ni.v24.CallStaticByteMethodV = rusty_jvm_CallStaticByteMethodV;
    ni.v24.CallStaticByteMethodA = entry(call_static_byte_method_a);
    ni.v24.CallStaticCharMethod = rusty_jvm_CallStaticCharMethod;
    ni.v24.CallStaticCharMethodV = rusty_jvm_CallStaticCharMethodV;
    ni.v24.CallStaticCharMethodA = entry(call_static_char_method_a);
    ni.v24.CallStaticShortMethod = rusty_jvm_CallStaticShortMethod;
    ni.v24.CallStaticShortMethodV = rusty_jvm_CallStaticShortMethodV;
    ni.v24.CallStaticShortMethodA = entry(call_static_short_method_a);
    ni.v24.CallStaticIntMethod = rusty_jvm_CallStaticIntMethod;
    ni.v24.CallStaticIntMethodV = rusty_jvm_CallStaticIntMethodV;
    ni.v24.CallStaticIntMethodA = entry(call_static_int_method_a);
    ni.v24.CallStaticLongMethod = rusty_jvm_CallStaticLongMethod;
    ni.v24.CallStaticLongMethodV = rusty_jvm_CallStaticLongMethodV;
    ni.v24.CallStaticLongMethodA = entry(call_static_long_method_a);
    ni.v24.CallStaticFloatMethod = rusty_jvm_CallStaticFloatMethod;
    ni.v24.CallStaticFloatMethodV = rusty_jvm_CallStaticFloatMethodV;
    ni.v24.CallStaticFloatMethodA = entry(call_static_float_method_a);
    ni.v24.CallStaticDoubleMethod = rusty_jvm_CallStaticDoubleMethod;
    ni.v24.CallStaticDoubleMethodV = rusty_jvm_CallStaticDoubleMethodV;
    ni.v24.CallStaticDoubleMethodA = entry(call_static_double_method_a);
    ni.v24.CallStaticVoidMethod = rusty_jvm_CallStaticVoidMethod;
    ni.v24.CallStaticVoidMethodV = rusty_jvm_CallStaticVoidMethodV;
    ni.v24.CallStaticVoidMethodA = entry(call_static_void_method_a);
    ni.v24.GetStaticFieldID = entry(get_static_field_id);
    ni.v24.GetStaticObjectField = entry(get_static_object_field);
    ni.v24.GetStaticBooleanField = entry(get_static_boolean_field);
    ni.v24.GetStaticByteField = entry(get_static_byte_field);
    ni.v24.GetStaticCharField = entry(get_static_char_field);
    ni.v24.GetStaticShortField = entry(get_static_short_field);
    ni.v24.GetStaticIntField = entry(get_static_int_field);
    ni.v24.GetStaticLongField = entry(get_static_long_field);
    ni.v24.GetStaticFloatField = entry(get_static_float_field);
    ni.v24.GetStaticDoubleField = entry(get_static_double_field);
    ni.v24.SetStaticObjectField = entry(set_static_object_field);
    ni.v24.SetStaticBooleanField = entry(set_static_boolean_field);
    ni.v24.SetStaticByteField = entry(set_static_byte_field);
    ni.v24.SetStaticCharField = entry(set_static_char_field);
    ni.v24.SetStaticShortField = entry(set_static_short_field);
    ni.v24.SetStaticIntField = entry(set_static_int_field);
    ni.v24.SetStaticLongField = entry(set_static_long_field);
    ni.v24.SetStaticFloatField = entry(set_static_float_field);
    ni.v24.SetStaticDoubleField = entry(set_static_double_field);
    ni.v24.NewString = entry(new_string);
    ni.v24.GetStringLength = entry(get_string_length);
    ni.v24.GetStringChars = entry(get_string_chars);
    ni.v24.ReleaseStringChars = entry(release_string_chars);
    ni.v24.NewStringUTF = entry(new_string_utf8);
    ni.v24.GetStringUTFLength = entry(get_string_utf_length);
    ni.v24.GetStringUTFChars = entry(get_string_utf_chars);
    ni.v24.ReleaseStringUTFChars = entry(release_string_utf_chars);
    ni.v24.GetArrayLength = entry(get_array_length);
    ni.v24.NewObjectArray = entry(new_object_array);
    ni.v24.GetObjectArrayElement = entry(get_object_array_element);
    ni.v24.SetObjectArrayElement = entry(set_object_array_element);
    ni.v24.NewBooleanArray = entry(new_boolean_array);
    ni.v24.NewByteArray = entry(new_byte_array);
    ni.v24.NewCharArray = entry(new_char_array);
    ni.v24.NewShortArray = entry(new_short_array);
    ni.v24.NewIntArray = entry(new_int_array);
    ni.v24.NewLongArray = entry(new_long_array);
    ni.v24.NewFloatArray = entry(new_float_array);
    ni.v24.NewDoubleArray = entry(new_double_array);
    ni.v24.GetBooleanArrayElements = entry(get_boolean_array_elements);
    ni.v24.GetByteArrayElements = entry(get_byte_array_elements);
    ni.v24.GetCharArrayElements = entry(get_char_array_elements);
    ni.v24.GetShortArrayElements = entry(get_short_array_elements);
    ni.v24.GetIntArrayElements = entry(get_int_array_elements);
    ni.v24.GetLongArrayElements = entry(get_long_array_elements);
    ni.v24.GetFloatArrayElements = entry(get_float_array_elements);
    ni.v24.GetDoubleArrayElements = entry(get_double_array_elements);
    ni.v24.ReleaseBooleanArrayElements = entry(release_boolean_array_elements);
    ni.v24.ReleaseByteArrayElements = entry(release_byte_array_elements);
    ni.v24.ReleaseCharArrayElements = entry(release_char_array_elements);
    ni.v24.ReleaseShortArrayElements = entry(release_short_array_elements);
    ni.v24.ReleaseIntArrayElements = entry(release_int_array_elements);
    ni.v24.ReleaseLongArrayElements = entry(release_long_array_elements);
    ni.v24.ReleaseFloatArrayElements = entry(release_float_array_elements);
    ni.v24.ReleaseDoubleArrayElements = entry(release_double_array_elements);
    ni.v24.GetBooleanArrayRegion = entry(get_boolean_array_region);
    ni.v24.GetByteArrayRegion = entry(get_byte_array_region);
    ni.v24.GetCharArrayRegion = entry(get_char_array_region);
    ni.v24.GetShortArrayRegion = entry(get_short_array_region);
    ni.v24.GetIntArrayRegion = entry(get_int_array_region);
    ni.v24.GetLongArrayRegion = entry(get_long_array_region);
    ni.v24.GetFloatArrayRegion = entry(get_float_array_region);
    ni.v24.GetDoubleArrayRegion = entry(get_double_array_region);
    ni.v24.SetBooleanArrayRegion = entry(set_boolean_array_region);
    ni.v24.SetByteArrayRegion = entry(set_byte_array_region);
    ni.v24.SetCharArrayRegion = entry(set_char_array_region);
    ni.v24.SetShortArrayRegion = entry(set_short_array_region);
    ni.v24.SetIntArrayRegion = entry(set_int_array_region);
    ni.v24.SetLongArrayRegion = entry(set_long_array_region);
    ni.v24.SetFloatArrayRegion = entry(set_float_array_region);
    ni.v24.SetDoubleArrayRegion = entry(set_double_array_region);
    ni.v24.RegisterNatives = entry(register_natives);
    ni.v24.UnregisterNatives = entry(unregister_natives);
    ni.v24.MonitorEnter = entry(monitor_enter);
    ni.v24.MonitorExit = entry(monitor_exit);
    ni.v24.GetJavaVM = entry(get_java_vm);
    ni.v24.GetStringRegion = entry(get_string_region);
    ni.v24.GetStringUTFRegion = entry(get_string_utf_region);
    ni.v24.GetPrimitiveArrayCritical = entry(get_primitive_array_critical);
    ni.v24.ReleasePrimitiveArrayCritical = entry(release_primitive_array_critical);
    ni.v24.GetStringCritical = entry(get_string_critical);
    ni.v24.ReleaseStringCritical = entry(release_string_critical);
    ni.v24.NewWeakGlobalRef = entry(new_weak_global_ref);
    ni.v24.DeleteWeakGlobalRef = entry(delete_weak_global_ref);
    ni.v24.ExceptionCheck = entry(exception_check);
    ni.v24.NewDirectByteBuffer = entry(new_direct_byte_buffer);
    ni.v24.GetDirectBufferAddress = entry(get_direct_buffer_address);
    ni.v24.GetDirectBufferCapacity = entry(get_direct_buffer_capacity);
    ni.v24.GetObjectRefType = entry(get_object_ref_type);
    ni.v24.GetModule = entry(get_module);
    ni.v24.IsVirtualThread = entry(is_virtual_thread);
    ni.v24.GetStringUTFLengthAsLong = entry(get_string_utf_length_as_long);

    let mut ii: JNIInvokeInterface_ = unsafe { std::mem::zeroed() };
    ii.v1_4.DestroyJavaVM = DestroyJavaVM;
    ii.v1_4.AttachCurrentThread = AttachCurrentThread;
    ii.v1_4.DetachCurrentThread = DetachCurrentThread;
    ii.v1_4.GetEnv = GetEnv;
    ii.v1_4.AttachCurrentThreadAsDaemon = AttachCurrentThreadAsDaemon;

    Wrapper(ni, ii)
};
