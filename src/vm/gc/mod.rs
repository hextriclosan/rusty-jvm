//! The garbage collector: takes off the heap the objects no Java code can get to anymore.
//!
//! It is a mark and sweep collector, and stops the world for all of its work. With every thread
//! safe ([`safepoint`]), it starts from the *roots*, the objects something outside the heap refers
//! to ([`roots`]), follows every reference from there and marks what it finds. Whatever it did not
//! find is garbage, and is taken off the heap in one sweep.
//!
//! Nothing ever moves: an object keeps its reference, the key the heap holds it under, for as
//! long as it lives, and the reference of a dead object is never given to another one. A reference
//! that outlives its object by a VM bug therefore finds nothing, not a stranger.
//!
//! # Where a collection may happen
//!
//! Only where every reference a thread holds is in a place its roots are listed from: a frame, a
//! temporary root scope, a JNI reference. That is the case at a poll of the interpreter, between
//! two instructions, and in a call of `System.gc()`, with the frame of the native method on the
//! stack; it is where every other thread stops, too. It is *not* the case inside most VM code,
//! which keeps the reference of what it just made in a local of its own. So allocating does not
//! collect, and VM code may allocate object after object without rooting the ones before.
//!
//! VM code does get to safepoints of its own, though: whenever it runs Java, which polls, and
//! whenever it blocks or waits for a monitor. What it made up to then is held for it: every
//! object a thread allocates, and every reference a run of Java returns to VM code, is a root
//! until the instruction the VM code is working for is done
//! ([`JavaThread::hold_in_flight`](crate::vm::jni::java_thread::JavaThread::hold_in_flight)).
//! What it only took over, a reference popped off an operand stack, it has to put in a temporary
//! root scope itself
//! ([`JavaThread::hold_temp_roots`](crate::vm::jni::java_thread::JavaThread::hold_temp_roots)).
//!
//! # What it does not do yet
//!
//! It runs only when asked to, by `System.gc()` or by [`stress`]; the heap has no limit.
//! `java.lang.ref.Reference` objects hold their referents like any other object does. No class is
//! ever unloaded, and no interned string is ever dropped.

mod roots;

use crate::vm::error::{Error, Result};
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::HeapValue;
use crate::vm::jni::handles;
use crate::vm::{monitor, safepoint};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use tracing::trace;

/// Where a reference the collector follows comes from: for what to say of one that leads nowhere.
#[derive(Clone, Copy)]
enum Origin {
    /// A root, of the kind named.
    Root(&'static str),
    /// A field or an element of the object referred to.
    Object(i32),
}

/// What a collection found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Collection {
    /// How many objects it left on the heap.
    pub(crate) live: usize,
    /// How many it took off.
    pub(crate) freed: usize,
}

/// Whether `-XX:+GCStressAtSafepoints` is on.
static STRESS: AtomicBool = AtomicBool::new(false);

/// Where the fields of a reference type are in the instances of each class, by the id of the
/// class, as [`JavaInstance::reference_fields`] tells it. A class has its fields for good, so
/// this is found out once. Only the thread that collects is ever here.
///
/// [`JavaInstance::reference_fields`]: crate::vm::heap::java_instance::JavaInstance::reference_fields
type Layouts = HashMap<usize, Arc<[(usize, usize)]>>;
static LAYOUTS: LazyLock<Mutex<Layouts>> = LazyLock::new(Mutex::default);

/// Reads the options of the collector from `advanced_jvm_options`, those after `-XX:`. The last
/// of a kind counts, as on HotSpot.
pub(crate) fn init(advanced_jvm_options: &[String]) {
    for option in advanced_jvm_options {
        match option.as_str() {
            "-XX:+GCStressAtSafepoints" => STRESS.store(true, Ordering::Relaxed),
            "-XX:-GCStressAtSafepoints" => STRESS.store(false, Ordering::Relaxed),
            _ => {}
        }
    }
}

/// Whether the interpreter is to collect at every poll and at the start of every run, for
/// testing: a reference the VM holds without rooting it then meets a collection at the first
/// safepoint it is held across, not once in a blue moon.
#[inline]
pub(crate) fn stress() -> bool {
    STRESS.load(Ordering::Relaxed)
}

/// Collects the garbage: stops the world, marks every object that can be reached from a root, and
/// takes the others off the heap.
///
/// Fails without having taken anything off if a reference leads to no object. That is a bug of
/// the VM, which gave up an object too early before or takes for a reference what is none, and
/// nothing can be trusted to be garbage then.
///
/// The current thread must be where a collection may happen: see the module documentation.
pub(crate) fn collect() -> Result<Collection> {
    let world = safepoint::stop_the_world();
    let before = HEAP.object_count();

    let mut marks = Marks::new(HEAP.next_reference());
    for (kind, references) in roots::all(&world)? {
        for reference in references {
            marks.reach(reference, Origin::Root(kind));
        }
    }
    marks.follow(&mut LAYOUTS.lock())?;

    // Nothing was changed up to here, and nothing from here on can fail.
    HEAP.sweep(|reference| marks.has(reference));
    monitor::forget_monitors(|reference| marks.has(reference));
    handles::clear_weak_globals(|reference| marks.has(reference));

    let live = HEAP.object_count();
    let collection = Collection {
        live,
        freed: before - live,
    };
    trace!("collected: {collection:?}");
    Ok(collection)
}

/// The objects found so far, and the ones whose own references are yet to be followed.
struct Marks {
    /// A bit for every reference given out so far, set for the objects found.
    found: Vec<u64>,
    /// The objects found whose references are yet to be followed, each with where the reference
    /// to it came from.
    pending: Vec<(i32, Origin)>,
}

impl Marks {
    /// For a heap whose references are all below `next_reference`.
    fn new(next_reference: i32) -> Self {
        Self {
            found: vec![0; next_reference.max(0) as usize / 64 + 1],
            pending: Vec::new(),
        }
    }

    /// The place of the bit of `reference`, if it is one that was ever given out.
    fn bit(&self, reference: i32) -> Option<(usize, u64)> {
        let index = usize::try_from(reference).ok()?;
        (index / 64 < self.found.len()).then_some((index / 64, 1 << (index % 64)))
    }

    /// Whether the object `reference` refers to was found.
    fn has(&self, reference: i32) -> bool {
        self.bit(reference)
            .is_some_and(|(word, bit)| self.found[word] & bit != 0)
    }

    /// Marks the object `reference` refers to as found, by way of `origin`. Null refers to none.
    fn reach(&mut self, reference: i32, origin: Origin) {
        if reference == 0 || self.has(reference) {
            return;
        }
        if let Some((word, bit)) = self.bit(reference) {
            self.found[word] |= bit;
        }
        // one that was never given out goes on the list too, to be reported with the rest
        self.pending.push((reference, origin));
    }

    /// Follows the references of every object found, and of those found on the way, until there
    /// is none left.
    fn follow(&mut self, layouts: &mut Layouts) -> Result<()> {
        let mut references = Vec::new();
        while let Some((reference, origin)) = self.pending.pop() {
            references.clear();
            HEAP.inspect(reference, |object| {
                references_of(object, layouts, &mut references)
            })
            .ok_or_else(|| dangling(reference, origin))??;
            for &found in &references {
                self.reach(found, Origin::Object(reference));
            }
        }
        Ok(())
    }
}

/// Adds to `found` every reference `object` holds, null ones included as zero.
fn references_of(object: &HeapValue, layouts: &mut Layouts, found: &mut Vec<i32>) -> Result<()> {
    match object {
        HeapValue::Arr(array) => found.extend(array.references()),
        HeapValue::Object(instance) => {
            let places = match layouts.get(&instance.klass_id()) {
                Some(places) => Arc::clone(places),
                None => {
                    let places: Arc<[_]> = instance.reference_fields()?.into();
                    layouts.insert(instance.klass_id(), Arc::clone(&places));
                    places
                }
            };
            instance.references(&places, found)?;
        }
    }
    Ok(())
}

/// The error of a reference that leads to no object.
fn dangling(reference: i32, origin: Origin) -> Error {
    let holder = match origin {
        Origin::Root(kind) => format!("a root ({kind})"),
        Origin::Object(holder) => match HEAP.get_instance_name(holder) {
            Ok(class_name) => format!("the object {holder}, a {class_name},"),
            Err(_) => format!("the object {holder}"),
        },
    };
    Error::new_execution(&format!(
        "garbage collection: {holder} refers to {reference}, which is no object on the heap"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_mark_each_object_once() {
        let mut marks = Marks::new(200);
        assert!(!marks.has(7));

        marks.reach(7, Origin::Root("test"));
        marks.reach(7, Origin::Object(1));
        marks.reach(130, Origin::Object(7));

        assert!(marks.has(7));
        assert!(marks.has(130));
        assert!(!marks.has(8));
        assert_eq!(marks.pending.len(), 2);
    }

    #[test]
    fn should_mark_no_object_for_null() {
        let mut marks = Marks::new(200);
        marks.reach(0, Origin::Root("test"));
        assert!(!marks.has(0));
        assert!(marks.pending.is_empty());
    }

    #[test]
    fn should_list_what_was_never_a_reference_without_marking_it() {
        let mut marks = Marks::new(10);
        marks.reach(-1, Origin::Root("test"));
        marks.reach(100_000, Origin::Root("test"));

        assert!(!marks.has(-1));
        assert!(!marks.has(100_000));
        // both wait to be followed, which is where they are found to lead nowhere
        assert_eq!(marks.pending.len(), 2);
    }

    #[test]
    fn should_fail_on_a_root_that_leads_to_no_object() {
        let mut marks = Marks::new(HEAP.next_reference());
        marks.reach(i32::MAX, Origin::Root("test"));

        let error = marks.follow(&mut Layouts::new()).unwrap_err();

        assert_eq!(
            error.to_string(),
            "Execution Error: garbage collection: a root (test) refers to 2147483647, which is no \
             object on the heap"
        );
    }

    #[test]
    fn should_name_the_object_that_refers_to_no_object() {
        let holder = HEAP.create_array_with_values("[Ljava/lang/Object;", &[0, i32::MAX]);
        let mut marks = Marks::new(HEAP.next_reference());
        marks.reach(holder, Origin::Root("test"));

        let error = marks.follow(&mut Layouts::new()).unwrap_err();

        assert_eq!(
            error.to_string(),
            format!(
                "Execution Error: garbage collection: the object {holder}, a [Ljava/lang/Object;, \
                 refers to 2147483647, which is no object on the heap"
            )
        );
    }

    #[test]
    fn should_tell_the_stress_option_by_its_last_occurrence() {
        let options = |options: &[&str]| -> Vec<String> {
            options.iter().map(|option| option.to_string()).collect()
        };
        assert!(!stress());
        init(&options(&["-XX:+UseG1GC", "-XX:+GCStressAtSafepoints"]));
        assert!(stress());
        init(&options(&[
            "-XX:+GCStressAtSafepoints",
            "-XX:-GCStressAtSafepoints",
        ]));
        assert!(!stress());
    }
}
