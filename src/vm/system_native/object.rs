use crate::vm::error::Result;
use crate::vm::gc;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::clazz_ref;
use crate::vm::monitor;
use std::sync::atomic::Ordering;

/// `java.lang.Object.getClass()Ljava/lang/Class;`
pub(crate) fn get_class(obj_ref: i32) -> Result<i32> {
    // what describes the object keeps the answer, for the next object of its class
    let kept = HEAP.inspect(obj_ref, |object| object.mirror());
    match kept.map(|kept| kept.load(Ordering::Relaxed)) {
        Some(mirror) if mirror != 0 => return Ok(mirror),
        _ => {}
    }
    let instance_name = HEAP.get_instance_name(obj_ref)?;
    let mirror = clazz_ref(&instance_name)?;
    if let Some(kept) = kept {
        kept.store(mirror, Ordering::Relaxed);
    }
    Ok(mirror)
}

/// `java.lang.Object.clone()Ljava/lang/Object;`
///
/// The copy is one Java asks for, of whatever size, and is held to the limit of the heap like
/// what an instruction allocates. Making room may collect: the frame of the native method holds
/// the object meanwhile.
pub(crate) fn clone(obj_ref: i32) -> Result<i32> {
    if let Some(size) = HEAP.inspect(obj_ref, |object| object.size()) {
        gc::make_room(size)?;
    }
    let cloned_obj_ref = HEAP.clone_instance(obj_ref)?;
    // no constructor runs for the copy, which is to be finalized like the object it is a copy of
    gc::finalization::register(cloned_obj_ref)?;

    Ok(cloned_obj_ref)
}

/// `java.lang.Object.hashCode()I`
///
/// Zero for null, and a number above zero for an object, as on HotSpot: programs take the remainder
/// of it for a place in an array.
pub(crate) fn identity_hashcode(obj_ref: i32) -> Result<i32> {
    Ok(hash_of_the_number(obj_ref))
}

/// The number of an object, which has 31 bits, mixed within these bits: numbers that follow one
/// another then give hash codes that are far apart. Each step can be taken back, so two numbers
/// never give the same, and none but zero gives zero. The steps are those that MurmurHash3 ends with.
///
/// Compiled code takes the same steps (`jit/translate/known.rs`).
pub(crate) fn hash_of_the_number(number: i32) -> i32 {
    const BITS: u32 = i32::MAX as u32;
    let mut hash = number as u32 & BITS;
    hash ^= hash >> 16;
    hash = hash.wrapping_mul(0x85eb_ca6b) & BITS;
    hash ^= hash >> 13;
    hash = hash.wrapping_mul(0xc2b2_ae35) & BITS;
    hash ^= hash >> 16;
    hash as i32
}

/// `java.lang.Object.notify()V`
pub(crate) fn notify(obj_ref: i32) -> Result<()> {
    monitor::notify(obj_ref)
}

/// `java.lang.Object.notifyAll()V`
pub(crate) fn notify_all(obj_ref: i32) -> Result<()> {
    monitor::notify_all(obj_ref)
}

/// `java.lang.Object.wait0(J)V`
///
/// Releases the object's monitor, blocks until notified or the timeout elapses, then re-acquires —
/// the primitive behind `Object.wait`. `timeout_millis == 0` waits indefinitely.
pub(crate) fn wait0(obj_ref: i32, timeout_millis: i64) -> Result<()> {
    monitor::wait(obj_ref, timeout_millis)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn should_give_each_object_a_hash_code_of_its_own_above_zero() {
        assert_eq!(hash_of_the_number(0), 0);
        let numbers = (1..100_000).chain(i32::MAX - 1000..=i32::MAX);
        let mut seen = HashSet::new();
        for number in numbers {
            let hash = hash_of_the_number(number);
            assert!(hash > 0, "{number} gives {hash}");
            assert!(seen.insert(hash), "{number} gives what another number gave");
        }
        // the numbers of a few objects get to all of a small table
        let places: HashSet<i32> = (1..400)
            .map(|number| hash_of_the_number(number) % 16)
            .collect();
        assert_eq!(places.len(), 16);
    }
}
