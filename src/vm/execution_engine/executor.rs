use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::engine::Engine;
use crate::vm::heap::heap::HEAP;
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::method_area::java_class::JavaClass;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::lookup::lookup_instance_method;
use crate::vm::method_area::method_area::with_method_area;
use crate::vm::stack::slot::Slot;
use crate::vm::stack::stack_frame::StackFrame;
use crate::vm::stack::stack_value::StackValueKind;
use crate::vm::threads;
use std::fmt;
use std::sync::Arc;

pub struct Executor {}

impl Executor {
    const INIT_METHOD: &'static str = "<init>:()V";

    pub fn invoke_static_method(
        class_name: &str,
        method_name: &str,
        args: &[StackValueKind],
    ) -> Result<Vec<i32>> {
        let java_class = CLASSES.get(class_name)?;
        Self::invoke_static_method_jc(&java_class, method_name, args)
    }

    pub fn invoke_static_method_jc(
        java_class: &Arc<JavaClass>,
        method_name: &str,
        args: &[StackValueKind],
    ) -> Result<Vec<i32>> {
        Self::exec_jc(java_class, method_name, args, None)
    }

    /// Invokes `java_method`, already resolved, on `args`, the receiver first for an instance
    /// method.
    pub fn invoke_method(
        java_method: &Arc<JavaMethod>,
        args: &[StackValueKind],
    ) -> Result<Vec<i32>> {
        Self::run(
            java_method,
            args,
            format_args!(
                "invoke {}.{}",
                java_method.class_name(),
                java_method.name_signature()
            ),
        )
    }

    /// Invokes a non-static method on an instance of a class.
    /// This method assumes arguments are already resolved; it doesn't perform lookups.
    /// Calls like invokevirtual and invokeinterface should be pre-resolved before calling this method.
    pub fn invoke_non_static_method(
        class_name: &str,
        method_name: &str,
        instance_ref: i32,
        args: &[StackValueKind],
    ) -> Result<Vec<i32>> {
        let java_class = CLASSES.get(class_name)?;
        Self::invoke_non_static_method_jc(&java_class, method_name, instance_ref, args)
    }

    /// Invokes a non-static method on an instance of a class.
    /// This method assumes arguments are already resolved; it doesn't perform lookups.
    /// Calls like invokevirtual and invokeinterface should be pre-resolved before calling this method.
    pub fn invoke_non_static_method_jc(
        java_class: &Arc<JavaClass>,
        method_name: &str,
        instance_ref: i32,
        args: &[StackValueKind],
    ) -> Result<Vec<i32>> {
        let new_args = {
            let mut new_args = Vec::with_capacity(args.len() + 1);
            new_args.push(instance_ref.into());
            new_args.extend_from_slice(args);
            new_args
        };
        Self::exec_jc(java_class, method_name, &new_args, None)
    }

    /// Invokes the method `method_name` that the class of the object `instance_ref` has, its own
    /// or an inherited one, as `invokevirtual` does.
    pub(crate) fn invoke_virtual_method(
        method_name: &str,
        instance_ref: i32,
        args: &[StackValueKind],
    ) -> Result<Vec<i32>> {
        let class_name = HEAP.get_instance_name(instance_ref)?;
        let java_method = lookup_instance_method(&class_name, method_name)?.ok_or_else(|| {
            Error::new_execution(&format!("{method_name} not found for class {class_name}"))
        })?;
        Self::invoke_non_static_method(java_method.class_name(), method_name, instance_ref, args)
    }

    pub fn invoke_default_constructor(class_name: &str) -> Result<i32> {
        let instance_with_default_fields = with_method_area(|method_area| {
            method_area.create_instance_with_default_fields(class_name)
        })?;

        let instance_ref = HEAP.create_instance(instance_with_default_fields);
        Self::exec(class_name, Self::INIT_METHOD, &[instance_ref.into()], None)?;

        Ok(instance_ref)
    }

    pub fn invoke_default_constructor_jc(java_class: &Arc<JavaClass>) -> Result<i32> {
        let instance_with_default_fields = with_method_area(|method_area| {
            method_area.create_instance_with_default_fields(java_class.this_class_name())
        })?;

        let instance_ref = HEAP.create_instance(instance_with_default_fields);
        Self::exec_jc(java_class, Self::INIT_METHOD, &[instance_ref.into()], None)?;

        Ok(instance_ref)
    }

    pub fn invoke_args_constructor(
        class_name: &str,
        full_signature: &str,
        args: &[StackValueKind],
        detailed_reason: Option<&str>,
    ) -> Result<i32> {
        let instance_with_default_fields = with_method_area(|method_area| {
            method_area.create_instance_with_default_fields(class_name)
        })?;

        let instance_ref = HEAP.create_instance(instance_with_default_fields);

        let mut new_args = Vec::with_capacity(args.len() + 1);
        new_args.push(instance_ref.into());
        new_args.extend_from_slice(args);
        Self::exec(class_name, full_signature, &new_args, detailed_reason)?;

        Ok(instance_ref)
    }

    /// Gives the calling OS thread, which is none that `Thread.start` made, the
    /// `java.lang.Thread` of the name `name_ref` in the group `group_ref`, and returns it. The
    /// thread is up from here on.
    pub(crate) fn attach_current_thread(group_ref: i32, name_ref: i32) -> Result<i32> {
        let instance_with_default_fields = with_method_area(|method_area| {
            method_area.create_instance_with_default_fields("java/lang/Thread")
        })?;

        let thread_obj_ref = HEAP.create_instance(instance_with_default_fields);
        // Bind this OS thread's identity before `<init>` runs, since `Thread.<init>` calls
        // `currentThread()` (and relies on `parent == this` to recognize such a thread).
        JavaThread::set_current_thread(thread_obj_ref);
        // Register the thread so it can be unparked (e.g. LockSupport) by other threads.
        threads::register_parker(thread_obj_ref);
        threads::introduce_current_thread(thread_obj_ref);
        threads::set_eetop(thread_obj_ref, threads::next_eetop())?;

        Self::exec(
            "java/lang/Thread",
            "<init>:(Ljava/lang/ThreadGroup;Ljava/lang/String;)V",
            &[thread_obj_ref.into(), group_ref.into(), name_ref.into()],
            Some("creation of the thread of an attached OS thread"),
        )?;
        // The thread is running, not NEW; reflect that in getState().
        threads::set_thread_status(thread_obj_ref, threads::thread_status::RUNNABLE);

        Ok(thread_obj_ref)
    }

    fn exec(
        class_name: &str,
        method_name: &str,
        args: &[StackValueKind],
        detailed_reason: Option<&str>,
    ) -> Result<Vec<i32>> {
        let java_class = CLASSES.get(class_name)?;
        Self::exec_jc(&java_class, method_name, args, detailed_reason)
    }

    fn exec_jc(
        java_class: &Arc<JavaClass>,
        method_name: &str,
        args: &[StackValueKind],
        detailed_reason: Option<&str>,
    ) -> Result<Vec<i32>> {
        let java_method = java_class.get_method(method_name)?;
        Self::run(
            &java_method,
            args,
            format_args!(
                "invoke {}.{method_name} {detailed_reason:?}",
                java_class.this_class_name()
            ),
        )
    }

    /// Runs `java_method` on `args` in a new frame; `reason` tells the log why, and is put
    /// into words only when the log takes it.
    fn run(
        java_method: &Arc<JavaMethod>,
        args: &[StackValueKind],
        reason: fmt::Arguments<'_>,
    ) -> Result<Vec<i32>> {
        Engine::execute(
            java_method,
            |stack_frame| Self::set_stack_arguments(stack_frame, java_method, args),
            reason,
        )
    }

    /// Lays `args` out in the callee's locals, tagging the receiver and every object or array
    /// parameter as a reference.
    ///
    /// [`StackValueKind`] records how wide a value is but not whether it is a reference: every
    /// VM-side caller hands an object reference over as a plain `I32`. The callee's own descriptor
    /// supplies the missing half, the same way it does for arguments arriving from the interpreter.
    ///
    /// Without this, an object reachable only through a VM-initiated call — the argument array of an
    /// `invokedynamic` bootstrap, say — would sit in an untagged local for the whole of that call and
    /// be invisible to a root scan, along with everything only it references.
    fn set_stack_arguments(
        stack_frame: &mut StackFrame,
        java_method: &JavaMethod,
        args: &[StackValueKind],
    ) -> Result<()> {
        let ref_chunks = java_method.arg_ref_chunks()?;

        let mut chunk_index = 0;
        for arg in args.iter() {
            match arg {
                StackValueKind::I32(value) if ref_chunks.get(chunk_index) == Some(&true) => {
                    stack_frame.set_local(chunk_index, Slot::Ref(*value))
                }
                StackValueKind::I32(value) => stack_frame.set_local(chunk_index, *value),
                StackValueKind::I64(value) => stack_frame.set_local(chunk_index, *value),
                StackValueKind::F32(value) => stack_frame.set_local(chunk_index, *value),
                StackValueKind::F64(value) => stack_frame.set_local(chunk_index, *value),
            }
            chunk_index += arg.chunks();
        }

        Ok(())
    }
}
