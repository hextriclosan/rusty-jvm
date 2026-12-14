use crate::vm::error::Result;
use crate::vm::system_native::method_handle_natives::invocation::invoke_exact;

pub(crate) fn method_handle_invoke_exact_wrp(args: &[i32]) -> Result<Vec<i32>> {
    let handle_ref = args[0];
    let method_args = &args[1..];
    invoke_exact(handle_ref, method_args)?;
    Ok(vec![])
}

pub(crate) fn method_handle_invoke_basic_wrp(args: &[i32]) -> Result<Vec<i32>> {
    method_handle_invoke_exact_wrp(args) // TODO: implement real invokeBasic
}

pub(crate) fn method_handle_invoke_wrp(args: &[i32]) -> Result<Vec<i32>> {
    // The invoke method should handle type conversions and argument adaptations that invokeExact does not perform,
    // making this a temporary placeholder that could cause incorrect behavior.
    // TODO: implement real invoke
    method_handle_invoke_exact_wrp(args)
}
