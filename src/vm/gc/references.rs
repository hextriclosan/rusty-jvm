//! The reference objects of `java.lang.ref`: what the collector makes of a `SoftReference`, a
//! `WeakReference`, a `PhantomReference` or the `Finalizer` of an object to be finalized, whose
//! `referent` field is not like other fields.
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
//! # Final references
//!
//! An object with a finalizer has a `Finalizer` made of it, a `FinalReference`, when it is
//! constructed ([`finalization`](super::finalization)). Its referent is set aside like that of
//! a weak reference. If the object turns out to be garbage, though, it is not taken: the
//! collector goes on from it and finds it and all it refers to after all, and hands the
//! reference to the Reference Handler **with its referent** ([`hand_to_finalizer`]), for the
//! Finalizer thread to call `finalize()` on.
//!
//! That happens once. A reference that was handed over is no longer *active*, which its `next`
//! field tells by referring to something, and from then on it holds its referent like any
//! object holds what it refers to. The Finalizer thread clears it when the finalizer has run,
//! and the object is garbage at the next collection, or it is not, if its finalizer has put it
//! where the program gets at it.
//!
//! # In which order
//!
//! Weak references are cleared before the objects to be finalized are gone on from, phantom
//! ones after. So a weak reference to an object that is about to be finalized is cleared
//! already as its finalizer runs, and so is one to whatever only that object refers to. A
//! phantom reference is cleared only when the object is gone for good, at a later collection.
//! Weak global references of the JNI are cleared with the phantom ones.

use crate::vm::error::Result;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::JavaInstance;
use crate::vm::safepoint;
use parking_lot::{Condvar, Mutex};

const REFERENCE: &str = "java/lang/ref/Reference";
const SOFT_REFERENCE: &str = "java/lang/ref/SoftReference";
const WEAK_REFERENCE: &str = "java/lang/ref/WeakReference";
const PHANTOM_REFERENCE: &str = "java/lang/ref/PhantomReference";
const FINAL_REFERENCE: &str = "java/lang/ref/FinalReference";
/// The field of a reference that refers to its object.
const REFERENT: &str = "referent";
/// The field of a reference that its queue chains it through, and that refers to something from
/// the moment the reference is no longer active.
const NEXT: &str = "next";
/// The field of a reference that the pending list is chained through.
const DISCOVERED: &str = "discovered";

/// How a reference object holds its referent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Strength {
    /// As long as the heap has room: a `SoftReference`.
    Soft,
    /// Not at all: a `WeakReference`.
    Weak,
    /// Until it is finalized: the `FinalReference` of an object with a finalizer.
    Final,
    /// Not at all, like a weak one, but for an object to be finalized, which it lets go of only
    /// when that object is gone for good: a `PhantomReference`.
    Phantom,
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

/// What the collector has to know of the instances of a class of reference objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ReferentField {
    /// How they hold their referents.
    pub(super) strength: Strength,
    /// Where in them the `referent` field is, as [`JavaInstance::field_place`] tells it.
    pub(super) place: (usize, usize),
    /// Where the `next` field is, which tells whether a final reference is still active.
    pub(super) next: (usize, usize),
}

/// The [`ReferentField`] of the class `instance` is one of, `None` if that is no class of
/// reference objects.
pub(super) fn referent_field(instance: &JavaInstance) -> Option<ReferentField> {
    let strength = if instance.is_instance_of(SOFT_REFERENCE) {
        Strength::Soft
    } else if instance.is_instance_of(WEAK_REFERENCE) {
        Strength::Weak
    } else if instance.is_instance_of(PHANTOM_REFERENCE) {
        Strength::Phantom
    } else if instance.is_instance_of(FINAL_REFERENCE) {
        Strength::Final
    } else {
        return None;
    };
    Some(ReferentField {
        strength,
        place: instance.field_place(REFERENCE, REFERENT)?,
        next: instance.field_place(REFERENCE, NEXT)?,
    })
}

/// The pending list: the references the collector cleared or handed over that the Reference
/// Handler has not taken yet.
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
    for &reference in references {
        HEAP.set_object_field_value(reference, REFERENCE, REFERENT, vec![0])?;
    }
    pend(references)
}

/// Puts the final references `references` on the pending list with their referents, which a
/// collection found nothing else to refer to: objects to be finalized. Each is made to refer to
/// itself by its `next` field, as HotSpot has it, which makes it inactive: no later collection
/// hands it over again. The world is stopped.
pub(super) fn hand_to_finalizer(references: &[i32]) -> Result<()> {
    for &reference in references {
        HEAP.set_object_field_value(reference, REFERENCE, NEXT, vec![reference])?;
    }
    pend(references)
}

/// Puts `references` on the pending list, before what is on it already.
fn pend(references: &[i32]) -> Result<()> {
    let Some(&first) = references.first() else {
        return Ok(());
    };
    let mut head = PENDING.head.lock();
    for (index, &reference) in references.iter().enumerate() {
        // the last of them goes before what is pending already
        let next = references.get(index + 1).copied().unwrap_or(*head);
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

/// Reference objects for the tests of the collector, which have no class library to make them of.
#[cfg(test)]
pub(super) mod testing {
    use super::*;
    use crate::vm::heap::java_instance::JavaInstanceBase;
    use crate::vm::method_area::field::FieldValue;
    use indexmap::IndexMap;

    pub(in crate::vm::gc) const FINALIZER: [&str; 2] =
        [FINAL_REFERENCE, "java/lang/ref/Finalizer"];

    /// An instance of a class that extends `java.lang.ref.Reference` by way of `classes`, which
    /// declare no fields, with `referent` as its referent.
    pub(in crate::vm::gc) fn reference_object(classes: &[&str], referent: i32) -> JavaInstance {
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

    /// Has `reference`, a reference object, refer to `next` by its `next` field.
    pub(in crate::vm::gc) fn set_next(reference: &mut JavaInstance, next: i32) {
        reference
            .set_field_value(REFERENCE, NEXT, vec![next])
            .unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{reference_object, FINALIZER};
    use super::*;
    use crate::vm::heap::java_instance::JavaInstanceBase;
    use indexmap::IndexMap;

    #[test]
    fn should_tell_how_a_reference_object_holds_its_referent() {
        for (classes, strength) in [
            (&[SOFT_REFERENCE][..], Strength::Soft),
            (&[WEAK_REFERENCE][..], Strength::Weak),
            (&[PHANTOM_REFERENCE][..], Strength::Phantom),
            // whatever extends one of them holds its referent the same way
            (
                &[WEAK_REFERENCE, "java/util/WeakHashMap$Entry"][..],
                Strength::Weak,
            ),
            (
                &[PHANTOM_REFERENCE, "jdk/internal/ref/PhantomCleanable"][..],
                Strength::Phantom,
            ),
            // the reference of an object to be finalized
            (&FINALIZER[..], Strength::Final),
        ] {
            let instance = reference_object(classes, 7);
            assert_eq!(
                referent_field(&instance),
                Some(ReferentField {
                    strength,
                    place: (1, 0), // the first field of the second class
                    next: (1, 2),  // and its third
                }),
                "{classes:?}"
            );
        }
    }

    #[test]
    fn should_take_no_other_object_for_a_reference_object() {
        let plain = JavaInstance::Base(JavaInstanceBase::new(
            0,
            16,
            IndexMap::from([("java/lang/Object".to_string(), IndexMap::new())]),
        ));
        assert_eq!(referent_field(&plain), None);
    }

    #[test]
    fn should_chain_references_for_the_reference_handler_cleared_or_to_be_finalized() {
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

        // The references of objects to be finalized go the same way, but with their referents.
        // Each refers to itself by `next` from here on, which is what tells it was handed over.
        let [fourth, fifth] = [4, 5]
            .map(|referent| HEAP.create_instance(reference_object(&FINALIZER, 1000 + referent)));
        assert_eq!(field(fourth, NEXT), 0);

        hand_to_finalizer(&[]).unwrap();
        assert!(!has_pending());

        hand_to_finalizer(&[fourth, fifth]).unwrap();
        assert_eq!(pending_head(), fourth);
        assert_eq!(field(fourth, REFERENT), 1004);
        assert_eq!(field(fifth, REFERENT), 1005);
        assert_eq!(field(fourth, NEXT), fourth);
        assert_eq!(field(fifth, NEXT), fifth);
        assert_eq!(field(fourth, DISCOVERED), fifth);
        assert_eq!(field(fifth, DISCOVERED), 0);
        assert_eq!(take_pending(), fourth);
    }
}
