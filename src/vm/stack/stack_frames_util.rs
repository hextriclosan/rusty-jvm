use crate::vm::error::{Error, Result};
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::HeapValue;
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::method_area::instance_checker::InstanceChecker;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::stack::stack_frame::{FrameMethod, StackFrame};
use derive_new::new;
use getset::CopyGetters;
use std::collections::BTreeMap;

pub struct StackFramesUtil {}

const REFLECTION: &str = "jdk/internal/reflect/Reflection";
const GET_CALLER_CLASS: &str = "getCallerClass:()Ljava/lang/Class;";
const CALLER_SENSITIVE: &str = "Ljdk/internal/reflect/CallerSensitive;";
const LAMBDA_FORM_COMPILED: &str = "Ljava/lang/invoke/LambdaForm$Compiled;";
const HIDDEN: &str = "Ljdk/internal/vm/annotation/Hidden;";
const FILL_IN_STACK_TRACE: &str = "fillInStackTrace";
const CONSTRUCTOR: &str = "<init>";
const METHOD: &str = "java/lang/reflect/Method";
const METHOD_INVOKE: &str = "invoke:(Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;";
const METHOD_ACCESSOR_IMPL: &str = "jdk/internal/reflect/MethodAccessorImpl";
const PLATFORM_CLASS_LOADER: &str = "jdk/internal/loader/ClassLoaders$PlatformClassLoader";

/// What `Reflection.getCallerClass` finds on the stack.
#[derive(Debug, PartialEq)]
pub enum CallerClass {
    /// The class of the method that called the caller-sensitive method: its mirror.
    Found(i32),
    /// No frame left below the caller-sensitive method.
    NotFound,
    /// `Reflection.getCallerClass` was not called from a caller-sensitive method: the message of
    /// the `InternalError` HotSpot throws.
    Misuse(String),
}

/// What a walk of the stack for the caller of a method goes by, of one method.
///
/// None of it changes while the VM runs: a class is never unloaded, its loader is the one that
/// defined it, and its mirror is the one it was given. So it is found the first time a walk
/// comes by a frame of the method, by the names of its class and of the method, and kept with
/// what the frames of the method have of it ([`FrameMethod::seen_by_a_caller_walk`]). A walk
/// after that reads it off each frame, and looks nothing up.
///
/// The mirror is a root of its class for the collector, which holds it for as long as the VM
/// runs: its reference here is no root of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SeenByACallerWalk {
    /// The mirror of the class of the method: what the walk gives when a frame of the method
    /// is the caller.
    class_ref: i32,
    /// Whether the method is `Reflection.getCallerClass` itself, which a walk starts at.
    is_get_caller_class: bool,
    /// Whether the method may ask for its caller: it is annotated `@CallerSensitive`, in a
    /// class of the bootstrap or of the platform class loader.
    caller_sensitive: bool,
    /// Whether a frame of the method is skipped as machinery of reflection or of method
    /// handles, and is not the caller.
    skipped: bool,
}

/// Where a frame is, as the frame tells it by itself, with nothing looked up: a thread takes it
/// of each of its frames whenever it stops at a safepoint, and somebody asks for a trace of it
/// next to never. It becomes a [`StackElement`] then.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FramePlace {
    method: &'static FrameMethod,
    /// Of the instruction that called the method of the frame above it, or that threw. The live
    /// `pc` of a frame that called has already moved past the call, and would give the line
    /// after it.
    pc: u16,
    bci: u16,
}

impl FramePlace {
    /// Of `frame`, at the instruction it is at.
    pub(crate) fn of(frame: &StackFrame) -> Self {
        Self {
            method: frame.method(),
            pc: frame.ex_pc() as u16,
            bci: frame.bci() as u16,
        }
    }

    /// The name and the descriptor of the method the frame is of.
    #[cfg(test)]
    pub(crate) fn method_name(&self) -> &'static str {
        self.method.method_name()
    }
}

/// One frame of a stack trace: what is read off the frame when the trace is taken. The rest
/// of what a `StackTraceElement` tells is found by it when somebody asks for the elements,
/// which is seldom: most exceptions are caught and never asked.
#[derive(Debug, Clone, Copy, new, CopyGetters)]
#[getset(get_copy = "pub")]
pub struct StackElement {
    /// What every frame of the method has of it, which is there for as long as the VM runs.
    method: &'static FrameMethod,
    line_number: u16,
    /// Start bytecode index of the instruction this frame was executing, used to build helpful
    /// `NullPointerException` messages (JEP 358). Zero for native frames.
    bci: u16,
}

impl StackElement {
    /// Of `frame`, at the instruction it is at: the one that called the method of the frame
    /// above it, or that threw.
    fn of(frame: &StackFrame) -> Self {
        Self::at(FramePlace::of(frame))
    }

    /// Of the frame that is at `place`.
    pub(crate) fn at(place: FramePlace) -> Self {
        let line_number = place.method.line_at(place.pc.into());
        Self::new(place.method, line_number, place.bci)
    }

    /// Whether the frame is one of a native method.
    pub fn is_native(&self) -> bool {
        self.method.is_native()
    }
}

const STACK_WALKER: &str = "java/lang/StackWalker";
const ABSTRACT_STACK_WALKER: &str = "java/lang/StackStreamFactory$AbstractStackWalker";

impl StackFramesUtil {
    /// Finds the caller of the caller-sensitive method that called `Reflection.getCallerClass`,
    /// walking the stack like HotSpot's `JVM_GetCallerClass`: frame 0 must be
    /// `Reflection.getCallerClass` and frames 0 and 1 caller-sensitive; the caller is the first
    /// frame after them that a security stack walk doesn't skip.
    ///
    /// What the walk goes by is kept with the method of each frame ([`SeenByACallerWalk`]): only
    /// the first walk that comes by a method looks its class and its annotations up.
    pub fn get_caller_class() -> Result<CallerClass> {
        // Copied out first: what is found of a method the first time may load classes, which
        // must not happen while the stack is borrowed. The walk usually stops within a few frames
        // of a stack that may be thousands deep, a reflective recursion's, so the frames are
        // copied out only as far as it goes, a batch at a time, each twice the last.
        let mut methods = Vec::new();
        for n in 0.. {
            if n == methods.len() {
                methods = Self::methods_of_the_newest_frames((2 * n).max(8))?;
                if n == methods.len() {
                    break;
                }
            }
            let seen = methods[n].seen_by_a_caller_walk(Self::seen_by_a_caller_walk)?;
            if let Some(told) = Self::told_by_frame(n, seen) {
                return Ok(told);
            }
        }
        Ok(CallerClass::NotFound)
    }

    /// What frame `n` of the walk, the newest being frame 0, tells of the caller when its
    /// method is `seen` so: nothing if the walk goes on to the next frame.
    fn told_by_frame(n: usize, seen: SeenByACallerWalk) -> Option<CallerClass> {
        match n {
            0 if !seen.is_get_caller_class => Some(CallerClass::Misuse(
                "JVM_GetCallerClass must only be called from Reflection.getCallerClass"
                    .to_string(),
            )),
            0 | 1 if !seen.caller_sensitive => Some(CallerClass::Misuse(format!(
                "CallerSensitive annotation expected at frame {n}"
            ))),
            0 | 1 => None,
            _ if seen.skipped => None,
            _ => Some(CallerClass::Found(seen.class_ref)),
        }
    }

    /// What a walk for a caller goes by, of the method `method_name` of the class `class_name`.
    fn seen_by_a_caller_walk(class_name: &str, method_name: &str) -> Result<SeenByACallerWalk> {
        let class = CLASSES.get(class_name)?;
        let method = class.get_method(method_name)?;
        Ok(SeenByACallerWalk {
            class_ref: class.mirror_clazz_ref()?,
            is_get_caller_class: class_name == REFLECTION && method_name == GET_CALLER_CLASS,
            caller_sensitive: Self::is_caller_sensitive(class_name, &method)?,
            skipped: Self::is_ignored_by_security_stack_walk(class_name, &method)?,
        })
    }

    /// What the newest `count` frames of the current thread have of their methods, newest
    /// first.
    fn methods_of_the_newest_frames(count: usize) -> Result<Vec<&'static FrameMethod>> {
        JavaThread::with_frames(|frames| frames.take(count).map(StackFrame::method).collect())
    }

    pub(crate) fn is_caller_sensitive(class_name: &str, method: &JavaMethod) -> Result<bool> {
        Ok(method.has_annotation(CALLER_SENSITIVE) && Self::is_privileged(class_name)?)
    }

    /// Whether a frame of `method` is reflection or method handle machinery, as HotSpot's
    /// `Method::is_ignored_by_security_stack_walk` decides.
    fn is_ignored_by_security_stack_walk(class_name: &str, method: &JavaMethod) -> Result<bool> {
        if class_name == METHOD && method.name_signature() == METHOD_INVOKE {
            return Ok(true);
        }
        if InstanceChecker::checkcast(class_name, METHOD_ACCESSOR_IMPL)? {
            return Ok(true);
        }
        let method_handle_adapter =
            method.is_polymorphic_signature() || method.has_annotation(LAMBDA_FORM_COMPILED);
        Ok(method_handle_adapter && Self::is_privileged(class_name)?)
    }

    /// Whether `class_name` was defined by the bootstrap or platform class loader: HotSpot
    /// ignores `@CallerSensitive`, `@PolymorphicSignature` and `@LambdaForm.Compiled` on any other
    /// class.
    fn is_privileged(class_name: &str) -> Result<bool> {
        let mirror_ref = CLASSES.get(class_name)?.mirror_clazz_ref()?;
        let loader_ref =
            HEAP.get_object_field_value(mirror_ref, "java/lang/Class", "classLoader")?[0];
        Ok(loader_ref == 0 || HEAP.get_instance_name(loader_ref)? == PLATFORM_CLASS_LOADER)
    }

    /// Whether a stack trace leaves the frames of `method` out, as HotSpot's
    /// `Method::is_hidden` decides: every method of a hidden class, and a method of the JDK
    /// that has the annotation `@Hidden`. HotSpot ignores the annotation on a class of any
    /// loader but the bootstrap and the platform one.
    ///
    /// It is found by the names of the class and of the method the first time a stack trace
    /// comes by a frame of the method, and kept with what the frames of the method have of it.
    pub(crate) fn is_out_of_stack_traces(method: &FrameMethod) -> Result<bool> {
        method.is_out_of_stack_traces(|class_name, method_name| {
            let klass = CLASSES.get(class_name)?;
            if klass.is_hidden() {
                return Ok(true);
            }
            let method = klass.get_method(method_name)?;
            Ok(method.has_annotation(HIDDEN) && Self::is_privileged(class_name)?)
        })
    }

    /// The stack trace of the throwable `throwable_ref` being filled in on the current thread:
    /// its newest `max_stack_size` frames, newest first, as HotSpot's
    /// `java_lang_Throwable::fill_in_stack_trace` walks them, from the top and only as far as it
    /// takes. That skips the `fillInStackTrace` frames on top, then the constructors of the
    /// throwable below them, its own and those of the classes above it, so that the trace
    /// starts where it was thrown or had its stack trace filled in. Of the frames below, those
    /// that [a stack trace leaves out](Self::is_out_of_stack_traces) are not in it.
    ///
    /// A frame gives what the trace keeps of it by itself: nothing is looked up by a name for
    /// a method that a stack trace came by before.
    pub fn collect_stack_trace(
        throwable_ref: i32,
        max_stack_size: usize,
    ) -> Result<Vec<StackElement>> {
        let is_of_the_throwable = |class_name: &str| {
            let is_one = HEAP.inspect(throwable_ref, |object| match object {
                HeapValue::Object(throwable) => throwable.is_instance_of(class_name),
                HeapValue::Arr(_) => false,
            });
            is_one.unwrap_or(false)
        };

        JavaThread::with_frames(|frames| {
            let mut stack_trace = Vec::new();
            let mut filling_in = true;
            let mut constructing = true;
            for frame in frames {
                if stack_trace.len() >= max_stack_size {
                    break;
                }
                let method = frame.method();
                // only of a class of the throwable: a method of any other class that has one
                // of these names is in the trace
                if filling_in {
                    if method.is_named(FILL_IN_STACK_TRACE)
                        && is_of_the_throwable(method.class_name())
                    {
                        continue;
                    }
                    filling_in = false;
                }
                if constructing {
                    if method.is_named(CONSTRUCTOR) && is_of_the_throwable(method.class_name()) {
                        continue;
                    }
                    constructing = false;
                }
                if Self::is_out_of_stack_traces(method)? {
                    continue;
                }
                stack_trace.push(StackElement::of(frame));
            }

            Ok::<_, Error>(stack_trace)
        })?
    }

    /// The frames of the current thread for a walk of `java.lang.StackWalker`, newest first,
    /// as HotSpot's `StackWalk::walk` takes them. The frames on top are those of the walker
    /// itself, of `StackWalker` and of the classes that walk for it: they are not in the
    /// walk, which starts at the method that asked for it. Of the frames below, those that
    /// [a stack trace leaves out](Self::is_out_of_stack_traces) are not in it either, unless
    /// `shows_hidden` is set: the walker has the option `SHOW_HIDDEN_FRAMES`.
    pub(crate) fn collect_for_a_stack_walk(shows_hidden: bool) -> Result<Vec<StackElement>> {
        JavaThread::with_frames(|frames| {
            let mut elements = Vec::new();
            let mut of_the_walker = true;
            for frame in frames {
                let method = frame.method();
                if of_the_walker {
                    if Self::is_of_the_stack_walker(method.class_name())? {
                        continue;
                    }
                    of_the_walker = false;
                }
                if !shows_hidden && Self::is_out_of_stack_traces(method)? {
                    continue;
                }
                elements.push(StackElement::of(frame));
            }
            Ok::<_, Error>(elements)
        })?
    }

    /// Whether `class_name` is a class of the stack walker itself: `StackWalker`, the class
    /// that walks for it, or a class right below that one.
    fn is_of_the_stack_walker(class_name: &str) -> Result<bool> {
        if class_name == STACK_WALKER || class_name == ABSTRACT_STACK_WALKER {
            return Ok(true);
        }
        Ok(CLASSES.get(class_name)?.parent().as_deref() == Some(ABSTRACT_STACK_WALKER))
    }

    /// Collects the calling thread's full stack, newest frame first (index 0 = the currently
    /// executing method), up to `max_stack_size` frames. Unlike [`Self::collect_stack_trace`] this
    /// applies no throwable-specific frame skipping: it is what `Thread.getStackTrace` gives.
    pub fn collect_current_stack(max_stack_size: usize) -> Result<Vec<StackElement>> {
        JavaThread::with_frames(|frames| {
            Self::elements_at(frames.map(FramePlace::of), max_stack_size)
        })?
    }

    /// The stack trace of a thread whose frames are at `places`, newest first: up to
    /// `max_stack_size` of them, without those that [a stack trace leaves
    /// out](Self::is_out_of_stack_traces).
    pub(crate) fn elements_at(
        places: impl Iterator<Item = FramePlace>,
        max_stack_size: usize,
    ) -> Result<Vec<StackElement>> {
        let mut elements = Vec::new();
        for place in places {
            if elements.len() >= max_stack_size {
                break;
            }
            if Self::is_out_of_stack_traces(place.method)? {
                continue;
            }
            elements.push(StackElement::at(place));
        }
        Ok(elements)
    }

    pub fn extract_line_number(line_numbers: &BTreeMap<u16, u16>, pc: usize) -> u16 {
        let instruction_line_num = line_numbers
            .range(..=&(pc as u16))
            .next_back()
            .map(|(_pc, line)| *line)
            .unwrap_or_default();
        instruction_line_num
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::Arc;

    const CLASS_REF: i32 = 41;

    fn seen(
        is_get_caller_class: bool,
        caller_sensitive: bool,
        skipped: bool,
    ) -> SeenByACallerWalk {
        SeenByACallerWalk {
            class_ref: CLASS_REF,
            is_get_caller_class,
            caller_sensitive,
            skipped,
        }
    }

    fn misuse(message: &str) -> Option<CallerClass> {
        Some(CallerClass::Misuse(message.to_string()))
    }

    #[test]
    fn should_start_a_walk_at_get_caller_class_alone() {
        let told = StackFramesUtil::told_by_frame(0, seen(false, true, false));
        assert_eq!(
            told,
            misuse("JVM_GetCallerClass must only be called from Reflection.getCallerClass")
        );
        // the method itself, which is caller-sensitive: the walk goes on
        assert_eq!(
            StackFramesUtil::told_by_frame(0, seen(true, true, false)),
            None
        );
    }

    #[test]
    fn should_refuse_a_method_that_may_not_ask_for_its_caller() {
        assert_eq!(
            StackFramesUtil::told_by_frame(0, seen(true, false, false)),
            misuse("CallerSensitive annotation expected at frame 0")
        );
        assert_eq!(
            StackFramesUtil::told_by_frame(1, seen(false, false, false)),
            misuse("CallerSensitive annotation expected at frame 1")
        );
        // one that may, whether a walk would skip its frames or not
        assert_eq!(
            StackFramesUtil::told_by_frame(1, seen(false, true, false)),
            None
        );
        assert_eq!(
            StackFramesUtil::told_by_frame(1, seen(false, true, true)),
            None
        );
    }

    #[test]
    fn should_find_the_caller_in_the_first_frame_that_is_not_skipped() {
        let found = Some(CallerClass::Found(CLASS_REF));
        assert_eq!(
            StackFramesUtil::told_by_frame(2, seen(false, false, true)),
            None
        );
        assert_eq!(
            StackFramesUtil::told_by_frame(2, seen(false, false, false)),
            found
        );
        // however far down, and a method that may ask for its own caller is a caller as well
        assert_eq!(
            StackFramesUtil::told_by_frame(40, seen(false, true, false)),
            found
        );
        assert_eq!(
            StackFramesUtil::told_by_frame(3, seen(true, true, false)),
            found
        );
    }

    #[test]
    fn should_find_once_what_a_walk_goes_by_of_a_method() {
        let method = FrameMethod::native(
            Arc::new("lookup:()Ljava/lang/invoke/MethodHandles$Lookup;".to_string()),
            Arc::new("java/lang/invoke/MethodHandles".to_string()),
        );
        let asked = Cell::new(0);

        // nothing is kept of a method that could not be looked up
        let failed = method.seen_by_a_caller_walk(|_, _| Err(Error::new_execution("no class")));
        assert!(failed.is_err());

        let found = method
            .seen_by_a_caller_walk(|class_name, method_name| {
                asked.set(asked.get() + 1);
                assert_eq!(class_name, "java/lang/invoke/MethodHandles");
                assert_eq!(
                    method_name,
                    "lookup:()Ljava/lang/invoke/MethodHandles$Lookup;"
                );
                Ok(seen(false, true, false))
            })
            .unwrap();
        assert_eq!(found, seen(false, true, false));
        // found, it is not looked up again
        let again = method
            .seen_by_a_caller_walk(|_, _| panic!("looked up a second time"))
            .unwrap();
        assert_eq!(again, found);
        assert_eq!(asked.get(), 1);
    }
}
