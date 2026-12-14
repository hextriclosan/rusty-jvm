use crate::vm::error::{Error, Result};
use crate::vm::system_native::method_handle_natives::var_handle::var_handle_access;
use crate::vm::system_native::method_handle_natives::wrappers::{
    method_handle_invoke_basic_wrp, method_handle_invoke_exact_wrp, method_handle_invoke_wrp,
};

/// Runs the signature-polymorphic `class_name.method_name` on `args`, the receiver first.
/// `call_site_descriptor` is the descriptor the call was compiled with, when the caller has it.
pub(crate) fn invoke_polymorphic(
    class_name: &str,
    method_name: &str,
    call_site_descriptor: Option<&str>,
    args: &[i32],
) -> Result<Vec<i32>> {
    match (class_name, method_name) {
        ("java/lang/invoke/MethodHandle", "invokeExact") => method_handle_invoke_exact_wrp(args),
        ("java/lang/invoke/MethodHandle", "invokeBasic") => method_handle_invoke_basic_wrp(args),
        ("java/lang/invoke/MethodHandle", "invoke") => method_handle_invoke_wrp(args),
        // Every polymorphic method of `VarHandle` is one of its access modes.
        ("java/lang/invoke/VarHandle", access_mode) => {
            var_handle_access(access_mode, call_site_descriptor, args)
        }
        _ => Err(Error::new_native(&format!(
            "Unknown polymorphic-signature native method: {class_name}:{method_name}"
        ))),
    }
}
