//! Room on the heap for what Java allocates: when the collector runs without being asked, how
//! the heap grows, and what a program gets when there is no room to be had.
//!
//! The heap has a *capacity*, the bytes it may hold before it is collected, which
//! `Runtime.totalMemory()` reports, and a *maximum* the capacity never passes, which `-Xmx` sets
//! and `Runtime.maxMemory()` reports. Bytes are those of [`object_size`].
//!
//! An instruction that allocates ([`make_room`]) first sees whether its object fits within the
//! capacity. If it does not, the garbage is collected, and the capacity set anew
//! ([`capacity_for`]). If the object does not fit even then, the heap is at its maximum with too
//! much alive on it, and the instruction throws an `OutOfMemoryError`.
//!
//! What the VM allocates for itself is not held to any of this: see the documentation of
//! [`gc`](super).
//!
//! [`object_size`]: crate::vm::heap::object_size

use super::{collect_stopped, Cause, SoftReferences};
use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::heap_size::{initial_heap_size, max_heap_size};
use crate::vm::heap::java_instance::ArrayType;
use crate::vm::heap::object_size::MAX_ARRAY_LENGTH;
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::safepoint;
use crate::vm::stack::stack_value::StackValueKind;

/// What the `OutOfMemoryError` says of an object the heap has no room for, in HotSpot's words.
const JAVA_HEAP_SPACE: &str = "Java heap space";
/// What it says of an array longer than any array may be, in HotSpot's words.
const ARRAY_SIZE_EXCEEDS_LIMIT: &str = "Requested array size exceeds VM limit";

/// Makes room on the heap for an object of `size` bytes that Java code is about to make: if it
/// does not fit within the capacity of the heap, collects the garbage first.
///
/// Fails with [`Error::out_of_memory`] if that leaves no room either, for the interpreter to
/// raise as an `OutOfMemoryError` at the instruction.
///
/// The current thread must be where a collection may happen: it holds no reference but in a
/// frame, a temporary root scope or in flight. The room is not set aside: another thread may take
/// it before the object is made, which then goes on the heap all the same.
pub(crate) fn make_room(size: u64) -> Result<()> {
    // While the `OutOfMemoryError` itself is made, there is room for whatever that takes.
    if HEAP.has_room_for(size) || JavaThread::raising_out_of_memory() {
        return Ok(());
    }
    let world = safepoint::stop_the_world();
    // Another thread may have collected while this one waited for the world to stop.
    if !HEAP.has_room_for(size) {
        let cause = Cause::AllocationFailure;
        let collection = collect_stopped(&world, cause, size, SoftReferences::Kept)?;
        // No room still: what soft references alone keep has to go before the error is thrown.
        if !HEAP.has_room_for(size) && collection.soft_kept > 0 {
            collect_stopped(&world, cause, size, SoftReferences::Cleared)?;
        }
    }
    if HEAP.has_room_for(size) {
        Ok(())
    } else {
        Err(Error::out_of_memory(JAVA_HEAP_SPACE))
    }
}

/// Collects the garbage if what the VM allocated for itself has taken the heap past its
/// capacity: what the interpreter does about that at its next poll. A heap that is past its
/// capacity even then stays so, until the next object Java allocates finds no room on it.
pub(super) fn collect_if_overfull() -> Result<()> {
    let world = safepoint::stop_the_world();
    // Another thread may have collected while this one waited for the world to stop.
    if HEAP.is_overfull() {
        collect_stopped(&world, Cause::AllocationFailure, 0, SoftReferences::Kept)?;
    }
    Ok(())
}

/// [`make_room`] for an array of the type `of` with `length` elements. The length is not
/// negative.
///
/// Fails the same way if the array would be longer than an array may be.
pub(crate) fn make_room_for_array(of: &ArrayType, length: i32) -> Result<()> {
    make_room(size_of_array(of, length)?)
}

/// [`make_room`] for all the arrays `multianewarray` makes, at once: an array of the type `of`
/// with `lengths[0]` elements, and the arrays its elements refer to down to as many levels as
/// there are `lengths`, each as long as the length of its level says. No length is negative.
///
/// Fails the same way if one of the arrays would be longer than an array may be.
pub(crate) fn make_room_for_arrays(of: &ArrayType, lengths: &[i32]) -> Result<()> {
    let mut size: u64 = 0;
    // how many arrays there are at the level, and of what type
    let mut arrays: u64 = 1;
    let mut of_level = Some(of);
    for &length in lengths {
        if arrays == 0 {
            break; // an array above has no elements: nothing is made from here down
        }
        let of_one = of_level.ok_or_else(|| {
            let levels = lengths.len();
            Error::new_execution(&format!("{} has no {levels} levels of arrays", of.name()))
        })?;
        size = size.saturating_add(arrays.saturating_mul(size_of_array(of_one, length)?));
        arrays = arrays.saturating_mul(length as u64);
        of_level = of_one.of_elements();
    }
    make_room(size)
}

/// What an array of the type `of` with `length` elements takes of the heap. Fails with
/// [`Error::out_of_memory`] if it would be longer than an array may be.
fn size_of_array(of: &ArrayType, length: i32) -> Result<u64> {
    if length > MAX_ARRAY_LENGTH {
        return Err(Error::out_of_memory(ARRAY_SIZE_EXCEEDS_LIMIT));
    }
    Ok(of.size_of(length as usize))
}

/// The `OutOfMemoryError` for an allocation the heap had no room for, which says `message`, as
/// the error to unwind with to where it is thrown. The limit of the heap is suspended while it is
/// made, which takes objects of its own.
pub(crate) fn out_of_memory_error(message: &'static str) -> Error {
    let _raising = JavaThread::raise_out_of_memory();
    let made = StringPoolHelper::create_string(message).and_then(|message_ref| {
        Executor::invoke_args_constructor(
            "java/lang/OutOfMemoryError",
            "<init>:(Ljava/lang/String;)V",
            &[StackValueKind::from(message_ref)],
            None,
        )
    });
    match made {
        Ok(throwable_ref) => Error::uncaught_exception(throwable_ref),
        Err(error) => error,
    }
}

/// The capacity of a heap that holds `live` bytes after a collection, and is about to be asked
/// for `needed` more.
pub(super) fn capacity_for(live: u64, needed: u64) -> u64 {
    capacity_within(live, needed, initial_heap_size(), max_heap_size())
}

/// Twice what the heap holds once the object it is asked for is on it: the next collection then
/// comes when the program has allocated as much again as it keeps, so that the time collecting
/// takes stays in proportion to what the program allocates, whatever it keeps. But never less
/// than `initial`, what the heap starts with, nor more than `maximum`. An object that does not
/// fit under `maximum` is not going to be on the heap, and does not count.
fn capacity_within(live: u64, needed: u64, initial: u64, maximum: u64) -> u64 {
    let held = match live.saturating_add(needed) {
        with_the_object if with_the_object <= maximum => with_the_object,
        _ => live,
    };
    held.saturating_mul(2).max(initial).min(maximum)
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: u64 = 1024 * 1024;

    #[test]
    fn should_give_the_heap_twice_what_it_is_to_hold() {
        assert_eq!(capacity_within(20 * M, 0, 16 * M, 1024 * M), 40 * M);
        assert_eq!(capacity_within(8 * M + 1, 0, 16 * M, 1024 * M), 16 * M + 2);
        // the object that is about to be made is as good as on it
        assert_eq!(capacity_within(20 * M, 100 * M, 16 * M, 1024 * M), 240 * M);
    }

    #[test]
    fn should_give_the_heap_no_less_than_it_starts_with() {
        assert_eq!(capacity_within(0, 0, 16 * M, 1024 * M), 16 * M);
        assert_eq!(capacity_within(7 * M, M, 16 * M, 1024 * M), 16 * M);
    }

    #[test]
    fn should_give_the_heap_no_more_than_the_maximum() {
        assert_eq!(capacity_within(600 * M, 0, 16 * M, 1024 * M), 1024 * M);
        assert_eq!(
            capacity_within(500 * M, 500 * M, 16 * M, 1024 * M),
            1024 * M
        );
        // what the VM allocated for itself may have taken it past the maximum
        assert_eq!(capacity_within(2000 * M, 0, 16 * M, 1024 * M), 1024 * M);
        assert_eq!(capacity_within(u64::MAX, 1, 16 * M, u64::MAX), u64::MAX);
        // a maximum below what the heap would start with is what it starts with
        assert_eq!(capacity_within(0, 0, 2 * M, 2 * M), 2 * M);
    }

    #[test]
    fn should_not_count_an_object_the_heap_has_no_room_for() {
        // it is refused, and the heap is left with what was alive
        assert_eq!(capacity_within(M, 2048 * M, 16 * M, 1024 * M), 16 * M);
        assert_eq!(capacity_within(20 * M, 1005 * M, 16 * M, 1024 * M), 40 * M);
        assert_eq!(capacity_within(20 * M, u64::MAX, 16 * M, 1024 * M), 40 * M);
    }

    #[test]
    fn should_refuse_an_array_longer_than_an_array_may_be() {
        let refused = |type_name: &str, lengths: &[i32]| {
            make_room_for_arrays(ArrayType::of(type_name), lengths)
                .unwrap_err()
                .out_of_memory_message()
        };
        assert_eq!(
            make_room_for_array(ArrayType::of("[B"), i32::MAX)
                .unwrap_err()
                .out_of_memory_message(),
            Some(ARRAY_SIZE_EXCEEDS_LIMIT)
        );
        assert_eq!(refused("[B", &[i32::MAX]), Some(ARRAY_SIZE_EXCEEDS_LIMIT));
        assert_eq!(
            refused("[J", &[i32::MAX - 1]),
            Some(ARRAY_SIZE_EXCEEDS_LIMIT)
        );
        assert_eq!(
            refused("[[I", &[2, i32::MAX]),
            Some(ARRAY_SIZE_EXCEEDS_LIMIT)
        );
        assert_eq!(
            refused("[[I", &[i32::MAX, 2]),
            Some(ARRAY_SIZE_EXCEEDS_LIMIT)
        );
    }

    #[test]
    fn should_not_mind_the_lengths_below_an_array_without_elements() {
        // nothing of the second level is made, so its length is no array's
        assert!(make_room_for_arrays(ArrayType::of("[[I"), &[0, i32::MAX]).is_ok());
        // nor is a level that the type does not have
        assert!(make_room_for_arrays(ArrayType::of("[I"), &[0, 1]).is_ok());
    }

    #[test]
    fn should_refuse_more_levels_of_arrays_than_the_type_has() {
        let refused = make_room_for_arrays(ArrayType::of("[[I"), &[1, 1, 1]).unwrap_err();
        assert_eq!(refused.out_of_memory_message(), None);
        assert!(refused
            .to_string()
            .contains("[[I has no 3 levels of arrays"));
    }
}
