//! The garbage collector: takes off the heap the objects no Java code can get to anymore.
//!
//! It is a mark and sweep collector, and stops the world for all of its work. With every thread
//! safe ([`safepoint`]), it starts from the *roots*, the objects something outside the heap refers
//! to ([`roots`]), follows every reference from there and marks what it finds. Whatever it did not
//! find is garbage, and is taken off the heap in one sweep.
//!
//! Nothing ever moves: an object keeps its reference, the number of its slot in the heap's
//! table, for as long as it lives. The reference of a dead object goes to one made later, so
//! that references do not run out, and the marks of a collection are as many as the heap ever
//! had objects at a time. A reference that outlives its object by a VM bug then finds a
//! stranger, sooner or later. Under [`stress`], which is there to find such bugs, no reference
//! is given out twice, and it finds nothing.
//!
//! # When it runs
//!
//! When the heap is full ([`room`]): the heap has a capacity, which starts small and is set anew
//! after every collection to twice what survived it, up to the maximum `-Xmx` sets. An object
//! Java allocates that does not fit within it is made room for by a collection first, and by an
//! `OutOfMemoryError` if even that leaves none. Besides, it runs when `System.gc()` asks for it,
//! and all the time under [`stress`].
//!
//! # Where a collection may happen
//!
//! Only where every reference a thread holds is in a place its roots are listed from: a frame, a
//! temporary root scope, a JNI reference. That is the case at a poll of the interpreter, between
//! two instructions; in an instruction that allocates, before it has made its object; in a call
//! of `System.gc()` or of a native method that allocates for Java, with the frame of the native
//! method on the stack; and at a call native code makes into the VM, before the function called
//! has taken an object out of a reference. Every other thread stops at a poll or where it
//! blocks. It is *not* the case inside most VM code, which keeps the reference of what it just
//! made in a local of its own. So what the VM allocates for itself never collects and is never
//! refused, and VM code may allocate object after object without rooting the ones before. If
//! that takes the heap past its capacity, the next poll collects, or the next call from native
//! code.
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
//! # Reference objects
//!
//! A `WeakReference`, a `SoftReference` or a `PhantomReference` does not keep its referent on
//! the heap as a field of any other object would. What the collector does with them instead is
//! in [`references`]. An object of a class with a finalizer is not taken before its `finalize()`
//! has run: see [`finalization`].
//!
//! # What it does not do yet
//!
//! No class is ever unloaded, and no interned string is ever dropped.

pub(crate) mod finalization;
mod history;
mod log;
pub(crate) mod references;
mod room;
mod roots;

pub(crate) use history::{history, peak_used, reset_peak_used};
pub(crate) use log::{is_logged, set_logged, since_the_start};
pub(crate) use references::SoftReferences;
pub(crate) use room::{make_room, make_room_for_array, make_room_for_arrays, out_of_memory_error};

use crate::vm::commons::tables::HashMap;
use crate::vm::error::{Error, Result};
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::heap_size::initial_heap_size;
use crate::vm::heap::java_instance::{HeapValue, JavaInstance};
use crate::vm::jni::handles;
use crate::vm::safepoint::StoppedWorld;
use crate::vm::{monitor, safepoint};
use parking_lot::Mutex;
use references::{Referent, ReferentField, Strength};
use std::fmt::{Display, Formatter};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Instant;
use tracing::trace;

/// Where a reference the collector follows comes from: for what to say of one that leads nowhere.
#[derive(Clone, Copy)]
enum Origin {
    /// A root, of the kind named.
    Root(&'static str),
    /// A field or an element of the object referred to.
    Object(i32),
}

/// Why a collection runs. `-Xlog:gc` names it as HotSpot does, where HotSpot has the like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cause {
    /// `System.gc()` asked for it.
    SystemGc,
    /// The heap had no room within its capacity for an object.
    AllocationFailure,
    /// `-XX:+GCStressAtSafepoints` is on.
    Stress,
}

impl Display for Cause {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Cause::SystemGc => "System.gc()",
            Cause::AllocationFailure => "Allocation Failure",
            Cause::Stress => "GCStressAtSafepoints",
        })
    }
}

/// What a collection found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Collection {
    /// How many objects it left on the heap.
    pub(crate) live: usize,
    /// How many it took off.
    pub(crate) freed: usize,
    /// What the objects on the heap took of it before, in bytes.
    pub(crate) used_before: u64,
    /// What those it left take of it.
    pub(crate) used: u64,
    /// How many bytes the heap may hold before the next collection.
    pub(crate) capacity: u64,
    /// How many reference objects it cleared, their referents being garbage.
    pub(crate) cleared: usize,
    /// How many soft references it left with their referents, which a collection that clears
    /// soft references might not.
    pub(crate) soft_kept: usize,
}

/// Whether `-XX:+GCStressAtSafepoints` is on.
static STRESS: AtomicBool = AtomicBool::new(false);

/// What the collector has to know of the instances of a class to follow their references. A
/// class has its fields for good, so this is found out once.
struct Layout {
    /// The words that hold a reference ([`JavaInstance::reference_words`]), but for the referent
    /// of a reference object.
    fields: Box<[usize]>,
    /// For a class of reference objects, how they hold their referents and where the field is
    /// ([`references::referent_field`]).
    referent: Option<ReferentField>,
}

impl Layout {
    /// The layout of the instances of the class `instance` is one of.
    fn of(instance: &JavaInstance) -> Result<Self> {
        let mut fields = instance.reference_words().to_vec();
        let referent = references::referent_field(instance);
        if let Some(ReferentField { place, .. }) = referent {
            fields.retain(|field| *field != place);
        }
        Ok(Self {
            fields: fields.into(),
            referent,
        })
    }
}

/// The layouts found out so far, by the id of the class. Only the thread that collects is ever
/// here.
type Layouts = HashMap<usize, Arc<Layout>>;
static LAYOUTS: LazyLock<Mutex<Layouts>> = LazyLock::new(Mutex::default);

/// Sets the collector up as the VM starts: gives the heap the capacity it starts with, and reads
/// the options of the collector, `-Xlog:gc` among `jvm_options`, those after `-X`, and
/// `-XX:±GCStressAtSafepoints` among `advanced_jvm_options`, those after `-XX:`.
pub(crate) fn init(jvm_options: &[String], advanced_jvm_options: &[String]) {
    HEAP.set_capacity(initial_heap_size());
    log::init(jvm_options);
    read_stress_option(advanced_jvm_options);
}

/// Turns [`stress`] on or off as the last `-XX:±GCStressAtSafepoints` among
/// `advanced_jvm_options` says: the last of a kind counts, as on HotSpot.
fn read_stress_option(advanced_jvm_options: &[String]) {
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

/// What the interpreter does for the collector at a poll, between two instructions, where every
/// reference of the thread is in a frame or a temporary root scope: collects if the VM's own
/// allocations have taken the heap past its capacity, and under [`stress`] whatever the heap
/// holds.
#[inline]
pub(crate) fn poll() -> Result<()> {
    if stress() {
        collect(Cause::Stress)?;
    } else if HEAP.is_overfull() {
        room::collect_if_overfull()?;
    }
    Ok(())
}

/// Collects the garbage: stops the world, marks every object that can be reached from a root, and
/// takes the others off the heap.
///
/// Fails without having taken anything off if a reference leads to no object. That is a bug of
/// the VM, which gave up an object too early before or takes for a reference what is none, and
/// nothing can be trusted to be garbage then.
///
/// Soft references keep their referents. The current thread must be where a collection may
/// happen: see the module documentation.
pub(crate) fn collect(cause: Cause) -> Result<Collection> {
    let world = safepoint::stop_the_world();
    collect_stopped(&world, cause, 0, SoftReferences::Kept)
}

/// [`collect`] with the world stopped as `world`, for a thread that is about to put `needed` more
/// bytes on the heap: the capacity the heap gets counts them in. Soft references fare as `soft`
/// says.
fn collect_stopped(
    world: &StoppedWorld,
    cause: Cause,
    needed: u64,
    soft: SoftReferences,
) -> Result<Collection> {
    let started = Instant::now();
    let used_before = HEAP.used();
    let capacity_before = HEAP.capacity();
    let before = HEAP.object_count();

    let mut marks = Marks::new(HEAP.next_reference(), soft);
    for (kind, references) in roots::all(world)? {
        for reference in references {
            marks.reach(reference, Origin::Root(kind));
        }
    }
    let layouts = &mut LAYOUTS.lock();
    let mut used = marks.follow(layouts)?;
    // Everything that can be reached without the help of a reference object is found. A referent
    // that is not among it is garbage, and its weak reference is cleared.
    let mut cleared = marks.garbage_of(&marks.weak);
    // Garbage with a finalizer is not taken yet. It stays for its `finalize()` to be called, with
    // all it refers to, and only what is garbage even so loses its phantom references.
    let to_finalize = marks.keep_for_finalization();
    used += marks.follow(layouts)?;
    cleared.extend(marks.garbage_of(&marks.phantom));
    references::clear(&cleared)?;
    references::hand_to_finalizer(&to_finalize)?;

    // Nothing was taken off up to here, and nothing from here on can fail.
    // SAFETY: the world is stopped, as `world` has it: no thread but this one is at the heap.
    let dead = unsafe { HEAP.sweep(|reference| marks.has(reference)) };
    monitor::forget_monitors(|reference| marks.has(reference));
    handles::clear_weak_globals(|reference| marks.has(reference));
    // Nothing knows a dead object by its reference anymore, and the objects to come may have
    // them. Not under stress, where a reference that outlived its object is to find nothing.
    if !stress() {
        HEAP.reuse(dead);
    }
    let capacity = room::capacity_for(used, needed);
    HEAP.settle(used, capacity);

    let live = HEAP.object_count();
    let collection = Collection {
        live,
        freed: before - live,
        used_before,
        used,
        capacity,
        cleared: cleared.len(),
        soft_kept: marks.soft_kept,
    };
    let (number, pause) = history::record(started, capacity_before, collection);
    log::collection(number, cause, &collection, pause);
    trace!("collected ({cause}): {collection:?}");
    Ok(collection)
}

/// The objects found so far, and the ones whose own references are yet to be followed.
struct Marks {
    /// A bit for every reference given out so far, set for the objects found.
    found: Vec<u64>,
    /// The objects found whose references are yet to be followed, each with where the reference
    /// to it came from.
    pending: Vec<(i32, Origin)>,
    /// What this collection makes of soft references.
    soft: SoftReferences,
    /// Whether the referents of reference objects are set aside as they are found. They are not
    /// once the collector goes on from the objects to be finalized: a reference object that
    /// only such an object refers to holds its referent like any object holds a field.
    setting_aside: bool,
    /// The weak references found whose referents were set aside instead of followed, each with
    /// its referent, and the soft ones if soft references do not keep their referents.
    weak: Vec<(i32, i32)>,
    /// The same for the references of objects with a finalizer that were not handed over yet.
    to_finalize: Vec<(i32, i32)>,
    /// The same for phantom references.
    phantom: Vec<(i32, i32)>,
    /// How many soft references were found whose referents were followed.
    soft_kept: usize,
}

impl Marks {
    /// For a heap whose references are all below `next_reference`, and a collection that makes
    /// of soft references what `soft` says.
    fn new(next_reference: i32, soft: SoftReferences) -> Self {
        Self {
            found: vec![0; next_reference.max(0) as usize / 64 + 1],
            pending: Vec::new(),
            soft,
            setting_aside: true,
            weak: Vec::new(),
            to_finalize: Vec::new(),
            phantom: Vec::new(),
            soft_kept: 0,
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
    /// is none left. Returns what all the objects found take of the heap together, in bytes.
    ///
    /// The referent of a reference object is not followed but set aside, unless the reference is
    /// a soft one and soft references keep their referents.
    fn follow(&mut self, layouts: &mut Layouts) -> Result<u64> {
        let mut size = 0;
        let mut references = Vec::new();
        while let Some((reference, origin)) = self.pending.pop() {
            references.clear();
            let referent = HEAP
                .inspect(reference, |object| {
                    size += object.size();
                    references_of(object, layouts, &mut references)
                })
                .ok_or_else(|| dangling(reference, origin))??;
            for &found in &references {
                self.reach(found, Origin::Object(reference));
            }
            let set_aside = match referent {
                None => continue,
                Some(referent) if referent.object == 0 => continue, // cleared, or made of nothing
                Some(referent) if !self.setting_aside => {
                    self.reach(referent.object, Origin::Object(reference));
                    continue;
                }
                Some(Referent {
                    strength: Strength::Soft,
                    object,
                }) if self.soft == SoftReferences::Kept => {
                    self.soft_kept += 1;
                    self.reach(object, Origin::Object(reference));
                    continue;
                }
                Some(Referent {
                    strength: Strength::Soft | Strength::Weak,
                    ..
                }) => &mut self.weak,
                Some(Referent {
                    strength: Strength::Final,
                    ..
                }) => &mut self.to_finalize,
                Some(Referent {
                    strength: Strength::Phantom,
                    ..
                }) => &mut self.phantom,
            };
            set_aside.push((reference, referent.map_or(0, |referent| referent.object)));
        }
        Ok(size)
    }

    /// Those of the reference objects `set_aside`, each with its referent, whose referents were
    /// not found any other way: with everything followed, those referents are garbage.
    fn garbage_of(&self, set_aside: &[(i32, i32)]) -> Vec<i32> {
        set_aside
            .iter()
            .filter(|(_, referent)| !self.has(*referent))
            .map(|(reference, _)| *reference)
            .collect()
    }

    /// Finds the objects with a finalizer that nothing but their final references refer to, and
    /// marks them as found after all, for [`follow`](Self::follow) to go on from: they stay on
    /// the heap until they are finalized, with what they refer to. Returns their final
    /// references.
    ///
    /// Which objects those are is settled before any of them is gone on from. Of two that refer
    /// to each other, both are to be finalized.
    fn keep_for_finalization(&mut self) -> Vec<i32> {
        let to_finalize = std::mem::take(&mut self.to_finalize);
        let garbage: Vec<(i32, i32)> = to_finalize
            .into_iter()
            .filter(|(_, referent)| !self.has(*referent))
            .collect();
        self.setting_aside = false;
        for &(reference, referent) in &garbage {
            self.reach(referent, Origin::Object(reference));
        }
        garbage
            .into_iter()
            .map(|(reference, _)| reference)
            .collect()
    }
}

/// Adds to `found` every reference `object` holds for the collector to follow, null ones included
/// as zero. The referent of a reference object is not among them: it is returned.
fn references_of(
    object: HeapValue<'_>,
    layouts: &mut Layouts,
    found: &mut Vec<i32>,
) -> Result<Option<Referent>> {
    match object {
        HeapValue::Arr(array) => {
            found.extend(array.references());
            Ok(None)
        }
        HeapValue::Object(instance) => {
            let layout = match layouts.get(&instance.klass_id()) {
                Some(layout) => Arc::clone(layout),
                None => {
                    let layout = Arc::new(Layout::of(instance)?);
                    layouts.insert(instance.klass_id(), Arc::clone(&layout));
                    layout
                }
            };
            instance.references(&layout.fields, found)?;
            let Some(field) = layout.referent else {
                return Ok(None);
            };
            let object = instance.reference_at(field.place)?;
            // A final reference that was handed over holds its object like any field does, until
            // the object is finalized and the reference cleared.
            if field.strength == Strength::Final && instance.reference_at(field.next)? != 0 {
                found.push(object);
                return Ok(None);
            }
            Ok(Some(Referent {
                strength: field.strength,
                object,
            }))
        }
    }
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
        let mut marks = Marks::new(200, SoftReferences::Kept);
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
        let mut marks = Marks::new(200, SoftReferences::Kept);
        marks.reach(0, Origin::Root("test"));
        assert!(!marks.has(0));
        assert!(marks.pending.is_empty());
    }

    #[test]
    fn should_list_what_was_never_a_reference_without_marking_it() {
        let mut marks = Marks::new(10, SoftReferences::Kept);
        marks.reach(-1, Origin::Root("test"));
        marks.reach(100_000, Origin::Root("test"));

        assert!(!marks.has(-1));
        assert!(!marks.has(100_000));
        // both wait to be followed, which is where they are found to lead nowhere
        assert_eq!(marks.pending.len(), 2);
    }

    #[test]
    fn should_tell_the_references_whose_referents_were_not_found() {
        let mut marks = Marks::new(200, SoftReferences::Kept);
        marks.reach(7, Origin::Root("test"));
        // three reference objects, of which the first refers to what was found some other way
        marks.weak = vec![(20, 7), (21, 8), (22, 150)];

        assert_eq!(marks.garbage_of(&marks.weak), vec![21, 22]);
    }

    #[test]
    fn should_keep_what_is_to_be_finalized_and_all_it_takes_along() {
        let mut marks = Marks::new(200, SoftReferences::Kept);
        marks.reach(7, Origin::Root("test"));
        marks.pending.clear();
        // Three objects with a finalizer, by their final references: the first is found some
        // other way. A weak and a phantom reference refer to the second.
        marks.to_finalize = vec![(30, 7), (31, 8), (32, 9)];
        marks.weak = vec![(40, 8)];
        marks.phantom = vec![(41, 8), (42, 60)];

        // the weak reference is cleared before the object is kept for its finalizer
        assert_eq!(marks.garbage_of(&marks.weak), vec![40]);
        assert_eq!(marks.keep_for_finalization(), vec![31, 32]);

        // the two are found after all, to be gone on from by way of their references
        assert!(marks.has(8) && marks.has(9));
        let gone_on_from: Vec<i32> = marks.pending.iter().map(|(object, _)| *object).collect();
        assert_eq!(gone_on_from, vec![8, 9]);
        // and what is found from here on holds its referent like any object
        assert!(!marks.setting_aside);
        // the phantom reference to an object that is to be finalized stays as it is
        assert_eq!(marks.garbage_of(&marks.phantom), vec![42]);
        // nothing is handed over a second time by the same collection
        assert!(marks.keep_for_finalization().is_empty());
    }

    /// What the collector reads off `reference`, a reference object of a class whose layout is
    /// `field` and nothing besides: the references to follow, and the referent set aside.
    fn read_off(reference: &JavaInstance, field: ReferentField) -> (Vec<i32>, Option<Referent>) {
        let layout = Layout {
            fields: Box::new([]),
            referent: Some(field),
        };
        let mut layouts = Layouts::from_iter([(reference.klass_id(), Arc::new(layout))]);
        let mut found = Vec::new();
        let object = HeapValue::Object(reference);
        let referent = references_of(object, &mut layouts, &mut found).unwrap();
        (found, referent)
    }

    #[test]
    fn should_set_the_referent_of_a_reference_object_aside() {
        use references::testing::reference_object;
        let weak = reference_object(&["java/lang/ref/WeakReference"], 7);
        let field = references::referent_field(&weak).unwrap();
        let set_aside = Referent {
            strength: Strength::Weak,
            object: 7,
        };
        assert_eq!(read_off(&weak, field), (vec![], Some(set_aside)));
    }

    #[test]
    fn should_follow_the_referent_of_a_final_reference_once_it_was_handed_over() {
        use references::testing::{reference_object, set_next, FINALIZER};
        let finalizer = reference_object(&FINALIZER, 7);
        let field = references::referent_field(&finalizer).unwrap();
        assert_eq!(field.strength, Strength::Final);

        // not handed over yet: the object is the reference's to keep or to give up
        let set_aside = Referent {
            strength: Strength::Final,
            object: 7,
        };
        assert_eq!(read_off(&finalizer, field), (vec![], Some(set_aside)));

        // handed over, which its `next` tells: it holds the object like any field would
        set_next(&finalizer, 99);
        assert_eq!(read_off(&finalizer, field), (vec![7], None));

        // a weak reference on a queue is none the stronger for it
        let weak = reference_object(&["java/lang/ref/WeakReference"], 7);
        set_next(&weak, 99);
        let field = references::referent_field(&weak).unwrap();
        assert!(read_off(&weak, field).1.is_some());
    }

    #[test]
    fn should_fail_on_a_root_that_leads_to_no_object() {
        let mut marks = Marks::new(HEAP.next_reference(), SoftReferences::Kept);
        marks.reach(i32::MAX, Origin::Root("test"));

        let error = marks.follow(&mut Layouts::default()).unwrap_err();

        assert_eq!(
            error.to_string(),
            "Execution Error: garbage collection: a root (test) refers to 2147483647, which is no \
             object on the heap"
        );
    }

    #[test]
    fn should_name_the_object_that_refers_to_no_object() {
        let holder = HEAP.create_array_with_values("[Ljava/lang/Object;", &[0, i32::MAX]);
        let mut marks = Marks::new(HEAP.next_reference(), SoftReferences::Kept);
        marks.reach(holder, Origin::Root("test"));

        let error = marks.follow(&mut Layouts::default()).unwrap_err();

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
        read_stress_option(&options(&["-XX:+UseG1GC", "-XX:+GCStressAtSafepoints"]));
        assert!(stress());
        read_stress_option(&options(&[
            "-XX:+GCStressAtSafepoints",
            "-XX:-GCStressAtSafepoints",
        ]));
        assert!(!stress());
    }
}
