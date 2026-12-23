use crate::vm::jni::handles;
use crate::vm::jni::java_thread::JavaThread;
use jni_sys::{jint, jobject, jweak, JNIEnv, JNI_ERR, JNI_OK};

/// HotSpot's `MaxJNILocalCapacity`: the most local references native code may ask room for in one
/// go. It bounds what is asked for, not how many references a frame ends up with.
const MAX_LOCAL_CAPACITY: jint = 65536;

/// `capacity` as a number of references, `None` for one HotSpot refuses.
fn local_capacity(capacity: jint) -> Option<usize> {
    usize::try_from(capacity)
        .ok()
        .filter(|_| capacity <= MAX_LOCAL_CAPACITY)
}

fn status(done: bool) -> jint {
    if done {
        JNI_OK
    } else {
        JNI_ERR
    }
}

pub(super) extern "system" fn push_local_frame(_env: *mut JNIEnv, capacity: jint) -> jint {
    status(
        local_capacity(capacity)
            .is_some_and(|capacity| JavaThread::with_jni_locals(|locals| locals.push(capacity))),
    )
}

/// Like HotSpot's, it does nothing, and returns `result` as it is, where there is no frame that
/// `PushLocalFrame` started.
pub(super) extern "system" fn pop_local_frame(_env: *mut JNIEnv, result: jobject) -> jobject {
    if !JavaThread::with_jni_locals(|locals| locals.in_pushed_frame()) {
        return result;
    }
    // while the frame, which `result` may be of, is still there
    let target = handles::resolve(result);
    JavaThread::with_jni_locals(|locals| locals.pop());
    handles::new_local(target)
}

pub(super) extern "system" fn ensure_local_capacity(_env: *mut JNIEnv, capacity: jint) -> jint {
    status(local_capacity(capacity).is_some_and(|capacity| {
        JavaThread::with_jni_locals(|locals| locals.ensure_capacity(capacity))
    }))
}

/// Null for a null reference, and for a weak global one whose object is gone.
pub(super) extern "system" fn new_local_ref(_env: *mut JNIEnv, reference: jobject) -> jobject {
    handles::new_local(handles::resolve(reference))
}

pub(super) extern "system" fn delete_local_ref(_env: *mut JNIEnv, reference: jobject) {
    handles::delete_local(reference);
}

/// Null for a null reference, and for a weak global one whose object is gone.
pub(super) extern "system" fn new_global_ref(_env: *mut JNIEnv, reference: jobject) -> jobject {
    handles::new_global(handles::resolve(reference))
}

pub(super) extern "system" fn delete_global_ref(_env: *mut JNIEnv, reference: jobject) {
    handles::delete_global(reference);
}

/// Null for a null reference, and for a weak global one whose object is gone.
pub(super) extern "system" fn new_weak_global_ref(_env: *mut JNIEnv, reference: jobject) -> jweak {
    handles::new_weak_global(handles::resolve(reference))
}

pub(super) extern "system" fn delete_weak_global_ref(_env: *mut JNIEnv, reference: jweak) {
    handles::delete_weak_global(reference);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_take_the_capacities_hotspot_takes() {
        assert_eq!(local_capacity(0), Some(0));
        assert_eq!(local_capacity(16), Some(16));
        assert_eq!(local_capacity(MAX_LOCAL_CAPACITY), Some(65536));
        assert_eq!(local_capacity(MAX_LOCAL_CAPACITY + 1), None);
        assert_eq!(local_capacity(-1), None);
    }
}
