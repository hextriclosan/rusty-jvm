//! The frames of a thread, one after the other in one piece of memory: a call puts the frame of
//! the method after that of its caller, and a return takes it away, each by moving one pointer.
//!
//! ```text
//!   | frames of a run | frames of a run inside it |        room        |
//!                      ^ oldest                    ^ next               ^ end
//! ```

use crate::vm::stack::stack_frame::StackFrame;
use std::alloc::{alloc_zeroed, dealloc, handle_alloc_error, Layout};
use std::ops::{Deref, DerefMut};
use std::ptr::NonNull;

/// The most Java stack that a thread has frames for: 256 MB. A thread that asked for more gets its
/// `StackOverflowError` there.
const MOST_JAVA_STACK: usize = 256 * 1024 * 1024;

/// How many frames a thread has past what fills its Java stack: for the `StackOverflowError`, whose
/// making runs Java with no limit.
const IN_RESERVE: usize = 4096;

/// What a frame adds to the [`height`](Frames::height) of the frames.
pub(crate) const HEIGHT_OF_A_FRAME: usize = size_of::<StackFrame>();

/// The memory for the frames of one thread. The system gives a page of it when a frame on the
/// page is first made. A place with no frame in it owns nothing ([`StackFrame::leaves_nothing_at`]):
/// compiled code counts on that, and does not write so into each frame that it makes.
#[derive(Debug)]
pub(crate) struct FrameStack {
    first: NonNull<StackFrame>,
    frames: usize,
}

impl FrameStack {
    /// For a thread whose frames take `bytes` bytes of Java stack at the most.
    pub(crate) fn for_java_stack(bytes: usize) -> Self {
        Self::with_frames(bytes.min(MOST_JAVA_STACK) / HEIGHT_OF_A_FRAME + IN_RESERVE)
    }

    /// Where the first frame goes.
    pub(crate) fn start(&self) -> *const StackFrame {
        self.first.as_ptr()
    }

    /// How much Java stack there are frames for, whatever size they have, with no frame of those in
    /// reserve.
    pub(crate) fn bytes(&self) -> usize {
        (self.frames - IN_RESERVE) * HEIGHT_OF_A_FRAME
    }

    fn with_frames(frames: usize) -> Self {
        let layout = Self::layout(frames);
        // SAFETY: the layout is of some frames.
        let first = unsafe { alloc_zeroed(layout) }.cast::<StackFrame>();
        let first = NonNull::new(first).unwrap_or_else(|| handle_alloc_error(layout));
        Self { first, frames }
    }

    fn layout(frames: usize) -> Layout {
        Layout::array::<StackFrame>(frames).expect("the number of frames is bounded")
    }

    /// All of it with no frame yet, for the first run of the thread.
    pub(crate) fn all(&self) -> Frames {
        let oldest = self.first.as_ptr();
        Frames {
            oldest,
            next: oldest,
            end: oldest.wrapping_add(self.frames),
            #[cfg(test)]
            memory: None,
        }
    }
}

impl Drop for FrameStack {
    fn drop(&mut self) {
        // SAFETY: made with this layout. The runs of the thread are over, and their frames dropped.
        unsafe { dealloc(self.first.as_ptr().cast(), Self::layout(self.frames)) }
    }
}

/// The frames of one run of the interpreter, oldest first, as a slice of them.
///
/// Its layout is fixed, for code that the just-in-time compiler generates (`docs/jit.md` §4.6).
#[derive(Debug)]
#[repr(C)]
pub(crate) struct Frames {
    /// Where the next frame goes: right after the newest one.
    next: *mut StackFrame,
    /// Where the memory of the thread ends.
    end: *mut StackFrame,
    /// Where the oldest frame of the run is, or goes.
    oldest: *mut StackFrame,
    /// The memory, for the frames of a test, which are of no thread.
    #[cfg(test)]
    memory: Option<FrameStack>,
}

impl Frames {
    /// Where the fields are that compiled code reads and writes.
    pub(crate) const NEXT_AT: usize = std::mem::offset_of!(Frames, next);

    /// `frames`, of no thread, with room for some more.
    #[cfg(test)]
    pub(crate) fn of_no_thread(frames: Vec<StackFrame>) -> Self {
        let memory = FrameStack::with_frames(frames.len() + IN_RESERVE);
        let mut of_the_test = memory.all();
        of_the_test.memory = Some(memory);
        for frame in frames {
            of_the_test.push(frame);
        }
        of_the_test
    }

    /// The room after these frames, for a run inside theirs. No frame is added to these while it
    /// goes on.
    pub(crate) fn above(&self) -> Frames {
        Frames {
            next: self.next,
            end: self.end,
            oldest: self.next,
            #[cfg(test)]
            memory: None,
        }
    }

    /// Where the next frame goes.
    #[inline(always)]
    pub(crate) fn next(&self) -> *const StackFrame {
        self.next
    }

    /// Whether the memory of the thread has no room for one more frame.
    #[inline(always)]
    pub(crate) fn is_full(&self) -> bool {
        self.next == self.end
    }

    /// Adds `frame` as the newest one, for which there is room.
    #[inline(always)]
    pub(crate) fn push(&mut self, frame: StackFrame) {
        assert!(!self.is_full(), "no room for a frame");
        // SAFETY: a place in the memory of the thread with no frame in it.
        unsafe { self.next.write(frame) };
        self.next = self.next.wrapping_add(1);
    }

    /// Whether there is no frame. Asked of the pointers, as every question here that a call asks: the
    /// length of the slice takes a division.
    #[inline(always)]
    pub(crate) fn has_none(&self) -> bool {
        self.next == self.oldest
    }

    /// How high the frames go: a number that is the same again when the frames that came since are
    /// gone, and larger by [`HEIGHT_OF_A_FRAME`] for each that is there.
    #[inline(always)]
    pub(crate) fn height(&self) -> usize {
        self.next.addr()
    }

    /// The newest frame, if there is one.
    #[inline(always)]
    pub(crate) fn newest(&self) -> Option<&StackFrame> {
        // SAFETY: below `next` is the newest frame, if there is any.
        (!self.has_none()).then(|| unsafe { &*self.next.wrapping_sub(1) })
    }

    /// The newest frame, if there is one.
    #[inline(always)]
    pub(crate) fn newest_mut(&mut self) -> Option<&mut StackFrame> {
        // SAFETY: as for `newest`.
        (!self.has_none()).then(|| unsafe { &mut *self.next.wrapping_sub(1) })
    }

    /// Takes the newest frame away, if there is one.
    #[inline(always)]
    pub(crate) fn pop(&mut self) {
        if self.has_none() {
            return;
        }
        self.next = self.next.wrapping_sub(1);
        // SAFETY: the newest frame, which is none of these from here on.
        unsafe {
            self.next.drop_in_place();
            StackFrame::leaves_nothing_at(self.next);
        }
    }
}

impl Deref for Frames {
    type Target = [StackFrame];

    #[inline(always)]
    fn deref(&self) -> &[StackFrame] {
        // SAFETY: from the oldest frame up to `next` there is a frame in each place.
        unsafe {
            let count = self.next.offset_from_unsigned(self.oldest);
            std::slice::from_raw_parts(self.oldest, count)
        }
    }
}

impl DerefMut for Frames {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut [StackFrame] {
        // SAFETY: as for `deref`, and nobody else has a frame of them.
        unsafe {
            let count = self.next.offset_from_unsigned(self.oldest);
            std::slice::from_raw_parts_mut(self.oldest, count)
        }
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        while !self.has_none() {
            self.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(locals: usize) -> StackFrame {
        StackFrame::for_test(locals, 1)
    }

    fn locals_of(frames: &[StackFrame]) -> Vec<usize> {
        frames
            .iter()
            .map(|frame| frame.slots_for_a_test().0.len())
            .collect()
    }

    #[test]
    fn should_have_the_frames_of_a_run_after_those_of_the_run_that_it_is_in() {
        let memory = FrameStack::with_frames(4);
        let mut outer = memory.all();
        assert!(outer.is_empty());
        outer.push(frame(1));
        outer.push(frame(2));
        let mut inner = outer.above();
        assert!(inner.is_empty());
        inner.push(frame(3));
        let third = inner.as_ptr().cast_mut();
        assert_eq!(third, memory.first.as_ptr().wrapping_add(2));
        assert_eq!(
            (locals_of(&outer), locals_of(&inner)),
            (vec![1, 2], vec![3])
        );

        // no room for more than the memory has
        inner.push(frame(4));
        assert!(inner.is_full());
        inner.pop();
        assert!(!inner.is_full());
        inner.push(frame(6));
        assert_eq!(locals_of(&inner), [3, 6]);
        drop(inner);
        outer.pop();
        assert_eq!(locals_of(&outer), [1]);
        outer.pop();
        outer.pop();
        assert!(outer.is_empty());
    }

    #[test]
    fn should_have_frames_for_a_java_stack_and_for_the_error_of_it() {
        let frames = |bytes| FrameStack::for_java_stack(bytes).frames;
        assert_eq!(frames(HEIGHT_OF_A_FRAME * 100), 100 + IN_RESERVE);
        assert_eq!(frames(usize::MAX), frames(MOST_JAVA_STACK));
    }
}
