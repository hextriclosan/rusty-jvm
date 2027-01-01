//! The slots of the frames of a thread, in one piece of memory: the frame of a call has its
//! slots right where its arguments are on the operand stack of the frame that calls, so the
//! arguments are its first locals with nothing copied.
//!
//! ```text
//!   caller:  | locals | operand stack ... arguments |
//!   callee:                              | locals ................ | operand stack ... |
//! ```
//!
//! What the caller has above the arguments is of no use to it until the call returns, and is
//! then above the top of its operand stack.

use crate::vm::stack::slot::Slot;
use std::alloc::{alloc_zeroed, dealloc, handle_alloc_error, Layout};
use std::ptr::NonNull;

/// The most slots a thread has in one piece: 64 MB of them. A Java stack that is larger has the
/// slots of its frames past that in pieces of their own.
const MOST_SLOTS: usize = 8 * 1024 * 1024;

/// The memory for the slots of all frames of one thread. The system gives a page of it when a
/// slot of the page is first written.
#[derive(Debug)]
pub(crate) struct SlotStack {
    first: NonNull<Slot>,
    slots: usize,
}

impl SlotStack {
    /// For a thread whose frames take `bytes` bytes of Java stack at the most: a slot is charged
    /// as eight bytes of it, which is what it takes here.
    pub(crate) fn for_java_stack(bytes: usize) -> Self {
        let slots = (bytes / Slot::BYTES).clamp(1, MOST_SLOTS);
        let layout = Self::layout(slots);
        // SAFETY: the layout is of one slot at the least.
        let first = unsafe { alloc_zeroed(layout) }.cast::<Slot>();
        // all zeros is a slot: a value, zero
        let first = NonNull::new(first).unwrap_or_else(|| handle_alloc_error(layout));
        Self { first, slots }
    }

    /// How much Java stack there are slots for.
    pub(crate) fn bytes(&self) -> usize {
        self.slots * Slot::BYTES
    }

    fn layout(slots: usize) -> Layout {
        Layout::array::<Slot>(slots).expect("the number of slots is bounded")
    }

    /// All of it, for the first run of the thread.
    pub(crate) fn room(&self) -> Room {
        let from = self.first.as_ptr();
        // SAFETY: one past the last slot of the piece.
        let to = unsafe { from.add(self.slots) };
        Room { from, to }
    }
}

impl Drop for SlotStack {
    fn drop(&mut self) {
        // SAFETY: made with this layout, and the frames of the thread are gone with their runs.
        unsafe { dealloc(self.first.as_ptr().cast(), Self::layout(self.slots)) }
    }
}

/// A part of a [`SlotStack`]: from a slot up to its end.
#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub(crate) struct Room {
    from: *mut Slot,
    to: *mut Slot,
}

impl Room {
    /// No room: every frame has its slots in a piece of its own.
    pub(crate) const NONE: Room = Room {
        from: NonNull::dangling().as_ptr(),
        to: NonNull::dangling().as_ptr(),
    };

    /// Where it ends: one past its last slot.
    pub(crate) fn end(&self) -> *mut Slot {
        self.to
    }

    /// Where it starts.
    pub(crate) fn start(&self) -> *mut Slot {
        self.from
    }

    /// Whether `count` slots from `at` on are in it.
    #[inline(always)]
    pub(crate) fn has(&self, at: *mut Slot, count: usize) -> bool {
        let (from, to, at) = (self.from.addr(), self.to.addr(), at.addr());
        at >= from && at <= to && count * Slot::BYTES <= to - at
    }

    /// What is left of it from `at` on, which is in it.
    pub(crate) fn above(&self, at: *mut Slot) -> Room {
        debug_assert!(self.has(at, 0));
        Room {
            from: at,
            to: self.to,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_tell_which_slots_are_in_the_room() {
        let stack = SlotStack::for_java_stack(80);
        let room = stack.room();
        let first = room.start();
        assert!(room.has(first, 0) && room.has(first, 10));
        assert!(!room.has(first, 11));
        let fourth = first.wrapping_add(4);
        assert!(room.has(fourth, 6) && !room.has(fourth, 7));
        let above = room.above(fourth);
        assert!(above.has(fourth, 6) && !above.has(first, 1));
        assert!(!room.has(first.wrapping_add(11), 0) && !room.has(first.wrapping_sub(1), 1));
        assert!(!Room::NONE.has(first, 0));
        // SAFETY: a slot of the stack.
        assert_eq!(unsafe { *fourth }, Slot::Value(0));
    }

    #[test]
    fn should_bound_what_a_thread_has_in_one_piece() {
        let largest = SlotStack::for_java_stack(usize::MAX);
        assert!(largest.room().has(largest.room().start(), MOST_SLOTS));
        assert!(!largest.room().has(largest.room().start(), MOST_SLOTS + 1));
    }
}
