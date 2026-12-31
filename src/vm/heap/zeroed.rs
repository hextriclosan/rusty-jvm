//! Memory that comes zeroed from the allocator.
//!
//! The allocator hands out as much zeroed memory as is asked for without writing to it, and the
//! system gives the pages as they are first written to. So a block of any size is made at no
//! cost, and takes memory only as far as it is used.

use std::alloc;
use std::ptr::NonNull;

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

    #[test]
    fn should_make_a_block_larger_than_is_ever_written_to() {
        // sixteen megabytes, of which one page is written to
        let layout = alloc::Layout::array::<u64>(1 << 21).unwrap();
        // SAFETY: the layout is not of size zero, and the words are in the block, which this test
        // frees with the layout it was made by.
        unsafe {
            let words = block(layout).cast::<u64>();
            words.add(1 << 20).write(1);
            assert_eq!(words.add(1 << 20).read(), 1);
            assert_eq!(words.read(), 0);
            assert_eq!(words.add((1 << 21) - 1).read(), 0);
            alloc::dealloc(words.as_ptr().cast(), layout);
        }
    }
}
