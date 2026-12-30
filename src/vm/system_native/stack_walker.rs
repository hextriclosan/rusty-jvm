//! The natives of `java.lang.StackWalker` (JEP 259): a walk over the frames of the current
//! thread, which the JDK asks for in batches.
//!
//! A walk starts in `callStackWalk`. The VM takes what the frames of the thread have of
//! themselves ([`StackFramesUtil::collect_for_a_stack_walk`]), fills the first batch into
//! the buffer of the walker, and calls `AbstractStackWalker.doStackWalk`, which runs the
//! function of the program over the frames. While that runs, the frames below it do not
//! change: what was taken of them stays right. When the buffer is used up, the JDK asks for
//! the next batch by `fetchStackFrames`, with the anchor that it was given. The walk ends
//! when `doStackWalk` returns.
//!
//! The buffer is an array of objects that the JDK made, one for each frame: a
//! `ClassFrameInfo` where only the class of a frame is asked for, as for
//! `StackWalker.getCallerClass`, and a `StackFrameInfo` otherwise. The VM writes into each
//! what the JDK reads: the class, or the method as a `ResolvedMethodName`, the flags of the
//! method, and the instruction the frame is at.

use crate::vm::error::{Error, Result};
use crate::vm::exception::pending_helpers::set_pending_internal_error_with_message;
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::heap::heap::HEAP;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::known_field::KnownField;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::stack::stack_frames_util::{StackElement, StackFramesUtil};
use crate::vm::system_native::method_handle_natives::resolved_method_name::ResolvedMethodName;
use std::cell::RefCell;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

const ABSTRACT_STACK_WALKER: &str = "java/lang/StackStreamFactory$AbstractStackWalker";
const DO_STACK_WALK: &str = "doStackWalk:(JIIII)Ljava/lang/Object;";

/// The modes of a walk, as `StackStreamFactory` has them: only the class of a frame is asked
/// for, and the frames that a stack trace leaves out are in the walk.
const CLASS_INFO_ONLY: i32 = 0x2;
const SHOW_HIDDEN_FRAMES: i32 = 0x20;

/// The flags of a member beside those of its declaration, as `MethodHandleNatives.Constants`
/// has them.
const MN_IS_METHOD: i32 = 0x0001_0000;
const MN_IS_CONSTRUCTOR: i32 = 0x0002_0000;
const MN_CALLER_SENSITIVE: i32 = 0x0010_0000;
const MN_HIDDEN_MEMBER: i32 = 0x0040_0000;
/// The flags that a method is declared with: what a class file has of them.
const DECLARED: i32 = 0xffff;

static CLASS_OR_MEMBER_NAME: KnownField =
    KnownField::new("java/lang/ClassFrameInfo", "classOrMemberName");
static FLAGS: KnownField = KnownField::new("java/lang/ClassFrameInfo", "flags");
static BCI: KnownField = KnownField::new("java/lang/StackFrameInfo", "bci");
static NAME: KnownField = KnownField::new("java/lang/StackFrameInfo", "name");
static TYPE: KnownField = KnownField::new("java/lang/StackFrameInfo", "type");

/// A walk that is going on: the frames that it was started with, newest first, and how many
/// of them the JDK has been given.
struct Walk {
    frames: Vec<StackElement>,
    given: usize,
}

/// What tells one walk from another: the anchor that the JDK hands back for the next batch.
static ANCHORS: AtomicI64 = AtomicI64::new(1);

thread_local! {
    /// The walks of this thread that are going on, each with its anchor. A walk is of the
    /// thread that started it, and the function of one walk can start another.
    static WALKS: RefCell<Vec<(i64, Walk)>> = const { RefCell::new(Vec::new()) };
}

/// `java/lang/StackStreamFactory:checkStackWalkModes:()Z`
///
/// The JDK asks whether the VM has the modes of a walk as it has them itself.
pub(crate) fn check_stack_walk_modes() -> Result<bool> {
    Ok(true)
}

/// `java/lang/StackStreamFactory$AbstractStackWalker:callStackWalk:(IILjdk/internal/vm/ContinuationScope;Ljdk/internal/vm/Continuation;II[Ljava/lang/Object;)Ljava/lang/Object;`
///
/// Starts a walk for the walker `this`: fills the first batch of frames into `frames_ref`
/// from `start_index` on, calls `doStackWalk` of the walker, and gives what that returns.
#[allow(clippy::too_many_arguments)]
pub(crate) fn call_stack_walk(
    this: i32,
    mode: i32,
    skip_frames: i32,
    _continuation_scope: i32,
    _continuation: i32,
    buffer_size: i32,
    start_index: i32,
    frames_ref: i32,
) -> Result<i32> {
    let frames = StackFramesUtil::collect_for_a_stack_walk(mode & SHOW_HIDDEN_FRAMES != 0)?;
    let mut walk = Walk {
        frames,
        given: usize::try_from(skip_frames).unwrap_or(0),
    };
    let filled = walk.fill(mode, buffer_size, start_index, frames_ref)?;

    let anchor = ANCHORS.fetch_add(1, Ordering::Relaxed);
    WALKS.with(|walks| walks.borrow_mut().push((anchor, walk)));
    let returned = Executor::invoke_non_static_method(
        ABSTRACT_STACK_WALKER,
        DO_STACK_WALK,
        this,
        &[
            anchor.into(),
            skip_frames.into(),
            filled.into(),
            start_index.into(),
            (start_index + filled).into(),
        ],
    );
    // the walk is over, however `doStackWalk` ended
    WALKS.with(|walks| walks.borrow_mut().retain(|(of, _)| *of != anchor));
    Ok(returned?.first().copied().unwrap_or(0))
}

/// `java/lang/StackStreamFactory$AbstractStackWalker:fetchStackFrames:(IJIII[Ljava/lang/Object;)I`
///
/// Fills the next batch of the walk with the anchor `anchor` into `frames_ref`, from
/// `start_index` on. Returns how many frames it filled in: none when the walk is at the
/// oldest frame.
pub(crate) fn fetch_stack_frames(
    _this: i32,
    mode: i32,
    anchor: i64,
    _last_batch_frame_count: i32,
    buffer_size: i32,
    start_index: i32,
    frames_ref: i32,
) -> Result<i32> {
    // Taken out of the table while it is filled: filling makes objects, which runs Java.
    let taken = WALKS.with(|walks| {
        let mut walks = walks.borrow_mut();
        let at = walks.iter().position(|(of, _)| *of == anchor)?;
        Some(walks.remove(at))
    });
    let Some((anchor, mut walk)) = taken else {
        // as the reference JVM tells a walk that it does not know
        set_pending_internal_error_with_message("doStackWalk: corrupted buffers")?;
        return Ok(0);
    };
    let filled = walk.fill(mode, buffer_size, start_index, frames_ref);
    WALKS.with(|walks| walks.borrow_mut().push((anchor, walk)));
    filled
}

/// `java/lang/StackStreamFactory$AbstractStackWalker:setContinuation:(J[Ljava/lang/Object;Ljdk/internal/vm/Continuation;)V`
///
/// A walk goes on in the continuation below the one it was in. This VM has every thread on
/// a stack of its own, with no continuation: there is nothing to go on in.
pub(crate) fn set_continuation(
    _this: i32,
    _anchor: i64,
    _frames_ref: i32,
    _continuation: i32,
) -> Result<()> {
    Ok(())
}

/// `java/lang/StackFrameInfo:expandStackFrameInfo:()V`
///
/// Fills in the name and the descriptor of the method of the frame `this`, which the JDK
/// asks for only when the program asks for them.
pub(crate) fn expand_stack_frame_info(this: i32) -> Result<()> {
    let (method, _) = method_and_bci_of(this)?;
    if NAME.reference(this)? == 0 {
        NAME.set_reference(this, StringPoolHelper::get_string(method.name())?)?;
    }
    if TYPE.reference(this)? == 0 {
        let descriptor = method.get_method_descriptor().to_string();
        TYPE.set_reference(this, StringPoolHelper::create_string(&descriptor)?)?;
    }
    Ok(())
}

/// The method of the frame that a walk gave as the `StackFrameInfo` `stack_frame_info_ref`,
/// and the instruction that the frame was at.
pub(crate) fn method_and_bci_of(
    stack_frame_info_ref: i32,
) -> Result<(&'static Arc<JavaMethod>, usize)> {
    let resolved_ref = CLASS_OR_MEMBER_NAME.reference(stack_frame_info_ref)?;
    let (_, method) = ResolvedMethodName::method_of(resolved_ref)?;
    let bci = usize::try_from(BCI.int(stack_frame_info_ref)?).unwrap_or(0);
    Ok((method, bci))
}

impl Walk {
    /// Fills the frames that the JDK has not been given yet into the buffer `frames_ref`,
    /// from `start_index` on, up to its size `buffer_size`. Returns how many it filled in.
    fn fill(
        &mut self,
        mode: i32,
        buffer_size: i32,
        start_index: i32,
        frames_ref: i32,
    ) -> Result<i32> {
        let mut index = start_index;
        while index < buffer_size && self.given < self.frames.len() {
            let frame_ref = HEAP.get_array_value(frames_ref, index)?[0];
            fill_frame(frame_ref, &self.frames[self.given], mode)?;
            self.given += 1;
            index += 1;
        }
        Ok(index - start_index)
    }
}

/// Writes what the JDK reads of the frame `element` into `frame_ref`, the object that it
/// made for the frame: a `ClassFrameInfo` if `mode` asks for the class alone, and a
/// `StackFrameInfo` otherwise.
fn fill_frame(frame_ref: i32, element: &StackElement, mode: i32) -> Result<()> {
    let method = element.method();
    let klass = CLASSES.get(method.class_name())?;
    let class_ref = klass.mirror_clazz_ref()?;
    let (method_index, java_method) =
        klass.get_method_full(method.method_name()).ok_or_else(|| {
            let (class_name, name) = (method.class_name(), method.method_name());
            Error::new_execution(&format!(
                "a frame of {class_name}.{name}, which is not there"
            ))
        })?;

    let flags = flags_of(
        java_method.access_flags(),
        java_method.name() == "<init>",
        StackFramesUtil::is_caller_sensitive(method.class_name(), &java_method)?,
        StackFramesUtil::is_out_of_stack_traces(method)?,
    );
    // the JDK has a flag of its own there, which stays
    FLAGS.set_int(frame_ref, FLAGS.int(frame_ref)? | flags)?;

    if mode & CLASS_INFO_ONLY != 0 {
        return CLASS_OR_MEMBER_NAME.set_reference(frame_ref, class_ref);
    }
    let resolved = ResolvedMethodName::new_create_instance(class_ref, method_index as i64)?;
    resolved.propagate_all()?;
    CLASS_OR_MEMBER_NAME.set_reference(frame_ref, resolved.resolved_method_name_ref())?;
    BCI.set_int(frame_ref, i32::from(element.bci()))
}

/// The flags that the JDK reads of the method of a frame: those that the method is declared
/// with, `access_flags`, whether it is a constructor or any other method, whether it may ask
/// for its caller, and whether a stack trace leaves it out.
fn flags_of(access_flags: i32, is_constructor: bool, caller_sensitive: bool, hidden: bool) -> i32 {
    let mut flags = access_flags & DECLARED;
    flags |= match is_constructor {
        true => MN_IS_CONSTRUCTOR,
        false => MN_IS_METHOD,
    };
    if caller_sensitive {
        flags |= MN_CALLER_SENSITIVE;
    }
    if hidden {
        flags |= MN_HIDDEN_MEMBER;
    }
    flags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_tell_the_method_of_a_frame_by_its_flags() {
        const PUBLIC_STATIC_NATIVE: i32 = 0x0001 | 0x0008 | 0x0100;
        // a method as it is declared, and that it is no constructor
        assert_eq!(
            flags_of(PUBLIC_STATIC_NATIVE, false, false, false),
            PUBLIC_STATIC_NATIVE | MN_IS_METHOD
        );
        assert_eq!(
            flags_of(0x0001, true, false, false),
            0x0001 | MN_IS_CONSTRUCTOR
        );
        // one that may ask for its caller, and one that a stack trace leaves out
        assert_eq!(
            flags_of(0, false, true, false),
            MN_IS_METHOD | MN_CALLER_SENSITIVE
        );
        assert_eq!(
            flags_of(0, false, true, true),
            MN_IS_METHOD | MN_CALLER_SENSITIVE | MN_HIDDEN_MEMBER
        );
        // nothing of the VM's own above the flags of a declaration gets through
        assert_eq!(
            flags_of(0x7fff_0001u32 as i32, false, false, false) & !0xffff,
            MN_IS_METHOD
        );
        // the flag that the JDK keeps in the same field is none of these
        const RETAIN_CLASS_REF_BIT: i32 = 0x0800_0000;
        assert_eq!(flags_of(-1, true, true, true) & RETAIN_CLASS_REF_BIT, 0);
    }

    #[test]
    fn should_give_each_walk_an_anchor_of_its_own() {
        let first = ANCHORS.fetch_add(1, Ordering::Relaxed);
        let second = ANCHORS.fetch_add(1, Ordering::Relaxed);
        assert!(first > 0 && second > first);
    }
}
