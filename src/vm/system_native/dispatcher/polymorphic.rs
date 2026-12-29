use crate::vm::error::{Error, Result};
use crate::vm::method_area::method_refs::MethodRef;
use crate::vm::system_native::method_handle_natives::var_handle::var_handle_access;
use crate::vm::system_native::method_handle_natives::wrappers::{
    method_handle_invoke_basic_wrp, method_handle_invoke_exact_wrp, method_handle_invoke_wrp,
};

/// Runs the signature-polymorphic `class_name.method_name` on `args`, the receiver first.
/// `call_site` is the constant the call was compiled with, when the caller has it: it keeps
/// the types of the call.
pub(crate) fn invoke_polymorphic(
    class_name: &str,
    method_name: &str,
    call_site: Option<&MethodRef>,
    args: &[i32],
) -> Result<Vec<i32>> {
    match (class_name, method_name) {
        ("java/lang/invoke/MethodHandle", "invokeExact") => {
            method_handle_invoke_exact_wrp(call_site, args)
        }
        ("java/lang/invoke/MethodHandle", "invokeBasic") => method_handle_invoke_basic_wrp(args),
        ("java/lang/invoke/MethodHandle", "invoke") => method_handle_invoke_wrp(call_site, args),
        // Every polymorphic method of `VarHandle` is one of its access modes.
        ("java/lang/invoke/VarHandle", access_mode) => {
            let types_of_the_call = call_site.map(MethodRef::types_of_the_call).transpose()?;
            var_handle_access(access_mode, types_of_the_call, args)
        }
        _ => Err(Error::new_native(&format!(
            "Unknown polymorphic-signature native method: {class_name}:{method_name}"
        ))),
    }
}
