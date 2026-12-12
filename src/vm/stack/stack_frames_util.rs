use crate::vm::error::{Error, Result};
use crate::vm::heap::heap::HEAP;
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::method_area::instance_checker::InstanceChecker;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::stack::stack_frame::StackFrame;
use derive_new::new;
use getset::CopyGetters;
use std::collections::BTreeMap;
use std::sync::Arc;

pub struct StackFramesUtil {}

const REFLECTION: &str = "jdk/internal/reflect/Reflection";
const GET_CALLER_CLASS: &str = "getCallerClass:()Ljava/lang/Class;";
const CALLER_SENSITIVE: &str = "Ljdk/internal/reflect/CallerSensitive;";
const LAMBDA_FORM_COMPILED: &str = "Ljava/lang/invoke/LambdaForm$Compiled;";
const METHOD: &str = "java/lang/reflect/Method";
const METHOD_INVOKE: &str = "invoke:(Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;";
const METHOD_ACCESSOR_IMPL: &str = "jdk/internal/reflect/MethodAccessorImpl";
const PLATFORM_CLASS_LOADER: &str = "jdk/internal/loader/ClassLoaders$PlatformClassLoader";

/// What `Reflection.getCallerClass` finds on the stack.
#[derive(Debug, PartialEq)]
pub enum CallerClass {
    /// The class of the method that called the caller-sensitive method.
    Found(String),
    /// No frame left below the caller-sensitive method.
    NotFound,
    /// `Reflection.getCallerClass` was not called from a caller-sensitive method: the message of
    /// the `InternalError` HotSpot throws.
    Misuse(String),
}

#[derive(Debug, new, CopyGetters)]
#[getset(get_copy = "pub")]
pub struct StackElement {
    class_ref: i32,
    method_ref: i64,
    line_number: u16,
    /// Start bytecode index of the instruction this frame was executing, used to build helpful
    /// `NullPointerException` messages (JEP 358). Zero for native frames.
    bci: u16,
    is_native: bool,
}

impl StackFramesUtil {
    /// Finds the caller of the caller-sensitive method that called `Reflection.getCallerClass`,
    /// walking the stack like HotSpot's `JVM_GetCallerClass`: frame 0 must be
    /// `Reflection.getCallerClass` and frames 0 and 1 caller-sensitive; the caller is the first
    /// frame after them that a security stack walk doesn't skip.
    pub fn get_caller_class_name() -> Result<CallerClass> {
        // Copied out first: checking the frames' methods may load classes, which must not happen
        // while the stack is borrowed. The walk usually stops within a few frames of a stack that
        // may be thousands deep, a reflective recursion's, so the frames are copied out only as
        // far as it goes, a batch at a time, each twice the last.
        let mut frames = Vec::new();
        for n in 0.. {
            if n == frames.len() {
                frames = Self::newest_frames((2 * n).max(8))?;
                if n == frames.len() {
                    break;
                }
            }
            let (class_name, method_name) = &frames[n];
            let method = CLASSES.get(class_name)?.get_method(method_name)?;
            match n {
                0 if method_name != GET_CALLER_CLASS || class_name != REFLECTION => {
                    return Ok(CallerClass::Misuse(
                        "JVM_GetCallerClass must only be called from Reflection.getCallerClass"
                            .to_string(),
                    ));
                }
                0 | 1 => {
                    if !Self::is_caller_sensitive(class_name, &method)? {
                        return Ok(CallerClass::Misuse(format!(
                            "CallerSensitive annotation expected at frame {n}"
                        )));
                    }
                }
                _ => {
                    if !Self::is_ignored_by_security_stack_walk(class_name, &method)? {
                        return Ok(CallerClass::Found(class_name.clone()));
                    }
                }
            }
        }
        Ok(CallerClass::NotFound)
    }

    /// The class and method names of the newest `count` frames of the current thread, newest
    /// first.
    fn newest_frames(count: usize) -> Result<Vec<(String, String)>> {
        JavaThread::with_frames(|frames| {
            frames
                .take(count)
                .map(|frame| {
                    (
                        frame.current_class_name().to_string(),
                        frame.method_name().to_string(),
                    )
                })
                .collect()
        })
    }

    fn is_caller_sensitive(class_name: &str, method: &JavaMethod) -> Result<bool> {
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

    /// The stack trace of the throwable of class `throwable_name` being filled in on the current
    /// thread: its newest `max_stack_size` frames, newest first, as HotSpot's
    /// `java_lang_Throwable::fill_in_stack_trace` walks them, from the top and only as far as it
    /// takes. That skips the `fillInStackTrace` frames on top, of `Throwable` or of an override,
    /// then the constructors of the throwable below them, its own and its superclasses', so that
    /// the trace starts where it was thrown or had its stack trace filled in.
    pub fn collect_stack_trace(
        throwable_name: &str,
        max_stack_size: usize,
    ) -> Result<Vec<StackElement>> {
        // Looked up before the stack is borrowed, which must not see classes loaded.
        let throwable_classes = Self::class_and_superclasses(throwable_name)?;
        let is_throwables = |frame: &StackFrame, method: &str| {
            frame.method_name().split(':').next() == Some(method)
                && throwable_classes
                    .iter()
                    .any(|class| class == frame.current_class_name())
        };

        JavaThread::with_frames(|frames| {
            let mut stack_trace = Vec::new();
            for frame in frames
                .skip_while(|frame| is_throwables(frame, "fillInStackTrace"))
                .skip_while(|frame| is_throwables(frame, "<init>"))
                .take(max_stack_size)
            {
                let klass = CLASSES.get(frame.current_class_name())?;
                let method_name = frame.method_name();
                let method = klass.get_method(method_name)?;
                let method_raw = Arc::as_ptr(&method) as i64;

                let pc = frame.ex_pc();
                let line_numbers = frame.line_numbers();
                let instruction_line_num = Self::extract_line_number(line_numbers, pc);

                let class_ref = klass.mirror_clazz_ref()?;
                let native = method.is_native();

                stack_trace.push(StackElement::new(
                    class_ref,
                    method_raw,
                    instruction_line_num,
                    frame.bci() as u16,
                    native,
                ));
            }

            Ok::<_, Error>(stack_trace)
        })?
    }

    /// `class_name` and the names of its superclasses.
    fn class_and_superclasses(class_name: &str) -> Result<Vec<String>> {
        let mut classes = vec![class_name.to_string()];
        while let Some(parent) = CLASSES.get(&classes[classes.len() - 1])?.parent() {
            classes.push(parent.clone());
        }
        Ok(classes)
    }

    /// Collects the calling thread's full stack, newest frame first (index 0 = the currently
    /// executing method), up to `max_stack_size` frames. Unlike [`Self::collect_stack_trace`] this
    /// applies no throwable-specific frame skipping — it is used to snapshot an arbitrary thread's
    /// stack (e.g. `Thread.getStackTrace`) at a safepoint, where the newest frame is wherever the
    /// thread was paused.
    pub fn collect_current_stack(max_stack_size: usize) -> Result<Vec<StackElement>> {
        JavaThread::with_frames(|frames| {
            let mut elements = Vec::new();
            for frame in frames {
                if elements.len() >= max_stack_size {
                    break;
                }
                let klass = CLASSES.get(frame.current_class_name())?;
                let method = klass.get_method(frame.method_name())?;
                let method_raw = Arc::as_ptr(&method) as i64;
                // Use the call-site PC (`ex_pc`), like `collect_stack_trace`: for a caller frame the
                // live `pc` has already advanced past the invoke, so it would report the line after
                // the call rather than the call site.
                let line = Self::extract_line_number(frame.line_numbers(), frame.ex_pc());
                let class_ref = klass.mirror_clazz_ref()?;
                elements.push(StackElement::new(
                    class_ref,
                    method_raw,
                    line,
                    frame.bci() as u16,
                    method.is_native(),
                ));
            }
            Ok::<_, Error>(elements)
        })?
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
