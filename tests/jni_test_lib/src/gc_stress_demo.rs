//! The natives of `GcStressExample`: a weak global reference kept from one call to another, by
//! which a program can tell that its object was collected.

use jni::sys::{jclass, jobject, JNIEnv};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The weak global reference, as the number its token is.
static KEPT: AtomicUsize = AtomicUsize::new(0);

/// Keeps a weak global reference to `object` for the calls to come.
#[no_mangle]
pub extern "system" fn Java_samples_gc_GcStressExample_keepWeakly(
    env: *mut JNIEnv,
    _class: jclass,
    object: jobject,
) {
    let weak = unsafe { ((*(*env)).v24.NewWeakGlobalRef)(env, object) };
    KEPT.store(weak as usize, Ordering::SeqCst);
}

/// Returns the kept reference as it is, for the VM to make an object of: null once the object was
/// collected.
#[no_mangle]
pub extern "system" fn Java_samples_gc_GcStressExample_kept(
    _env: *mut JNIEnv,
    _class: jclass,
) -> jobject {
    KEPT.load(Ordering::SeqCst) as jobject
}
