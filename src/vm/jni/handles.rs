//! The references native code holds to Java objects (JNI, "Global and Local References").
//!
//! Native code does not get to see where an object is on the heap. A `jobject` is a token the VM
//! made for one reference, and resolves each time native code hands it back. That is how the VM
//! knows every object native code can still reach, and tells a weak global reference, which must
//! not keep its object alive, from the object itself.
//!
//! A token is the id of its reference above two bits that tell which kind it is, as HotSpot tags
//! its handles. The ids of all the references of all the threads come from one counter and none is
//! given out twice. So a token used when its reference is no more, a local one after its frame is
//! gone or a global one after it is deleted, or on another thread than the one its local reference
//! belongs to, resolves to nothing, not to whatever took its place.
//!
//! A local reference is only valid on the thread that made it, so each thread keeps its own, in
//! its [`LocalFrames`](crate::vm::jni::local_frames::LocalFrames), and takes no lock to get to
//! them. Global and weak global references are shared, and live here.
//!
//! Only native code the VM did not come with sees any of this. The VM's own natives are written
//! against the heap, and take and return their references as they are there.

use crate::vm::jni::java_thread::JavaThread;
use crate::vm::jni::utils::set_pending_internal_error;
use jni_sys::{jobject, jobjectRefType, jweak};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::LazyLock;

/// How many of a token's low bits tell the kind of its reference.
const KIND_BITS: u32 = 2;
const KIND_MASK: usize = (1 << KIND_BITS) - 1;

/// What a token's kind bits hold: the kind as `GetObjectRefType` numbers it, which leaves zero,
/// the bits of a null reference, to no kind at all.
const LOCAL: usize = jobjectRefType::JNILocalRefType as usize;
const GLOBAL: usize = jobjectRefType::JNIGlobalRefType as usize;
const WEAK_GLOBAL: usize = jobjectRefType::JNIWeakGlobalRefType as usize;

/// The id of the next reference. On the 64-bit platforms the VM builds for there are 2^62 of
/// them, more than any run gets through.
static NEXT_ID: AtomicUsize = AtomicUsize::new(1);

/// The global and the weak global references, each with the object it refers to, by id.
#[derive(Default)]
struct Globals {
    strong: HashMap<usize, i32>,
    weak: HashMap<usize, i32>,
}

static GLOBALS: LazyLock<Mutex<Globals>> = LazyLock::new(Mutex::default);

/// An id for a new reference of any kind.
pub(super) fn next_id() -> usize {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

fn token(kind: usize, id: usize) -> jobject {
    // only ever a number: no token is the address of anything
    ((id << KIND_BITS) | kind) as jobject
}

/// The kind bits and the id of the reference `reference` is the token of.
fn parts(reference: jobject) -> (usize, usize) {
    let token = reference as usize;
    (token & KIND_MASK, token >> KIND_BITS)
}

/// The object the reference behind `reference` refers to, `None` if there is no such reference,
/// or none anymore.
fn target(reference: jobject) -> Option<i32> {
    match parts(reference) {
        (LOCAL, id) => JavaThread::with_jni_locals(|locals| locals.target(id)),
        (GLOBAL, id) => GLOBALS.lock().strong.get(&id).copied(),
        (WEAK_GLOBAL, id) => GLOBALS.lock().weak.get(&id).copied(),
        _ => None,
    }
}

/// The object `reference` refers to, as the heap knows it: zero for null. Zero as well, with an
/// `InternalError` pending, for a token that is no reference of the current thread's, which
/// HotSpot would crash on or, worse, take for another object.
///
/// A weak global reference does not keep its object on the heap, and whoever asks for the object
/// goes on to work with it, which may run Java or make room on the heap. So the object is held
/// in flight from here on, until the function of the JNI that asked returns, or the instruction
/// is done whose native method returned the reference.
pub(crate) fn resolve(reference: jobject) -> i32 {
    if reference.is_null() {
        return 0;
    }
    let target = target(reference).unwrap_or_else(|| {
        set_pending_internal_error(&format!("Invalid JNI reference {:#x}", reference as usize));
        0
    });
    if parts(reference).0 == WEAK_GLOBAL {
        JavaThread::hold_in_flight(target);
    }
    target
}

/// A new local reference to `target` in the current thread's innermost frame, null for no object.
pub(crate) fn new_local(target: i32) -> jobject {
    if target == 0 {
        return null_mut();
    }
    token(
        LOCAL,
        JavaThread::with_jni_locals(|locals| locals.add(target)),
    )
}

/// A new global reference to `target`, null for no object.
pub(super) fn new_global(target: i32) -> jobject {
    if target == 0 {
        return null_mut();
    }
    let id = next_id();
    GLOBALS.lock().strong.insert(id, target);
    token(GLOBAL, id)
}

/// A new weak global reference to `target`, null for no object.
pub(super) fn new_weak_global(target: i32) -> jweak {
    if target == 0 {
        return null_mut();
    }
    let id = next_id();
    GLOBALS.lock().weak.insert(id, target);
    token(WEAK_GLOBAL, id)
}

/// Ends the local reference `reference` of the current thread. Anything else is left alone, as
/// by the other two.
pub(super) fn delete_local(reference: jobject) {
    if let (LOCAL, id) = parts(reference) {
        JavaThread::with_jni_locals(|locals| locals.delete(id));
    }
}

/// Ends the global reference `reference`.
pub(super) fn delete_global(reference: jobject) {
    if let (GLOBAL, id) = parts(reference) {
        GLOBALS.lock().strong.remove(&id);
    }
}

/// Ends the weak global reference `reference`.
pub(super) fn delete_weak_global(reference: jweak) {
    if let (WEAK_GLOBAL, id) = parts(reference) {
        GLOBALS.lock().weak.remove(&id);
    }
}

/// The object of every global reference: native code may ask for any of them at any time.
pub(crate) fn global_targets() -> Vec<i32> {
    GLOBALS.lock().strong.values().copied().collect()
}

/// Has every weak global reference to an object `is_live` does not vouch for refer to nothing.
/// The reference itself stays, for native code to find null behind and to delete.
pub(crate) fn clear_weak_globals(mut is_live: impl FnMut(i32) -> bool) {
    for target in GLOBALS.lock().weak.values_mut() {
        if !is_live(*target) {
            *target = 0;
        }
    }
}

/// The kind of the reference `reference` is the token of, invalid for null and for a reference
/// that is no more.
pub(super) fn ref_type(reference: jobject) -> jobjectRefType {
    match (target(reference), parts(reference).0) {
        (Some(_), LOCAL) => jobjectRefType::JNILocalRefType,
        (Some(_), GLOBAL) => jobjectRefType::JNIGlobalRefType,
        (Some(_), WEAK_GLOBAL) => jobjectRefType::JNIWeakGlobalRefType,
        _ => jobjectRefType::JNIInvalidRefType,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::jni::local_frames::NativeFrame;

    const INVALID: usize = jobjectRefType::JNIInvalidRefType as usize;

    /// What `GetObjectRefType` says of `reference`, as a number: `jobjectRefType` has no `==`.
    fn kind_of(reference: jobject) -> usize {
        ref_type(reference) as usize
    }

    #[test]
    fn should_resolve_a_reference_of_each_kind_to_its_object() {
        let _frame = NativeFrame::enter();
        let local = new_local(7);
        let global = new_global(8);
        let weak = new_weak_global(9);

        assert_eq!(target(local), Some(7));
        assert_eq!(target(global), Some(8));
        assert_eq!(target(weak), Some(9));
        assert_eq!(kind_of(local), LOCAL);
        assert_eq!(kind_of(global), GLOBAL);
        assert_eq!(kind_of(weak), WEAK_GLOBAL);

        delete_global(global);
        delete_weak_global(weak);
    }

    #[test]
    fn should_make_no_reference_to_no_object() {
        assert!(new_local(0).is_null());
        assert!(new_global(0).is_null());
        assert!(new_weak_global(0).is_null());
        assert_eq!(resolve(null_mut()), 0);
        assert_eq!(kind_of(null_mut()), INVALID);
    }

    #[test]
    fn should_give_each_reference_to_an_object_a_token_of_its_own() {
        let _frame = NativeFrame::enter();
        let first = new_local(7);
        let second = new_local(7);
        let global = new_global(7);

        assert_ne!(first, second);
        assert_ne!(first, global);
        // and none of them is the object's place on the heap
        assert_ne!(first as usize, 7);

        delete_global(global);
    }

    #[test]
    fn should_not_resolve_a_deleted_reference() {
        let _frame = NativeFrame::enter();
        let local = new_local(7);
        let global = new_global(8);
        let weak = new_weak_global(9);

        delete_local(local);
        delete_global(global);
        delete_weak_global(weak);

        for reference in [local, global, weak] {
            assert_eq!(target(reference), None);
            assert_eq!(kind_of(reference), INVALID);
        }
    }

    #[test]
    fn should_delete_a_reference_only_as_the_kind_it_is() {
        let _frame = NativeFrame::enter();
        let local = new_local(7);
        let global = new_global(8);

        delete_global(local);
        delete_weak_global(local);
        delete_local(global);
        delete_weak_global(global);

        assert_eq!(target(local), Some(7));
        assert_eq!(target(global), Some(8));
        delete_global(global);
    }

    #[test]
    fn should_not_resolve_a_local_reference_on_another_thread() {
        let _frame = NativeFrame::enter();
        // a token is sent as the number it is: a `jobject` is a pointer, which no thread takes
        let local = new_local(7) as usize;
        let global = new_global(8) as usize;

        let (local_there, global_there) = std::thread::spawn(move || {
            let _frame = NativeFrame::enter();
            // the thread has a local reference of its own, which the token must not be taken for
            new_local(9);
            (target(local as jobject), target(global as jobject))
        })
        .join()
        .unwrap();

        assert_eq!(local_there, None);
        assert_eq!(global_there, Some(8));
        delete_global(global as jobject);
    }

    #[test]
    fn should_list_what_global_references_hold_and_not_what_weak_ones_do() {
        let global = new_global(1_000_001);
        let weak = new_weak_global(1_000_002);

        let held = global_targets();
        assert!(held.contains(&1_000_001));
        assert!(!held.contains(&1_000_002));

        delete_global(global);
        delete_weak_global(weak);
        assert!(!global_targets().contains(&1_000_001));
    }

    #[test]
    fn should_have_a_weak_global_reference_to_a_dead_object_refer_to_nothing() {
        let to_dead = new_weak_global(1_000_003);
        let to_live = new_weak_global(1_000_004);
        let global = new_global(1_000_003);

        clear_weak_globals(|reference| reference != 1_000_003);

        // still a reference, and to no object now: null to whoever resolves it
        assert_eq!(target(to_dead), Some(0));
        assert_eq!(kind_of(to_dead), WEAK_GLOBAL);
        assert_eq!(resolve(to_dead), 0);
        assert_eq!(target(to_live), Some(1_000_004));
        // a global reference is not the collector's to clear
        assert_eq!(target(global), Some(1_000_003));

        delete_weak_global(to_dead);
        delete_weak_global(to_live);
        delete_global(global);
    }

    #[test]
    fn should_hold_in_flight_what_a_weak_global_reference_is_resolved_to() {
        let roots = || JavaThread::roots(JavaThread::frame_roots());
        let _frame = NativeFrame::enter();
        let in_flight = JavaThread::in_flight();
        let (local, global, weak) = (new_local(9101), new_global(9102), new_weak_global(9103));

        // what a local or a global reference refers to is held by the reference
        assert_eq!(resolve(local), 9101);
        assert_eq!(resolve(global), 9102);
        assert!(!roots().contains(&9101) && !roots().contains(&9102));

        // what a weak one refers to is held by nothing but whoever is working with it
        assert_eq!(resolve(weak), 9103);
        assert!(roots().contains(&9103));
        in_flight.release();
        assert!(!roots().contains(&9103));

        delete_global(global);
        delete_weak_global(weak);
    }

    #[test]
    fn should_not_take_a_number_for_a_reference() {
        // no kind bits: an object's place on the heap, say, which a `jobject` was before
        assert_eq!(target(8 as jobject), None);
        assert_eq!(target((7usize << KIND_BITS) as jobject), None);
        // the bits of a kind, and an id no reference of that kind has: other tests make
        // references of their own meanwhile, so it is one that is given out to nobody here
        let id = next_id();
        for kind in [LOCAL, GLOBAL, WEAK_GLOBAL] {
            assert_eq!(target(token(kind, id)), None);
        }
    }
}
