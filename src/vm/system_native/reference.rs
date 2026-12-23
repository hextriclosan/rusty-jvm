//! The natives of `java.lang.ref.Reference`, and of `PhantomReference`, which declares two of
//! them again for itself. What the garbage collector does with reference objects is in
//! [`gc::references`].

use crate::vm::error::Result;
use crate::vm::gc;
use crate::vm::heap::heap::HEAP;
use crate::vm::jni::java_thread::JavaThread;

const REFERENCE: &str = "java/lang/ref/Reference";
const REFERENT: &str = "referent";

/// `java.lang.ref.Reference.clear0()V` and `java.lang.ref.PhantomReference.clear0()V`
///
/// Clears the reference: after it, `get()` yields null and `refersTo0` matches a null argument
/// only. A reference a program clears itself is of no more interest to the collector, which does
/// not put it on its queue.
pub(crate) fn clear0(this: i32) -> Result<()> {
    HEAP.set_object_field_value(this, REFERENCE, REFERENT, vec![0])
}

/// `java.lang.ref.Reference.get0()Ljava/lang/Object;` (JDK 26+)
///
/// The referent, null once the reference was cleared, by the program or by the collector.
pub(crate) fn get0(this: i32) -> Result<i32> {
    Ok(HEAP.get_object_field_value(this, REFERENCE, REFERENT)?[0])
}

/// `java.lang.ref.Reference.refersTo0(Ljava/lang/Object;)Z` and
/// `java.lang.ref.PhantomReference.refersTo0(Ljava/lang/Object;)Z`
///
/// True when this reference still refers to `o`, or was cleared and `o` is null. It is how a
/// program reads a phantom reference, whose `get()` yields null always, and how
/// `ThreadLocalMap.getEntry` matches a key.
pub(crate) fn refers_to0(this: i32, o: i32) -> Result<bool> {
    let referent = HEAP.get_object_field_value(this, REFERENCE, REFERENT)?[0];
    Ok(referent == o)
}

/// `java.lang.ref.Reference.waitForReferencePendingList()V`
///
/// The Reference Handler calls this to wait for the references the collector cleared.
pub(crate) fn wait_for_reference_pending_list() -> Result<()> {
    gc::references::wait_for_pending();
    Ok(())
}

/// `java.lang.ref.Reference.hasReferencePendingList()Z`
pub(crate) fn has_reference_pending_list() -> Result<bool> {
    Ok(gc::references::has_pending())
}

/// `java.lang.ref.Reference.getAndClearReferencePendingList()Ljava/lang/ref/Reference;`
///
/// The first of the references the collector cleared, which refers to the next by its
/// `discovered` field, and so on; null if there is none. They are the caller's from here on, and
/// in flight until the call has put the first of them on its stack.
pub(crate) fn get_and_clear_reference_pending_list() -> Result<i32> {
    let first = gc::references::take_pending();
    JavaThread::hold_in_flight(first);
    Ok(first)
}
