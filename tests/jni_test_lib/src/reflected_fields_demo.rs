use jni::sys::{jboolean, jclass, jint, jobject, jstring, JNIEnv};
use std::ptr::null_mut;

#[no_mangle]
pub extern "system" fn Java_samples_jni_reflectedfields_JniReflectedFieldsDemo_roundTrip(
    env: *mut JNIEnv,
    _class: jclass,
    reflected: jobject,
    target: jclass,
    is_static: jboolean,
) -> jobject {
    unsafe {
        let field_id = ((*(*env)).v24.FromReflectedField)(env, reflected);
        if ((*(*env)).v24.ExceptionCheck)(env) {
            return null_mut();
        }
        ((*(*env)).v24.ToReflectedField)(env, target, field_id, is_static)
    }
}

/// Checks that `FromReflectedField` yields the same ID as a `GetFieldID`/`GetStaticFieldID` lookup.
#[no_mangle]
pub extern "system" fn Java_samples_jni_reflectedfields_JniReflectedFieldsDemo_sameIdAsLookup(
    env: *mut JNIEnv,
    _class: jclass,
    reflected: jobject,
    lookup_class: jclass,
    field_name_ref: jstring,
    signature_ref: jstring,
    is_static: jboolean,
) -> jboolean {
    unsafe {
        let field_name = ((*(*env)).v24.GetStringUTFChars)(env, field_name_ref, null_mut());
        let signature = ((*(*env)).v24.GetStringUTFChars)(env, signature_ref, null_mut());
        let looked_up = if is_static {
            ((*(*env)).v24.GetStaticFieldID)(env, lookup_class, field_name, signature)
        } else {
            ((*(*env)).v24.GetFieldID)(env, lookup_class, field_name, signature)
        };
        ((*(*env)).v24.ReleaseStringUTFChars)(env, signature_ref, signature);
        ((*(*env)).v24.ReleaseStringUTFChars)(env, field_name_ref, field_name);

        let from_reflected = ((*(*env)).v24.FromReflectedField)(env, reflected);
        !from_reflected.is_null() && from_reflected == looked_up
    }
}

/// Sets an int field by the ID of `FromReflectedField`, and reads it back by the same ID.
#[no_mangle]
pub extern "system" fn Java_samples_jni_reflectedfields_JniReflectedFieldsDemo_setInt(
    env: *mut JNIEnv,
    _class: jclass,
    reflected: jobject,
    receiver: jobject,
    target: jclass,
    value: jint,
    is_static: jboolean,
) -> jint {
    unsafe {
        let field_id = ((*(*env)).v24.FromReflectedField)(env, reflected);
        if is_static {
            ((*(*env)).v24.SetStaticIntField)(env, target, field_id, value);
            ((*(*env)).v24.GetStaticIntField)(env, target, field_id)
        } else {
            ((*(*env)).v24.SetIntField)(env, receiver, field_id, value);
            ((*(*env)).v24.GetIntField)(env, receiver, field_id)
        }
    }
}
