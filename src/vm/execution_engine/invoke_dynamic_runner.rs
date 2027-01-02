use crate::vm::commons::tables::DashMap;
use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::common::last_frame_mut;
use crate::vm::execution_engine::dynamic_constant::static_arguments;
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::invoker::{arguments_off_the_frame, arguments_off_the_stack};
use crate::vm::execution_engine::lambda_site::given_by;
use crate::vm::execution_engine::ldc_resolution_manager::{
    build_methodtype_ref, resolve_method_handle,
};
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::gc;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::{clazz_ref, ref_arg_chunks};
use crate::vm::jni::java_thread::{JavaThread, TempRootsGuard};
use crate::vm::method_area::call_site_refs::Given;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::primitives_helper::name_of_type;
use crate::vm::stack::slot::Slot;
use crate::vm::stack::stack_frame::{StackFrame, StackFrames};
use crate::vm::stack::stack_value::StackValueKind;
use crate::vm::system_native::method_handle_natives::invocation::invoke_exact;
use crate::vm::system_native::method_handle_natives::types::ReferenceKind;
use derive_new::new;
use getset::{CopyGetters, Getters};
use jclassmodel::attributes::BootstrapMethodInfo;
use std::sync::Arc;

/// The `InvokeDynamicRunner` is responsible for handling the `invokedynamic` instruction in the JVM.
/// It resolves the dynamic call site, caches the resolved method, and invokes it with the appropriate
/// arguments.
#[derive(Debug, Default)]
pub(crate) struct InvokeDynamicRunner {
    resolved_methods: DashMap<u16, Arc<ResolvedMethod>>,
}

impl InvokeDynamicRunner {
    /// The call sites linked so far, each an object only this cache holds.
    pub(crate) fn references(&self) -> Vec<i32> {
        self.resolved_methods
            .iter()
            .map(|resolved| resolved.method_handle_dynamic_invoked_ref())
            .collect()
    }
}

/// Puts what a call site gives onto the operand stack of `stack_frame`, in the place of the
/// arguments. Returns whether it did: what the handle of the call site returns has to be asked
/// of the handle.
pub(crate) fn give(stack_frame: &mut StackFrame, given: &Given) -> Result<bool> {
    match given {
        Given::Object(reference) => stack_frame.push(Slot::Ref(*reference))?,
        Given::Instance(captured) => {
            // a collection finds the arguments in the frame, and they leave it after
            gc::make_room(captured.layout().size())?;
            let arguments = arguments_off_the_frame(stack_frame, captured.chunks());
            let instance = captured.instance(&arguments).ok_or_else(|| {
                Error::new_execution("the object of a lambda has no place for an argument")
            })?;
            stack_frame.push(Slot::Ref(HEAP.create_instance(instance)))?;
        }
        Given::ByTheHandle => return Ok(false),
    }
    Ok(true)
}

#[derive(Debug, new, CopyGetters, Getters)]
struct ResolvedMethod {
    #[get_copy = "pub"]
    method_handle_dynamic_invoked_ref: i32,
    /// Which chunks of the arguments of the call site hold a reference: one for each chunk.
    #[get = "pub"]
    argument_references: Box<[bool]>,
    /// What the call site gives, if that can be told without a call of the handle.
    #[get = "pub"]
    given: Given,
}

/// Contains all relevant metadata required to resolve an `invokedynamic` call site.
/// This struct represents the constants and arguments extracted from the `BootstrapMethods` attribute
/// and associated constant pool entries.
#[derive(Debug, Clone, Getters, CopyGetters)]
struct BootstrapInfo {
    /// The kind of reference used to look up the bootstrap method handle.
    ///
    /// Determines the lookup mechanism (e.g., `REF_invokeStatic`, `REF_invokeVirtual`, etc.).
    #[get_copy = "pub"]
    ref_kind: ReferenceKind,

    /// Fully qualified internal class name (e.g., `java/lang/invoke/StringConcatFactory`)
    /// where the bootstrap method is declared.
    #[get = "pub"]
    bootstrap_method_class: String,

    /// Name of the bootstrap method (e.g., `"makeConcatWithConstants"`).
    #[get = "pub"]
    bootstrap_method_name: String,

    /// Descriptor of the bootstrap method (e.g.,
    /// `"(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/CallSite;"`).
    #[get = "pub"]
    bootstrap_method_descriptor: String,

    /// The static arguments of the bootstrap method, by their indexes in the constant pool.
    #[get = "pub"]
    bootstrap_args: Vec<u16>,

    /// The name of the method being dynamically resolved by the `invokedynamic` instruction.
    ///
    /// This is the symbolic name seen in the constant pool — not the name of the bootstrap method itself.
    #[get = "pub"]
    invoke_dynamic_name: String,

    /// The method descriptor for the call site to be created by the bootstrap method.
    ///
    /// For example: `"(Ljava/lang/String;)Ljava/lang/String;"`.
    #[get = "pub"]
    invoke_dynamic_descriptor: String,
}

impl TryFrom<BootstrapMethodInfo> for BootstrapInfo {
    type Error = Error;

    fn try_from(value: BootstrapMethodInfo) -> Result<Self> {
        Ok(BootstrapInfo {
            ref_kind: value.ref_kind().try_into()?,
            bootstrap_method_class: value.class_name().clone(),
            bootstrap_method_name: value.method_name().clone(),
            bootstrap_method_descriptor: value.method_descriptor().clone(),
            bootstrap_args: value.bootstrap_arguments_cpool_indexes().clone(),
            invoke_dynamic_name: value.invoke_dynamic_method_name().clone(),
            invoke_dynamic_descriptor: value.invoke_dynamic_method_descriptor().clone(),
        })
    }
}

impl InvokeDynamicRunner {
    /// Runs the invokedynamic call site logic, resolving it if not cached,
    /// and invoking the dynamic method with the correct arguments.
    pub fn run(
        &self,
        stack_frames: &mut StackFrames,
        current_class_name: &str,
        invokedynamic_index: u16,
    ) -> Result<()> {
        let resolved_method = self.resolved(current_class_name, invokedynamic_index)?;
        let given = resolved_method.given();
        if let Some(call_sites) = last_frame_mut(stack_frames)?.call_site_refs() {
            call_sites.keep(invokedynamic_index, given.clone());
        }
        if give(last_frame_mut(stack_frames)?, given)? {
            return Ok(());
        }

        let method_handle_dynamic_invoked_ref =
            resolved_method.method_handle_dynamic_invoked_ref();
        let references = resolved_method.argument_references();
        let args_to_invoke_with = arguments_off_the_stack(stack_frames, references.len())?;
        // The arguments are off the caller's operand stack and in no frame yet: the handle runs
        // Java of its own, and may initialize a class, before its target's frame takes them.
        let slots = references.iter().zip(args_to_invoke_with.iter());
        let _roots =
            JavaThread::hold_temp_roots(slots.map(|(is_reference, value)| match is_reference {
                true => Slot::Ref(*value),
                false => Slot::Value(*value),
            }));

        invoke_exact(method_handle_dynamic_invoked_ref, &args_to_invoke_with)
    }

    /// What the call site is linked to, linking it first if this is its first run.
    ///
    /// No part of the cache is locked while the call site is linked, nor while it runs: both are
    /// Java code, which a thread can be stopped in for a garbage collection that has to read the
    /// cache, and which can get to another call site of the class on the same thread. If several
    /// threads link the call site at once, the first to finish wins and the others take its
    /// result, as JVMS §5.4.3.6 has it.
    fn resolved(
        &self,
        current_class_name: &str,
        invokedynamic_index: u16,
    ) -> Result<Arc<ResolvedMethod>> {
        if let Some(resolved) = self.resolved_methods.get(&invokedynamic_index) {
            return Ok(Arc::clone(&resolved));
        }
        let resolved = Arc::new(Self::resolve(current_class_name, invokedynamic_index)?);
        let winner = self
            .resolved_methods
            .entry(invokedynamic_index)
            .or_insert(resolved);
        Ok(Arc::clone(&winner))
    }

    fn resolve(current_class_name: &str, invokedynamic_index: u16) -> Result<ResolvedMethod> {
        let bootstrap_info =
            Self::extract_bootstrap_info(current_class_name, invokedynamic_index)?;
        // `_roots` keeps the assembled arguments reachable until the bootstrap call has taken them.
        let (args, _roots) = Self::prepare_args(current_class_name, &bootstrap_info)?;
        let method_handle_dynamic_invoked_ref = Self::build_method_handle_dynamic_invoked(&args)?;

        let references: Box<[bool]> =
            ref_arg_chunks(&bootstrap_info.invoke_dynamic_descriptor().parse()?, false)?.into();
        let given = given_by(
            bootstrap_info.bootstrap_method_class(),
            method_handle_dynamic_invoked_ref,
            references.len(),
        )?;
        Ok(ResolvedMethod::new(
            method_handle_dynamic_invoked_ref,
            references,
            given,
        ))
    }

    fn build_method_handle_dynamic_invoked(args: &[StackValueKind; 6]) -> Result<i32> {
        let call_site_ref = Executor::invoke_static_method(
            "java/lang/invoke/BootstrapMethodInvoker",
            "invoke:(Ljava/lang/Class;Ljava/lang/invoke/MethodHandle;Ljava/lang/String;Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Class;)Ljava/lang/Object;",
            args,
        )?[0];

        let call_site_name = HEAP.get_instance_name(call_site_ref)?;

        let method_handle_dynamic_invoked_ref = Executor::invoke_non_static_method(
            &call_site_name,
            "dynamicInvoker:()Ljava/lang/invoke/MethodHandle;",
            call_site_ref,
            &[],
        )?[0];
        Ok(method_handle_dynamic_invoked_ref)
    }

    fn prepare_args(
        current_class_name: &str,
        bootstrap_info: &BootstrapInfo,
    ) -> Result<([StackValueKind; 6], TempRootsGuard)> {
        // The guard goes back to the caller, to cover the bootstrap call itself.
        let (arguments_ref, mut roots) =
            static_arguments(current_class_name, bootstrap_info.bootstrap_args())?;

        let call_site_clazz = clazz_ref("java/lang/invoke/CallSite")?;
        roots.add_root(Slot::Ref(call_site_clazz));

        let method_handle_ref = resolve_method_handle(
            current_class_name,
            bootstrap_info.ref_kind(),
            bootstrap_info.bootstrap_method_class(),
            bootstrap_info.bootstrap_method_name(),
            bootstrap_info.bootstrap_method_descriptor(),
        )?;
        roots.add_root(Slot::Ref(method_handle_ref));

        let method_name_ref = StringPoolHelper::get_string(bootstrap_info.invoke_dynamic_name())?;
        roots.add_root(Slot::Ref(method_name_ref));
        let invoke_dynamic_methodtype_or_type_ref = match bootstrap_info.ref_kind() {
            ReferenceKind::REF_invokeStatic
            | ReferenceKind::REF_invokeInterface
            | ReferenceKind::REF_invokeVirtual => {
                build_methodtype_ref(bootstrap_info.invoke_dynamic_descriptor())
            }
            ReferenceKind::REF_getField => {
                clazz_ref(name_of_type(bootstrap_info.invoke_dynamic_descriptor()))
            }
            ReferenceKind::REF_getStatic
            | ReferenceKind::REF_putField
            | ReferenceKind::REF_putStatic
            | ReferenceKind::REF_invokeSpecial
            | ReferenceKind::REF_newInvokeSpecial => {
                return Err(Error::new_execution(&format!(
                    "Unsupported yet reference kind for getting method/type ref: {:?}",
                    bootstrap_info.ref_kind()
                )))
            }
        }?;
        roots.add_root(Slot::Ref(invoke_dynamic_methodtype_or_type_ref));

        let current_clazz = clazz_ref(current_class_name)?;
        roots.add_root(Slot::Ref(current_clazz));

        let args = [
            call_site_clazz.into(),
            method_handle_ref.into(),
            method_name_ref.into(),
            invoke_dynamic_methodtype_or_type_ref.into(),
            arguments_ref.into(),
            current_clazz.into(),
        ];
        Ok((args, roots))
    }

    fn extract_bootstrap_info(
        current_class_name: &str,
        invokedynamic_index: u16,
    ) -> Result<BootstrapInfo> {
        let klass = CLASSES.get(current_class_name)?;
        let attributes = klass.attributes();
        let bootstrap_method_info = attributes.get_bootstrap_method(
            klass.constant_pool(),
            invokedynamic_index,
        ).ok_or_else(|| {
            Error::new_constant_pool(&format!(
                "Error getting bootstrap method for invokedynamic index {invokedynamic_index} in class {current_class_name}"
            ))
        })?;

        BootstrapInfo::try_from(bootstrap_method_info)
    }
}
