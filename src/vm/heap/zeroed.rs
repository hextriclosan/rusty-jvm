//! Memory that comes zeroed from the allocator.
//!
//! The allocator hands out as much zeroed memory as is asked for without writing to it, and the
//! system gives the pages as they are first written to. So a block of any size is made at no
//! cost, and takes memory only as far as it is used.

use std::alloc;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicPtr, AtomicU64};

/// A type a value of which may be made of nothing but zero bits.
///
/// # Safety
///
/// Memory of the size and the alignment of the type whose bits are all zero is to be a value of
/// it.
pub(super) unsafe trait Zeroed {}

// SAFETY: an atomic integer whose bits are all zero holds zero.
unsafe impl Zeroed for AtomicU64 {}

// SAFETY: an atomic pointer whose bits are all zero holds the null pointer.
unsafe impl<T> Zeroed for AtomicPtr<T> {}

/// `count` values of zero bits each, in memory the allocator hands out zeroed.
pub(super) fn slice<T: Zeroed>(count: usize) -> Box<[T]> {
    const { assert!(size_of::<T>() != 0) };
    if count == 0 {
        return Box::default();
    }
    let layout = alloc::Layout::array::<T>(count).expect("a block too large for memory");
    // SAFETY: `layout` is not of size zero. The memory is that of `count` values by its layout,
    // and a value of `T` may be made of zero bits. The box frees it with the allocator and the
    // layout it was allocated with.
    unsafe {
        let values = block(layout).cast::<T>().as_ptr();
        Box::from_raw(std::ptr::slice_from_raw_parts_mut(values, count))
    }
}

/// A block of zero bits by `layout`, in memory the allocator hands out zeroed. Whoever takes it
/// frees it with the allocator and that layout.
///
/// # Safety
///
/// `layout` is not of size zero.
pub(super) unsafe fn block(layout: alloc::Layout) -> NonNull<u8> {
    // SAFETY: the layout is not of size zero, by the contract of this function.
    let block = unsafe { alloc::alloc_zeroed(layout) };
    NonNull::new(block).unwrap_or_else(|| alloc::handle_alloc_error(layout))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    #[test]
    fn should_make_values_that_hold_zero() {
        let words: Box<[AtomicU64]> = slice(1000);
        assert_eq!(words.len(), 1000);
        assert!(words.iter().all(|word| word.load(Ordering::Relaxed) == 0));
        words[999].store(7, Ordering::Relaxed);
        assert_eq!(words[999].load(Ordering::Relaxed), 7);

        let pointers: Box<[AtomicPtr<String>]> = slice(3);
        assert!(pointers
            .iter()
            .all(|pointer| pointer.load(Ordering::Relaxed).is_null()));
    }

    #[test]
    fn should_make_none_of_no_memory() {
        let none: Box<[AtomicU64]> = slice(0);
        assert!(none.is_empty());
    }

    #[test]
    fn should_make_a_block_larger_than_is_ever_written_to() {
        // sixteen megabytes, of which one page is written to
        let words: Box<[AtomicU64]> = slice(1 << 21);
        words[1 << 20].store(1, Ordering::Relaxed);
        assert_eq!(words[1 << 20].load(Ordering::Relaxed), 1);
        assert_eq!(words[(1 << 21) - 1].load(Ordering::Relaxed), 0);
    }
}
