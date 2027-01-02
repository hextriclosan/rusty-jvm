//! The garbage collector: takes off the heap the objects no Java code can get to anymore.
//!
//! It is a mark and sweep collector, and stops the world for all of its work. With every thread
//! safe ([`safepoint`]), it starts from the *roots*, the objects something outside the heap refers
//! to ([`roots`]), follows every reference from there and marks what it finds. Whatever it did not
//! find is garbage, and is taken off the heap in one sweep. On a heap with many objects some
//! threads of the VM's own share the work ([`marks`], [`together`]).
//!
//! [`together`]: crate::vm::commons::together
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
pub(crate) mod heap_dump;
mod history;
mod log;
mod marks;
pub(crate) mod references;
mod room;
mod roots;

pub(crate) use history::{history, peak_used, reset_peak_used};
pub(crate) use log::{is_logged, set_logged, since_the_start};
pub(crate) use marks::Traced;
pub(crate) use references::SoftReferences;
pub(crate) use room::{make_room, make_room_for_array, make_room_for_arrays, out_of_memory_error};

use crate::vm::error::{Error, Result};
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::heap_size::initial_heap_size;
use crate::vm::jni::handles;
use crate::vm::safepoint::StoppedWorld;
use crate::vm::{monitor, safepoint};
use marks::{Marks, Origin};
use std::fmt::{Display, Formatter};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::LazyLock;
use std::time::Instant;
use tracing::trace;

/// Why a collection runs. `-Xlog:gc` names it as HotSpot does, where HotSpot has the like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cause {
    /// `System.gc()` asked for it.
    SystemGc,
    /// The heap had no room within its capacity for an object.
    AllocationFailure,
    /// `-XX:+GCStressAtSafepoints` is on.
    Stress,
    /// Somebody wants a dump of the heap with no garbage in it.
    HeapDump,
    /// Somebody wants to know what is on the heap, garbage left out.
    HeapInspection,
}

impl Display for Cause {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Cause::SystemGc => "System.gc()",
            Cause::AllocationFailure => "Allocation Failure",
            Cause::Stress => "GCStressAtSafepoints",
            Cause::HeapDump => "Heap Dump Initiated GC",
            Cause::HeapInspection => "Heap Inspection Initiated GC",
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

/// How many threads work in a pause at the most, unless `-XX:ParallelGCThreads` says. More than these
/// wait for memory, and for each other.
const MOST_THREADS: usize = 8;

/// How many objects a heap has for more threads than one to work in a pause: to start them takes
/// some ten thousandths of a second, in which one thread goes over so many.
const MANY_OBJECTS: usize = 50_000;

/// How many threads work in a pause on a heap with many objects: what `-XX:ParallelGCThreads` says,
/// or as many as the machine has processors, up to [`MOST_THREADS`].
static THREADS: LazyLock<usize> = LazyLock::new(|| {
    let asked = PARALLEL_GC_THREADS.load(Ordering::Relaxed);
    if asked != 0 {
        return asked;
    }
    let processors = std::thread::available_parallelism().map_or(1, usize::from);
    processors.min(MOST_THREADS)
});

/// What `-XX:ParallelGCThreads` says, zero without it.
static PARALLEL_GC_THREADS: AtomicUsize = AtomicUsize::new(0);

/// How many threads work in a pause on a heap with `objects` objects.
fn threads_for(objects: usize) -> usize {
    match objects < MANY_OBJECTS {
        true => 1,
        false => *THREADS,
    }
}

/// Whether `-XX:+GCStressAtSafepoints` is on.
static STRESS: AtomicBool = AtomicBool::new(false);

/// Sets the collector up as the VM starts: gives the heap the capacity it starts with, and reads
/// the options of the collector, `-Xlog:gc` among `jvm_options`, those after `-X`, and
/// `-XX:±GCStressAtSafepoints` and `-XX:ParallelGCThreads` among `advanced_jvm_options`, those after `-XX:`.
pub(crate) fn init(jvm_options: &[String], advanced_jvm_options: &[String]) -> Result<()> {
    HEAP.set_capacity(initial_heap_size());
    log::init(jvm_options);
    read_stress_option(advanced_jvm_options);
    read_threads_option(advanced_jvm_options)
}

/// Takes how many threads work in a pause from the last `-XX:ParallelGCThreads=<n>` among
/// `advanced_jvm_options`. Zero leaves it to the VM, as on HotSpot.
fn read_threads_option(advanced_jvm_options: &[String]) -> Result<()> {
    for option in advanced_jvm_options {
        let Some(value) = option.strip_prefix("-XX:ParallelGCThreads=") else {
            continue;
        };
        // what is wrong with it is told in HotSpot's words
        let threads: u32 = value.parse().map_err(|_| {
            let option = option.trim_start_matches("-XX:");
            Error::new_execution(&format!("Improperly specified VM option '{option}'"))
        })?;
        PARALLEL_GC_THREADS.store(threads.min(256) as usize, Ordering::Relaxed);
    }
    Ok(())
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

    let threads = threads_for(before);
    let mut marks = Marks::new(HEAP.next_reference(), soft);
    for (kind, references) in roots::all(world, threads)? {
        for reference in references {
            marks.reach(reference, Origin::Root(kind));
        }
    }
    let mut used = marks.follow(threads)?;
    // Everything that can be reached without the help of a reference object is found. A referent
    // that is not among it is garbage, and its weak reference is cleared.
    let mut cleared = marks.garbage_of_weak();
    // Garbage with a finalizer is not taken yet. It stays for its `finalize()` to be called, with
    // all it refers to, and only what is garbage even so loses its phantom references.
    let to_finalize = marks.keep_for_finalization();
    used += marks.follow(threads)?;
    cleared.extend(marks.garbage_of_phantom());
    references::clear(&cleared)?;
    references::hand_to_finalizer(&to_finalize)?;

    // Nothing was taken off up to here, and nothing from here on can fail.
    // SAFETY: the world is stopped, as `world` has it: no thread but this one is at the heap.
    let dead = unsafe { HEAP.sweep(threads, |reference| marks.has(reference)) };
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
        soft_kept: marks.soft_kept(),
    };
    let (number, pause) = history::record(started, capacity_before, collection);
    log::collection(number, cause, &collection, pause);
    trace!("collected ({cause}): {collection:?}");
    Ok(collection)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_have_one_thread_for_few_objects() {
        assert_eq!(threads_for(0), 1);
        assert_eq!(threads_for(MANY_OBJECTS - 1), 1);
        assert!((1..=MOST_THREADS).contains(&threads_for(MANY_OBJECTS)));
    }

    #[test]
    fn should_refuse_a_number_of_threads_that_is_none() {
        for value in ["abc", "", "-1", "1.5", "99999999999"] {
            let option = format!("-XX:ParallelGCThreads={value}");
            let error = read_threads_option(&[option]).unwrap_err().to_string();
            let expected = format!("Improperly specified VM option 'ParallelGCThreads={value}'");
            assert!(error.contains(&expected), "{error}");
        }
        assert!(read_threads_option(&["-XX:ParallelGCThreadsMost=x".to_string()]).is_ok());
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
