//! The reference objects of `java.lang.ref`: what the collector makes of a `SoftReference`, a
//! `WeakReference` or a `PhantomReference`, whose `referent` field is not like other fields.
//!
//! The field does not keep its object on the heap by itself. As the collector follows the
//! references of an object of one of these classes, it sets the referent aside instead of
//! following it ([`Referent`]). Once it has found everything that can be reached without it, it
//! looks at what it set aside: a referent that was found some other way stays, with its reference
//! as it is. One that was not is garbage like anything else nothing refers to. Its reference is
//! *cleared*, the field set to null, and put on the *pending list* ([`clear`]).
//!
//! The pending list is how references get to their queues. It is a chain through the `discovered`
//! field of the references, which the VM holds the head of. The Reference Handler, a thread the
//! class library starts, waits for the list ([`wait_for_pending`]), takes it whole
//! ([`take_pending`]), and puts each reference on the `ReferenceQueue` it was made with, if any.
//! The rest is the library's: a `Cleaner`, a `WeakHashMap`, whoever polls a queue.
//!
//! # Soft references
//!
//! A soft reference keeps its referent as long as the heap has room. An ordinary collection
//! therefore follows the referent like any field. Only a collection that is the last thing
//! before an `OutOfMemoryError` treats soft references like weak ones, so that, as the class
//! promises, all of them have been cleared before that error is thrown
//! ([`make_room`](super::make_room)). HotSpot clears them earlier, by how long ago each was used
//! and how much room is left.
//!
//! # What is missing
//!
//! Finalization. A class with a `finalize` method would be registered with a `FinalReference`,
//! whose referent the collector would have to keep for one more round and hand to the Finalizer
//! thread; a phantom reference would then be cleared only after that. No object is registered,
//! `finalize` never runs, and a weak and a phantom reference are cleared at the same moment. A
//! `FinalReference`, should there be one, holds its referent like any other object does.

use crate::vm::error::Result;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::JavaInstance;
use crate::vm::safepoint;
use parking_lot::{Condvar, Mutex};

const REFERENCE: &str = "java/lang/ref/Reference";
const SOFT_REFERENCE: &str = "java/lang/ref/SoftReference";
const WEAK_REFERENCE: &str = "java/lang/ref/WeakReference";
const PHANTOM_REFERENCE: &str = "java/lang/ref/PhantomReference";
/// The field of a reference that refers to its object.
const REFERENT: &str = "referent";
/// The field of a reference that the pending list is chained through.
const DISCOVERED: &str = "discovered";

/// How a reference object holds its referent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Strength {
    /// As long as the heap has room: a `SoftReference`.
    Soft,
    /// Not at all: a `WeakReference` or a `PhantomReference`. They differ in what a program may
    /// do with them, and would differ in when they are cleared if objects were finalized.
    Weak,
}

/// What a collection makes of soft references.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SoftReferences {
    /// They keep their referents, as other objects keep what they refer to.
    Kept,
    /// They are cleared like weak ones: the heap has no room left.
    Cleared,
}

/// The referent of a reference object, as the collector reads it off the object instead of
/// following it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Referent {
    pub(super) strength: Strength,
    /// The object referred to, zero for a reference that was cleared.
    pub(super) object: i32,
}

/// How the instances of a class of reference objects hold their referents, and where in them the
/// `referent` field is, as [`JavaInstance::field_place`] tells it. `None` if `instance` is of no
/// such class.
pub(super) fn referent_field(instance: &JavaInstance) -> Option<(Strength, (usize, usize))> {
    let strength = if instance.is_instance_of(SOFT_REFERENCE) {
        Strength::Soft
    } else if instance.is_instance_of(WEAK_REFERENCE) || instance.is_instance_of(PHANTOM_REFERENCE)
    {
        Strength::Weak
    } else {
        return None;
    };
    Some((strength, instance.field_place(REFERENCE, REFERENT)?))
}

/// The pending list: the references the collector cleared that the Reference Handler has not
/// taken yet.
struct Pending {
    /// The first of them, zero if there is none. Each refers to the next by its `discovered`
    /// field.
    head: Mutex<i32>,
    /// Signalled when the list gets its first reference.
    filled: Condvar,
}

static PENDING: Pending = Pending {
    head: Mutex::new(0),
    filled: Condvar::new(),
};

/// The first reference of the pending list, which keeps the others on the heap: a root.
pub(super) fn pending_head() -> i32 {
    *PENDING.head.lock()
}

/// Clears the reference objects `references`, whose referents a collection found to be garbage,
/// and puts them on the pending list. The world is stopped.
pub(super) fn clear(references: &[i32]) -> Result<()> {
    let Some(&first) = references.first() else {
        return Ok(());
    };
    let mut head = PENDING.head.lock();
    for (index, &reference) in references.iter().enumerate() {
        // the last of them goes before what is pending already
        let next = references.get(index + 1).copied().unwrap_or(*head);
        HEAP.set_object_field_value(reference, REFERENCE, REFERENT, vec![0])?;
        HEAP.set_object_field_value(reference, REFERENCE, DISCOVERED, vec![next])?;
    }
    *head = first;
    PENDING.filled.notify_all();
    Ok(())
}

/// Waits until there is a reference on the pending list. There may be none again by the time
/// this returns, if another thread took the list.
pub(crate) fn wait_for_pending() {
    let mut head = PENDING.head.lock();
    while *head == 0 {
        safepoint::wait(&PENDING.filled, &mut head);
    }
}

/// Whether there is a reference on the pending list.
pub(crate) fn has_pending() -> bool {
    pending_head() != 0
}

/// Takes the pending list: returns its first reference, zero if there is none, and leaves the
/// list empty. Whoever takes it holds the references from here on.
pub(crate) fn take_pending() -> i32 {
    std::mem::take(&mut *PENDING.head.lock())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::heap::java_instance::JavaInstanceBase;
    use crate::vm::method_area::field::FieldValue;
    use indexmap::IndexMap;

    /// An instance of a class that extends `java.lang.ref.Reference` by way of `classes`, which
    /// declare no fields, with `referent` as its referent.
    fn reference_object(classes: &[&str], referent: i32) -> JavaInstance {
        let field = |descriptor: &str| FieldValue::new(descriptor.parse().unwrap()).unwrap();
        let of_reference = IndexMap::from([
            (REFERENT.to_string(), field("Ljava/lang/Object;")),
            ("queue".to_string(), field("Ljava/lang/ref/ReferenceQueue;")),
            ("next".to_string(), field("Ljava/lang/ref/Reference;")),
            (DISCOVERED.to_string(), field("Ljava/lang/ref/Reference;")),
        ]);
        let mut fields = IndexMap::from([
            ("java/lang/Object".to_string(), IndexMap::new()),
            (REFERENCE.to_string(), of_reference),
        ]);
        for class in classes {
            fields.insert(class.to_string(), IndexMap::new());
        }
        let mut instance = JavaInstance::Base(JavaInstanceBase::new(0, 32, fields));
        instance
            .set_field_value(REFERENCE, REFERENT, vec![referent])
            .unwrap();
        instance
    }

    #[test]
    fn should_tell_how_a_reference_object_holds_its_referent() {
        let referent = Some((1, 0)); // the first field of the second class
        for (classes, strength) in [
            (&[SOFT_REFERENCE][..], Strength::Soft),
            (&[WEAK_REFERENCE][..], Strength::Weak),
            (&[PHANTOM_REFERENCE][..], Strength::Weak),
            // whatever extends one of them holds its referent the same way
            (
                &[WEAK_REFERENCE, "java/util/WeakHashMap$Entry"][..],
                Strength::Weak,
            ),
            (
                &[PHANTOM_REFERENCE, "jdk/internal/ref/PhantomCleanable"][..],
                Strength::Weak,
            ),
        ] {
            let instance = reference_object(classes, 7);
            assert_eq!(
                referent_field(&instance),
                referent.map(|place| (strength, place)),
                "{classes:?}"
            );
        }
    }

    #[test]
    fn should_take_no_other_object_for_a_reference_object() {
        // the reference of an object to be finalized holds it like any object does
        let of_a_finalizer = reference_object(
            &["java/lang/ref/FinalReference", "java/lang/ref/Finalizer"],
            7,
        );
        assert_eq!(referent_field(&of_a_finalizer), None);

        let plain = JavaInstance::Base(JavaInstanceBase::new(
            0,
            16,
            IndexMap::from([("java/lang/Object".to_string(), IndexMap::new())]),
        ));
        assert_eq!(referent_field(&plain), None);
    }

    #[test]
    fn should_clear_references_and_chain_them_for_the_reference_handler() {
        let field = |reference: i32, name: &str| -> i32 {
            HEAP.get_object_field_value(reference, REFERENCE, name)
                .unwrap()[0]
        };
        let [first, second, third] = [1, 2, 3].map(|referent| {
            HEAP.create_instance(reference_object(&[WEAK_REFERENCE], 1000 + referent))
        });
        assert!(!has_pending());

        clear(&[]).unwrap();
        assert!(!has_pending());

        clear(&[first, second]).unwrap();
        assert!(has_pending());
        assert_eq!(pending_head(), first);
        assert_eq!(field(first, REFERENT), 0);
        assert_eq!(field(second, REFERENT), 0);
        assert_eq!(field(first, DISCOVERED), second);
        assert_eq!(field(second, DISCOVERED), 0);

        // what a later collection clears goes before what is still waiting
        clear(&[third]).unwrap();
        assert_eq!(pending_head(), third);
        assert_eq!(field(third, DISCOVERED), first);
        assert_eq!(field(third, REFERENT), 0);

        // there is a list, so this returns at once
        wait_for_pending();
        assert_eq!(take_pending(), third);
        assert!(!has_pending());
        assert_eq!(take_pending(), 0);
    }
}
