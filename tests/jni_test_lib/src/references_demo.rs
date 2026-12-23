//! The natives of `JniReferencesDemo`: local, global and weak global references, and the frames
//! local ones are made in.

use jni::sys::{jclass, jint, jintArray, jobject, jvalue, JNIEnv, JNI_FALSE};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The kinds as `GetObjectRefType` numbers them, which is how the demo names them too.
const LOCAL: jint = 1;
const GLOBAL: jint = 2;
const WEAK_GLOBAL: jint = 3;

/// A reference kept from one call to another, as the number its token is.
static KEPT: AtomicUsize = AtomicUsize::new(0);

fn kept() -> jobject {
    KEPT.load(Ordering::SeqCst) as jobject
}

fn keep(reference: jobject) {
    KEPT.store(reference as usize, Ordering::SeqCst);
}

unsafe fn ref_type(env: *mut JNIEnv, reference: jobject) -> jint {
    ((*(*env)).v24.GetObjectRefType)(env, reference) as jint
}

unsafe fn is_same(env: *mut JNIEnv, first: jobject, second: jobject) -> jint {
    ((*(*env)).v24.IsSameObject)(env, first, second) as jint
}

unsafe fn int_array(env: *mut JNIEnv, values: &[jint]) -> jintArray {
    let jni = &(*(*env)).v24;
    let array = (jni.NewIntArray)(env, values.len() as jint);
    (jni.SetIntArrayRegion)(env, array, 0, values.len() as jint, values.as_ptr());
    array
}

/// A new reference to `object` of `kind`.
unsafe fn new_reference(env: *mut JNIEnv, object: jobject, kind: jint) -> jobject {
    let jni = &(*(*env)).v24;
    match kind {
        LOCAL => (jni.NewLocalRef)(env, object),
        GLOBAL => (jni.NewGlobalRef)(env, object),
        WEAK_GLOBAL => (jni.NewWeakGlobalRef)(env, object),
        _ => null_mut(),
    }
}

unsafe fn delete_reference(env: *mut JNIEnv, reference: jobject, kind: jint) {
    let jni = &(*(*env)).v24;
    match kind {
        LOCAL => (jni.DeleteLocalRef)(env, reference),
        GLOBAL => (jni.DeleteGlobalRef)(env, reference),
        WEAK_GLOBAL => (jni.DeleteWeakGlobalRef)(env, reference),
        _ => {}
    }
}

/// What `GetObjectRefType` says of the argument, of a reference of each kind made to it, and of
/// each of those once deleted.
#[no_mangle]
pub extern "system" fn Java_samples_javacore_loadlibrary_references_JniReferencesDemo_refTypes(
    env: *mut JNIEnv,
    _class: jclass,
    object: jobject,
) -> jintArray {
    unsafe {
        let made = [LOCAL, GLOBAL, WEAK_GLOBAL].map(|kind| new_reference(env, object, kind));
        let mut types = vec![ref_type(env, object)];
        types.extend(made.map(|reference| ref_type(env, reference)));
        for (reference, kind) in made.into_iter().zip([LOCAL, GLOBAL, WEAK_GLOBAL]) {
            delete_reference(env, reference, kind);
        }
        types.extend(made.map(|reference| ref_type(env, reference)));
        int_array(env, &types)
    }
}

/// Whether the references made to `object` are each one of their own, are all to `object`, none
/// to `other`, and none to nothing; and whether two null references are to the same nothing.
#[no_mangle]
pub extern "system" fn Java_samples_javacore_loadlibrary_references_JniReferencesDemo_sameObject(
    env: *mut JNIEnv,
    _class: jclass,
    object: jobject,
    other: jobject,
) -> jintArray {
    unsafe {
        let kinds = [LOCAL, LOCAL, GLOBAL, GLOBAL, WEAK_GLOBAL, WEAK_GLOBAL];
        let mut references = vec![object];
        references.extend(kinds.map(|kind| new_reference(env, object, kind)));

        let each_its_own = references.iter().enumerate().all(|(index, reference)| {
            !reference.is_null() && !references[..index].contains(reference)
        });
        let all = |same: jint, to: jobject| {
            references
                .iter()
                .all(|reference| is_same(env, *reference, to) == same)
        };
        let results = [
            each_its_own as jint,
            all(1, object) as jint,
            all(0, other) as jint,
            all(0, null_mut()) as jint,
            is_same(env, null_mut(), null_mut()),
        ];

        for (reference, kind) in references[1..].iter().zip(kinds) {
            delete_reference(env, *reference, kind);
        }
        int_array(env, &results)
    }
}

/// Keeps a new reference to `object` of `kind` for the calls to come.
#[no_mangle]
pub extern "system" fn Java_samples_javacore_loadlibrary_references_JniReferencesDemo_keep(
    env: *mut JNIEnv,
    _class: jclass,
    object: jobject,
    kind: jint,
) {
    unsafe { keep(new_reference(env, object, kind)) }
}

#[no_mangle]
pub extern "system" fn Java_samples_javacore_loadlibrary_references_JniReferencesDemo_keptRefType(
    env: *mut JNIEnv,
    _class: jclass,
) -> jint {
    unsafe { ref_type(env, kept()) }
}

#[no_mangle]
pub extern "system" fn Java_samples_javacore_loadlibrary_references_JniReferencesDemo_keptIs(
    env: *mut JNIEnv,
    _class: jclass,
    object: jobject,
) -> jint {
    unsafe { is_same(env, kept(), object) }
}

/// Returns the kept reference as it is, of whatever kind, for the VM to make an object of.
#[no_mangle]
pub extern "system" fn Java_samples_javacore_loadlibrary_references_JniReferencesDemo_kept(
    _env: *mut JNIEnv,
    _class: jclass,
) -> jobject {
    kept()
}

#[no_mangle]
pub extern "system" fn Java_samples_javacore_loadlibrary_references_JniReferencesDemo_deleteKept(
    env: *mut JNIEnv,
    _class: jclass,
    kind: jint,
) {
    unsafe { delete_reference(env, kept(), kind) }
}

/// `PopLocalFrame` with no frame pushed, with a reference of the frame it ends, and with null.
#[no_mangle]
pub extern "system" fn Java_samples_javacore_loadlibrary_references_JniReferencesDemo_frames(
    env: *mut JNIEnv,
    _class: jclass,
    object: jobject,
) -> jintArray {
    unsafe {
        let jni = &(*(*env)).v24;
        let unpushed = (jni.PopLocalFrame)(env, object);

        let pushed = (jni.PushLocalFrame)(env, 4);
        let inner = (jni.NewLocalRef)(env, object);
        let result = (jni.PopLocalFrame)(env, inner);

        (jni.PushLocalFrame)(env, 0);
        let dropped = (jni.NewLocalRef)(env, object);
        let nothing = (jni.PopLocalFrame)(env, null_mut());

        let results = [
            (unpushed == object) as jint,
            ref_type(env, object),
            pushed,
            (result != inner) as jint,
            ref_type(env, inner),
            ref_type(env, result),
            is_same(env, result, object),
            nothing.is_null() as jint,
            ref_type(env, dropped),
        ];
        int_array(env, &results)
    }
}

/// The capacities `EnsureLocalCapacity` and `PushLocalFrame` take and refuse, and whether a
/// refusal leaves an exception pending.
#[no_mangle]
pub extern "system" fn Java_samples_javacore_loadlibrary_references_JniReferencesDemo_capacities(
    env: *mut JNIEnv,
    _class: jclass,
) -> jintArray {
    unsafe {
        let jni = &(*(*env)).v24;
        let ensured =
            [16, 0, 65536, 65537, -1].map(|capacity| (jni.EnsureLocalCapacity)(env, capacity));
        let refused = [65537, -1, jint::MAX].map(|capacity| (jni.PushLocalFrame)(env, capacity));
        let taken = (jni.PushLocalFrame)(env, 65536);
        (jni.PopLocalFrame)(env, null_mut());
        let pending = ((jni.ExceptionCheck)(env) != JNI_FALSE) as jint;

        let mut results = ensured.to_vec();
        results.extend(refused);
        results.extend([taken, pending]);
        int_array(env, &results)
    }
}

/// Makes `count` local references and deletes none: how many of them are still to `object`.
#[no_mangle]
pub extern "system" fn Java_samples_javacore_loadlibrary_references_JniReferencesDemo_manyLocals(
    env: *mut JNIEnv,
    _class: jclass,
    object: jobject,
    count: jint,
) -> jint {
    unsafe {
        let references: Vec<jobject> = (0..count)
            .map(|_| new_reference(env, object, LOCAL))
            .collect();
        references
            .iter()
            .filter(|reference| is_same(env, **reference, object) == 1)
            .count() as jint
    }
}

/// Makes a reference, starts a frame it never ends, and calls `reenter`, which comes back here
/// until `depth` is used up, or `fail`, which throws: what the reference is after the call.
#[no_mangle]
pub extern "system" fn Java_samples_javacore_loadlibrary_references_JniReferencesDemo_nested(
    env: *mut JNIEnv,
    class: jclass,
    object: jobject,
    depth: jint,
) -> jint {
    unsafe {
        let jni = &(*(*env)).v24;
        let local = (jni.NewLocalRef)(env, object);
        (jni.PushLocalFrame)(env, 2);
        (jni.NewLocalRef)(env, object);
        if depth > 0 {
            let reenter = (jni.GetStaticMethodID)(
                env,
                class,
                c"reenter".as_ptr(),
                c"(Ljava/lang/Object;I)I".as_ptr(),
            );
            let arguments = [jvalue { l: object }, jvalue { i: depth - 1 }];
            let inner = (jni.CallStaticIntMethodA)(env, class, reenter, arguments.as_ptr());
            if inner != LOCAL {
                return inner;
            }
        } else {
            let fail = (jni.GetStaticMethodID)(env, class, c"fail".as_ptr(), c"()V".as_ptr());
            (jni.CallStaticVoidMethodA)(env, class, fail, null_mut());
            (jni.ExceptionClear)(env);
        }
        ref_type(env, local)
    }
}

/// Keeps a local reference and has another thread look at it: what it is there, and here.
#[no_mangle]
pub extern "system" fn Java_samples_javacore_loadlibrary_references_JniReferencesDemo_confined(
    env: *mut JNIEnv,
    class: jclass,
    object: jobject,
) -> jintArray {
    unsafe {
        let jni = &(*(*env)).v24;
        keep((jni.NewLocalRef)(env, object));
        let on_another_thread = (jni.GetStaticMethodID)(
            env,
            class,
            c"keptRefTypeOnAnotherThread".as_ptr(),
            c"()I".as_ptr(),
        );
        let there = (jni.CallStaticIntMethodA)(env, class, on_another_thread, null_mut());
        int_array(env, &[there, ref_type(env, kept())])
    }
}
