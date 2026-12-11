use jni::sys::{jboolean, jclass, jint, jobject, JNIEnv};

// The calls are in `variadic_demo.c`: Rust can't make the `va_list` that half of them take.
extern "C" {
    fn variadic_demo_verify(env: *mut JNIEnv, receiver: jobject, base: jclass) -> jboolean;
    fn variadic_demo_as_boolean(
        env: *mut JNIEnv,
        base: jclass,
        value: jint,
        as_list: jboolean,
    ) -> jboolean;
}

#[no_mangle]
pub extern "system" fn Java_samples_jni_variadic_JniVariadicDemo_verify(
    env: *mut JNIEnv,
    _class: jclass,
    receiver: jobject,
    base: jclass,
) -> jboolean {
    unsafe { variadic_demo_verify(env, receiver, base) }
}

#[no_mangle]
pub extern "system" fn Java_samples_jni_variadic_JniVariadicDemo_asBoolean(
    env: *mut JNIEnv,
    _class: jclass,
    base: jclass,
    value: jint,
    as_list: jboolean,
) -> jboolean {
    unsafe { variadic_demo_as_boolean(env, base, value, as_list) }
}
