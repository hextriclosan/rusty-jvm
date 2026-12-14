use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::heap::heap::HEAP;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::stack::stack_value::StackValueKind;
use jdescriptor::{MethodDescriptor, TypeDescriptor};
use std::sync::Arc;

const VAR_HANDLE: &str = "java/lang/invoke/VarHandle";
const LAZY_INITIALIZING_VAR_HANDLE: &str = "java/lang/invoke/LazyInitializingVarHandle";

/// Backs every signature-polymorphic access mode of `VarHandle`: `get`, `setVolatile`,
/// `compareAndSet`, `getAndAdd` and the rest.
///
/// The class of a direct `VarHandle` implements each mode it supports as a static method named
/// after the mode, which takes the handle and then the arguments of the call, such as
/// `VarHandleLongs.Array.compareAndSet(VarHandle, Object, int, long, long)`. `VarForm` resolves a
/// mode by that name on the class and its superclasses, and so does this. A mode the handle leaves
/// out, as one for a `final` field leaves out every mode that writes, raises
/// `UnsupportedOperationException` with the mode's name, as `VarForm.getMemberName` does. A static
/// field's handle wraps a direct one, which the access runs on; see [`direct_handle`].
///
/// `call_site` is the descriptor the call was compiled with, when the caller has it. The arguments
/// go to the implementation as they are, so they must have its types: what `asType` would adapt
/// for a call site of other types, such as an `int` widened to a `long`, fails the call instead of
/// handing the implementation the wrong slots. A call used as a statement has a call site that
/// returns `void`, and its result is dropped.
pub(crate) fn var_handle_access(
    access_mode: &str,
    call_site: Option<&str>,
    args: &[i32],
) -> Result<Vec<i32>> {
    let (&handle_ref, coordinates_and_values) = args.split_first().ok_or_else(|| {
        Error::new_execution(&format!("VarHandle.{access_mode}: no VarHandle to access"))
    })?;
    let handle_ref = direct_handle(handle_ref)?;
    let handle_class = HEAP.get_instance_name(handle_ref)?;

    let Some(implementation) = find_implementation(&handle_class, access_mode)? else {
        // Every direct handle implements `get`; a class that does not is another kind of handle.
        if find_implementation(&handle_class, "get")?.is_none() {
            return Err(Error::new_execution(&format!(
                "VarHandle.{access_mode}: {handle_class} is not a direct VarHandle, the only kind supported"
            )));
        }
        let message_ref = StringPoolHelper::create_string(access_mode)?;
        let exception_ref = Executor::invoke_args_constructor(
            "java/lang/UnsupportedOperationException",
            "<init>:(Ljava/lang/String;)V",
            &[message_ref.into()],
            None,
        )?;
        return Err(Error::uncaught_exception(exception_ref));
    };

    let call_site = call_site
        .map(|descriptor| {
            let parsed = descriptor.parse::<MethodDescriptor>()?;
            check_call_site(access_mode, descriptor, &parsed, &implementation)?;
            Ok::<_, Error>(parsed)
        })
        .transpose()?;

    let args = std::iter::once(handle_ref)
        .chain(coordinates_and_values.iter().copied())
        .map(StackValueKind::from)
        .collect::<Vec<_>>();
    let result = Executor::invoke_static_method(
        implementation.class_name(),
        implementation.name_signature(),
        &args,
    )?;

    match call_site {
        Some(call_site) if *call_site.return_type() == TypeDescriptor::Void => Ok(vec![]),
        _ => Ok(result),
    }
}

/// The handle an access runs on: `handle_ref` itself, or the direct handle a
/// `LazyInitializingVarHandle` wraps. That is the handle of a static field, and the wrapper is there
/// so that the field's first access initializes its class (JLS §12.4.1), which getting the wrapped
/// handle through its `target()` does.
fn direct_handle(handle_ref: i32) -> Result<i32> {
    if HEAP.get_instance_name(handle_ref)? != LAZY_INITIALIZING_VAR_HANDLE {
        return Ok(handle_ref);
    }
    let target = Executor::invoke_non_static_method(
        LAZY_INITIALIZING_VAR_HANDLE,
        "target:()Ljava/lang/invoke/VarHandle;",
        handle_ref,
        &[],
    )?;
    target
        .first()
        .copied()
        .ok_or_else(|| Error::new_execution("LazyInitializingVarHandle.target() returned nothing"))
}

/// The static method implementing `access_mode` for handles of `handle_class`, declared by it or
/// by a superclass below `VarHandle` itself, whose methods of the same name are the polymorphic
/// ones being implemented.
fn find_implementation(handle_class: &str, access_mode: &str) -> Result<Option<Arc<JavaMethod>>> {
    let mut class_name = Some(handle_class.to_string());
    while let Some(name) = class_name.filter(|name| name != VAR_HANDLE) {
        let java_class = CLASSES.get(&name)?;
        let found = java_class
            .get_methods()
            .map(|(_, method)| method)
            .find(|method| method.is_static() && method.name() == access_mode);
        if let Some(method) = found {
            return Ok(Some(Arc::clone(method)));
        }
        class_name = java_class.parent().clone();
    }
    Ok(None)
}

/// Fails unless the call site passes what `implementation` takes after the handle, and expects
/// what it returns or nothing, each value in the same kind of slots.
fn check_call_site(
    access_mode: &str,
    descriptor: &str,
    call_site: &MethodDescriptor,
    implementation: &JavaMethod,
) -> Result<()> {
    let taken = implementation.get_method_descriptor();
    let parameters_match =
        taken
            .parameter_types()
            .split_first()
            .is_some_and(|(_handle, taken)| {
                taken.len() == call_site.parameter_types().len()
                    && taken
                        .iter()
                        .zip(call_site.parameter_types())
                        .all(|(taken, passed)| slot_kind(taken) == slot_kind(passed))
            });
    let return_matches = *call_site.return_type() == TypeDescriptor::Void
        || slot_kind(call_site.return_type()) == slot_kind(taken.return_type());

    if parameters_match && return_matches {
        Ok(())
    } else {
        Err(Error::new_execution(&format!(
            "VarHandle.{access_mode}{descriptor}: {}.{} takes other types, and adapting to them is not supported",
            implementation.class_name(),
            implementation.name_signature()
        )))
    }
}

/// How a value of `type_descriptor` is held in slots: an `int` for every integral type up to `int`,
/// a `long`, a `float`, a `double`, a reference, or nothing for `void`.
fn slot_kind(type_descriptor: &TypeDescriptor) -> char {
    match type_descriptor {
        TypeDescriptor::Boolean
        | TypeDescriptor::Byte
        | TypeDescriptor::Char
        | TypeDescriptor::Short
        | TypeDescriptor::Integer => 'I',
        TypeDescriptor::Long => 'J',
        TypeDescriptor::Float => 'F',
        TypeDescriptor::Double => 'D',
        TypeDescriptor::Object(_) | TypeDescriptor::Array(_, _) => 'L',
        TypeDescriptor::Void => 'V',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_hold_integral_types_up_to_int_as_an_int() {
        for type_descriptor in [
            TypeDescriptor::Boolean,
            TypeDescriptor::Byte,
            TypeDescriptor::Char,
            TypeDescriptor::Short,
            TypeDescriptor::Integer,
        ] {
            assert_eq!(slot_kind(&type_descriptor), 'I');
        }
    }

    #[test]
    fn should_hold_every_reference_alike() {
        assert_eq!(
            slot_kind(&TypeDescriptor::Object("java/lang/Object".to_string())),
            'L'
        );
        assert_eq!(
            slot_kind(&TypeDescriptor::Array(Box::new(TypeDescriptor::Long), 1)),
            'L'
        );
    }

    #[test]
    fn should_tell_apart_the_wide_and_floating_types() {
        assert_eq!(slot_kind(&TypeDescriptor::Long), 'J');
        assert_eq!(slot_kind(&TypeDescriptor::Float), 'F');
        assert_eq!(slot_kind(&TypeDescriptor::Double), 'D');
        assert_eq!(slot_kind(&TypeDescriptor::Void), 'V');
    }
}
