//! The local references of a thread (JNI, "Local References"): the ones native code is handed
//! with its arguments and by the JNI functions it calls, which last until it deletes them or
//! returns.
//!
//! They come in frames. Every call of a native method starts one, and ends it when it returns,
//! with all the references made in it. Native code that makes many references in a row can start
//! one of its own in between with `PushLocalFrame`, and end it with `PopLocalFrame`.

use crate::vm::jni::handles;
use crate::vm::jni::java_thread::JavaThread;
use std::marker::PhantomData;
use std::rc::Rc;

/// A local reference: its id and the object it refers to, zero once the reference is deleted.
struct Local {
    id: usize,
    target: i32,
}

/// A frame of local references: where they start among the thread's.
struct Frame {
    start: usize,
    /// Whether `PushLocalFrame` started it, for `PopLocalFrame` to end. Otherwise a call of a
    /// native method did, and only its return ends it.
    pushed: bool,
}

/// The local references of a thread, by frame.
pub(crate) struct LocalFrames {
    /// The references of every frame, oldest first, and so by ascending id: ids only grow. A
    /// deleted one keeps its place, so that the frames after it keep theirs, until those that
    /// follow it are gone.
    locals: Vec<Local>,
    /// The frames, outermost first. A reference made with none of them open, by native code no
    /// native method called, lasts as long as the thread.
    frames: Vec<Frame>,
}

impl LocalFrames {
    pub(crate) const fn new() -> Self {
        Self {
            locals: Vec::new(),
            frames: Vec::new(),
        }
    }

    /// Makes a reference to `target` in the innermost frame, and returns its id.
    pub(super) fn add(&mut self, target: i32) -> usize {
        let id = handles::next_id();
        self.locals.push(Local { id, target });
        id
    }

    fn index_of(&self, id: usize) -> Option<usize> {
        self.locals.binary_search_by_key(&id, |local| local.id).ok()
    }

    /// The object the reference `id` refers to, `None` if the thread has no such reference.
    pub(super) fn target(&self, id: usize) -> Option<i32> {
        let target = self.locals[self.index_of(id)?].target;
        (target != 0).then_some(target)
    }

    /// The object of every reference of every frame.
    pub(crate) fn targets(&self) -> impl Iterator<Item = i32> + '_ {
        self.locals
            .iter()
            .map(|local| local.target)
            .filter(|target| *target != 0)
    }

    /// Ends the reference `id`, whichever frame it is in.
    pub(super) fn delete(&mut self, id: usize) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        self.locals[index].target = 0;
        // native code that makes and deletes references in a loop takes no room for it
        let start = self.frames.last().map_or(0, |frame| frame.start);
        while self.locals.len() > start && self.locals.last().is_some_and(|l| l.target == 0) {
            self.locals.pop();
        }
    }

    /// Makes room for `capacity` more references: whether there was any to make.
    pub(super) fn ensure_capacity(&mut self, capacity: usize) -> bool {
        self.locals.try_reserve(capacity).is_ok()
    }

    /// Starts a frame with room for `capacity` references, as `PushLocalFrame` does: whether
    /// there was room.
    pub(super) fn push(&mut self, capacity: usize) -> bool {
        let has_room = self.ensure_capacity(capacity);
        if has_room {
            self.start_frame(true);
        }
        has_room
    }

    /// Whether the innermost frame is one `PushLocalFrame` started.
    pub(super) fn in_pushed_frame(&self) -> bool {
        self.frames.last().is_some_and(|frame| frame.pushed)
    }

    /// Ends the innermost frame with its references, as `PopLocalFrame` does, if `PushLocalFrame`
    /// started it.
    pub(super) fn pop(&mut self) {
        if self.in_pushed_frame() {
            self.end_frames(self.frames.len() - 1);
        }
    }

    fn start_frame(&mut self, pushed: bool) {
        self.frames.push(Frame {
            start: self.locals.len(),
            pushed,
        });
    }

    /// Ends every frame from the one at `depth` in, with their references.
    fn end_frames(&mut self, depth: usize) {
        if let Some(frame) = self.frames.get(depth) {
            self.locals.truncate(frame.start);
        }
        self.frames.truncate(depth);
    }
}

/// The frame of local references a call of a native method runs in: started by [`enter`], and
/// ended, with any frame the native code pushed and left behind, when it is dropped.
///
/// [`enter`]: NativeFrame::enter
pub(crate) struct NativeFrame {
    depth: usize,
    _not_send: PhantomData<Rc<()>>,
}

impl NativeFrame {
    pub(crate) fn enter() -> Self {
        let depth = JavaThread::with_jni_locals(|locals| {
            locals.start_frame(false);
            locals.frames.len() - 1
        });
        Self {
            depth,
            _not_send: PhantomData,
        }
    }
}

impl Drop for NativeFrame {
    fn drop(&mut self) {
        JavaThread::with_jni_locals(|locals| locals.end_frames(self.depth));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets(locals: &LocalFrames, ids: &[usize]) -> Vec<Option<i32>> {
        ids.iter().map(|id| locals.target(*id)).collect()
    }

    #[test]
    fn should_end_a_frame_with_the_references_made_in_it() {
        let mut locals = LocalFrames::new();
        locals.start_frame(false);
        let outer = locals.add(1);
        locals.start_frame(false);
        let inner = locals.add(2);
        assert_eq!(targets(&locals, &[outer, inner]), [Some(1), Some(2)]);

        locals.end_frames(1);
        assert_eq!(targets(&locals, &[outer, inner]), [Some(1), None]);

        locals.end_frames(0);
        assert_eq!(targets(&locals, &[outer, inner]), [None, None]);
        assert!(locals.locals.is_empty());
    }

    #[test]
    fn should_pop_only_a_frame_that_was_pushed() {
        let mut locals = LocalFrames::new();
        locals.start_frame(false);
        let of_the_call = locals.add(1);

        locals.pop();
        assert_eq!(locals.target(of_the_call), Some(1));

        assert!(locals.push(16));
        let pushed = locals.add(2);
        assert!(locals.in_pushed_frame());
        locals.pop();
        assert!(!locals.in_pushed_frame());
        assert_eq!(targets(&locals, &[of_the_call, pushed]), [Some(1), None]);
    }

    #[test]
    fn should_end_the_frames_native_code_left_pushed() {
        let mut locals = LocalFrames::new();
        locals.start_frame(false);
        let of_the_call = locals.add(1);
        assert!(locals.push(0));
        assert!(locals.push(0));
        let pushed = locals.add(2);

        locals.end_frames(0);
        assert_eq!(targets(&locals, &[of_the_call, pushed]), [None, None]);
        assert!(locals.frames.is_empty());
    }

    #[test]
    fn should_delete_a_reference_of_any_frame() {
        let mut locals = LocalFrames::new();
        locals.start_frame(false);
        let outer = locals.add(1);
        let kept = locals.add(2);
        locals.start_frame(false);
        let inner = locals.add(3);

        locals.delete(outer);
        assert_eq!(
            targets(&locals, &[outer, kept, inner]),
            [None, Some(2), Some(3)]
        );
        // deleted twice, or never made: nothing happens
        locals.delete(outer);
        locals.delete(handles::next_id());

        // the inner frame still ends where it started
        locals.end_frames(1);
        assert_eq!(
            targets(&locals, &[outer, kept, inner]),
            [None, Some(2), None]
        );
    }

    #[test]
    fn should_take_no_room_for_references_made_and_deleted_in_a_loop() {
        let mut locals = LocalFrames::new();
        locals.start_frame(false);
        let kept = locals.add(1);
        for _ in 0..1000 {
            let id = locals.add(2);
            locals.delete(id);
        }
        assert_eq!(locals.locals.len(), 1);
        assert_eq!(locals.target(kept), Some(1));
    }

    #[test]
    fn should_keep_a_reference_made_in_no_frame() {
        let mut locals = LocalFrames::new();
        let id = locals.add(1);
        locals.start_frame(false);
        locals.end_frames(0);
        assert_eq!(locals.target(id), Some(1));
    }

    #[test]
    fn should_end_the_frame_of_a_native_call_when_it_returns() {
        let outer = NativeFrame::enter();
        let of_outer = handles::new_local(1);
        {
            let _inner = NativeFrame::enter();
            let of_inner = handles::new_local(2);
            assert_eq!(handles::resolve(of_inner), 2);
        }
        assert_eq!(handles::resolve(of_outer), 1);
        drop(outer);
        JavaThread::with_jni_locals(|locals| {
            assert!(locals.locals.is_empty());
            assert!(locals.frames.is_empty());
        });
    }
}
