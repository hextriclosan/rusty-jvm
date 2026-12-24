//! The natives of `GcNativeCodeExample`: native code that stays where it is for as long as it
//! likes, and native code that keeps calling back into the VM, while other threads collect.

use jni::sys::{jclass, jint, jintArray, jlong, jobject, jvalue, JNIEnv};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Whether a thread is in `park`.
static PARKED: AtomicBool = AtomicBool::new(false);
/// Whether the thread in `park` is to return.
static RELEASED: AtomicBool = AtomicBool::new(false);

/// Stays in native code until `unpark` is called, with no word to the VM meanwhile.
#[no_mangle]
pub extern "system" fn Java_samples_gc_GcNativeCodeExample_park(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    PARKED.store(true, Ordering::SeqCst);
    while !RELEASED.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(1));
    }
    PARKED.store(false, Ordering::SeqCst);
}

#[no_mangle]
pub extern "system" fn Java_samples_gc_GcNativeCodeExample_isParked(
    _env: *mut JNIEnv,
    _class: jclass,
) -> bool {
    PARKED.load(Ordering::SeqCst)
}

#[no_mangle]
pub extern "system" fn Java_samples_gc_GcNativeCodeExample_unpark(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    RELEASED.store(true, Ordering::SeqCst);
}

/// Makes an array of `length` ints that count up from `first`, holds it by nothing but its local
/// reference while it sleeps for `millis`, and returns it.
#[no_mangle]
pub extern "system" fn Java_samples_gc_GcNativeCodeExample_heldThroughANap(
    env: *mut JNIEnv,
    _class: jclass,
    first: jint,
    length: jint,
    millis: jint,
) -> jintArray {
    unsafe {
        let jni = &(*(*env)).v24;
        let values: Vec<jint> = (first..first + length).collect();
        let array = (jni.NewIntArray)(env, length);
        (jni.SetIntArrayRegion)(env, array, 0, length, values.as_ptr());
        std::thread::sleep(Duration::from_millis(millis as u64));
        array
    }
}

/// Calls back into the VM over and over, `rounds` times: makes an array, has the static method
/// `between` of the class run Java code with the number of the round, and reads the array back.
/// It keeps the last few arrays by local references only. Returns the sum of what it read and of
/// what the method returned.
#[no_mangle]
pub extern "system" fn Java_samples_gc_GcNativeCodeExample_callBack(
    env: *mut JNIEnv,
    class: jclass,
    rounds: jint,
) -> jlong {
    const KEPT: usize = 4;
    const LENGTH: jint = 256;
    unsafe {
        let jni = &(*(*env)).v24;
        let between = (jni.GetStaticMethodID)(env, class, c"between".as_ptr(), c"(I)I".as_ptr());
        let mut kept: [jobject; KEPT] = [std::ptr::null_mut(); KEPT];
        let mut sum: jlong = 0;
        for round in 0..rounds {
            let values: Vec<jint> = (round..round + LENGTH).collect();
            let array = (jni.NewIntArray)(env, LENGTH);
            (jni.SetIntArrayRegion)(env, array, 0, LENGTH, values.as_ptr());

            let slot = round as usize % KEPT;
            if !kept[slot].is_null() {
                (jni.DeleteLocalRef)(env, kept[slot]);
            }
            kept[slot] = array;

            let argument = [jvalue { i: round }];
            sum += (jni.CallStaticIntMethodA)(env, class, between, argument.as_ptr()) as jlong;

            // every array that is kept is what it was made as, whatever was collected meanwhile
            for array in kept.iter().filter(|array| !array.is_null()) {
                let mut read = [0 as jint; LENGTH as usize];
                (jni.GetIntArrayRegion)(env, *array, 0, LENGTH, read.as_mut_ptr());
                if (jni.GetArrayLength)(env, *array) != LENGTH || read[1] != read[0] + 1 {
                    return -1;
                }
                sum += read[0] as jlong;
            }
        }
        sum
    }
}

/// Makes `megabytes` arrays of a megabyte each, one after the other, and drops each for the next.
/// After every one of them it has the static method `usedAfterACollection` of the class collect,
/// and returns the most that method ever found on the heap.
#[no_mangle]
pub extern "system" fn Java_samples_gc_GcNativeCodeExample_makeAndDrop(
    env: *mut JNIEnv,
    class: jclass,
    megabytes: jint,
) -> jlong {
    unsafe {
        let jni = &(*(*env)).v24;
        let used = (jni.GetStaticMethodID)(
            env,
            class,
            c"usedAfterACollection".as_ptr(),
            c"()J".as_ptr(),
        );
        let mut most: jlong = 0;
        for _ in 0..megabytes {
            let array = (jni.NewByteArray)(env, 1 << 20);
            (jni.DeleteLocalRef)(env, array);
            most = most.max((jni.CallStaticLongMethodA)(
                env,
                class,
                used,
                std::ptr::null(),
            ));
        }
        most
    }
}
