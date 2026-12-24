//! The natives of `GcNativeAllocationExample`: native code that allocates on the Java heap, and
//! is held to its limit like Java is.

use jni::sys::{
    jboolean, jbyteArray, jclass, jint, jintArray, jobjectArray, jstring, jvalue, JNIEnv,
};
use std::ptr::null_mut;

/// Makes `megabytes` arrays of a megabyte each, one after the other, and drops each for the next,
/// without a word to Java in between.
#[no_mangle]
pub extern "system" fn Java_samples_gc_GcNativeAllocationExample_makeAndDrop(
    env: *mut JNIEnv,
    _class: jclass,
    megabytes: jint,
) -> jint {
    unsafe {
        let jni = &(*(*env)).v24;
        let mut made = 0;
        for _ in 0..megabytes {
            let array = (jni.NewByteArray)(env, 1 << 20);
            if array.is_null() {
                break;
            }
            (jni.DeleteLocalRef)(env, array);
            made += 1;
        }
        made
    }
}

/// Has the VM make a `Field` of the field `name` of the class `of`, an int, `times` times over,
/// and drops each for the next, without a word to Java in between. A `Field` is none of what
/// native code asks the heap for: the VM makes it by itself. Tells whether the heap was collected
/// meanwhile, by an object that only a weak global reference refers to.
#[no_mangle]
pub extern "system" fn Java_samples_gc_GcNativeAllocationExample_collectedUnderFields(
    env: *mut JNIEnv,
    _class: jclass,
    of: jclass,
    name: jstring,
    times: jint,
) -> jboolean {
    unsafe {
        let jni = &(*(*env)).v24;
        let object = (jni.AllocObject)(env, of);
        let weak = (jni.NewWeakGlobalRef)(env, object);
        (jni.DeleteLocalRef)(env, object);

        let characters = (jni.GetStringUTFChars)(env, name, null_mut());
        let field = (jni.GetFieldID)(env, of, characters, c"I".as_ptr());
        (jni.ReleaseStringUTFChars)(env, name, characters);
        for _ in 0..times {
            let reflected = (jni.ToReflectedField)(env, of, field, false);
            (jni.DeleteLocalRef)(env, reflected);
        }

        let collected = (jni.IsSameObject)(env, weak, null_mut());
        (jni.DeleteWeakGlobalRef)(env, weak);
        collected
    }
}

/// A new string of `length` characters, none of them Latin, as `NewString` gives it: null, with
/// its error pending, if there is no room for it.
#[no_mangle]
pub extern "system" fn Java_samples_gc_GcNativeAllocationExample_newString(
    env: *mut JNIEnv,
    _class: jclass,
    length: jint,
) -> jstring {
    let characters = vec![0x4e2d_u16; length as usize];
    unsafe { ((*(*env)).v24.NewString)(env, characters.as_ptr(), length) }
}

/// A new array of `length` bytes, as `NewByteArray` gives it: null, with its error pending, if
/// there is none to be had.
#[no_mangle]
pub extern "system" fn Java_samples_gc_GcNativeAllocationExample_newBytes(
    env: *mut JNIEnv,
    _class: jclass,
    length: jint,
) -> jbyteArray {
    unsafe { ((*(*env)).v24.NewByteArray)(env, length) }
}

/// A new array of `length` ints, as `NewIntArray` gives it.
#[no_mangle]
pub extern "system" fn Java_samples_gc_GcNativeAllocationExample_newInts(
    env: *mut JNIEnv,
    _class: jclass,
    length: jint,
) -> jintArray {
    unsafe { ((*(*env)).v24.NewIntArray)(env, length) }
}

/// A new array of `length` references to objects of the class `of`, as `NewObjectArray` gives it.
#[no_mangle]
pub extern "system" fn Java_samples_gc_GcNativeAllocationExample_newObjects(
    env: *mut JNIEnv,
    _class: jclass,
    of: jclass,
    length: jint,
) -> jobjectArray {
    unsafe { ((*(*env)).v24.NewObjectArray)(env, length, of, null_mut()) }
}

/// Fills `kept` with new objects of the class `of` until it is full or one is not to be had:
/// with `AllocObject`, or with `NewObjectA` and the constructor without arguments if `construct`
/// says so. Tells in `made[0]` how many it made, and leaves the error of the one it did not get
/// pending.
#[no_mangle]
pub extern "system" fn Java_samples_gc_GcNativeAllocationExample_fill(
    env: *mut JNIEnv,
    _class: jclass,
    of: jclass,
    kept: jobjectArray,
    construct: jboolean,
    made: jintArray,
) {
    unsafe {
        let jni = &(*(*env)).v24;
        let constructor = (jni.GetMethodID)(env, of, c"<init>".as_ptr(), c"()V".as_ptr());
        let arguments: [jvalue; 0] = [];
        let length = (jni.GetArrayLength)(env, kept);
        let mut count: jint = 0;
        while count < length {
            let object = if construct {
                (jni.NewObjectA)(env, of, constructor, arguments.as_ptr())
            } else {
                (jni.AllocObject)(env, of)
            };
            if object.is_null() {
                break;
            }
            (jni.SetObjectArrayElement)(env, kept, count, object);
            (jni.DeleteLocalRef)(env, object);
            count += 1;
        }
        // with an error pending there is little native code may call: it is put aside meanwhile
        let error = (jni.ExceptionOccurred)(env);
        (jni.ExceptionClear)(env);
        (jni.SetIntArrayRegion)(env, made, 0, 1, &count);
        if !error.is_null() {
            (jni.Throw)(env, error);
        }
    }
}
