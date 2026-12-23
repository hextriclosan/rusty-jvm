use crate::vm::exception::pending_helpers::set_pending_null_pointer_exception_with_message;
use crate::vm::jni::handles;
use crate::vm::monitor;
use jni_sys::{jint, jobject, JNIEnv, JNI_ERR, JNI_OK};

pub(super) extern "system" fn monitor_enter(_env: *mut JNIEnv, object: jobject) -> jint {
    let object_ref = handles::resolve(object);
    if object_ref == 0 {
        set_pending_null_pointer_exception_with_message("monitor object is null")
            .expect("Failed to create NullPointerException");
        return JNI_ERR;
    }
    monitor::enter(object_ref);
    JNI_OK
}

pub(super) extern "system" fn monitor_exit(_env: *mut JNIEnv, object: jobject) -> jint {
    let object_ref = handles::resolve(object);
    if object_ref == 0 {
        set_pending_null_pointer_exception_with_message("monitor object is null")
            .expect("Failed to create NullPointerException");
        return JNI_ERR;
    }
    let owned = monitor::holds_lock(object_ref);
    monitor::exit(object_ref).expect("Failed to exit monitor");
    if owned {
        JNI_OK
    } else {
        JNI_ERR
    }
}
