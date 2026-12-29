use crate::vm::error::Result;
use crate::vm::method_area::method_refs::MethodRef;
use crate::vm::system_native::method_handle_natives::invocation::{
    invoke_exact, invoke_exactly, invoke_generic,
};

/// `MethodHandle.invokeExact`, called from the place in the code that `call_site` is the
/// constant of. A caller that has no constant has no types to compare with those of the
/// handle, and calls the handle as it is.
pub(crate) fn method_handle_invoke_exact_wrp(
    call_site: Option<&MethodRef>,
    args: &[i32],
) -> Result<Vec<i32>> {
    let handle_ref = args[0];
    let method_args = &args[1..];
    match call_site {
        Some(call_site) => invoke_exactly(handle_ref, call_site, method_args)?,
        None => invoke_exact(handle_ref, method_args)?,
    }
    Ok(vec![])
}

/// `MethodHandle.invokeBasic`, which the Java code of the JDK calls a handle by where it has
/// seen to the types itself: nothing is compared.
pub(crate) fn method_handle_invoke_basic_wrp(args: &[i32]) -> Result<Vec<i32>> {
    let handle_ref = args[0];
    let method_args = &args[1..];
    invoke_exact(handle_ref, method_args)?;
    Ok(vec![])
}

/// `MethodHandle.invoke`, called from the place in the code that `call_site` is the constant
/// of. A caller that has no constant has no types to convert the call by, and calls the
/// handle as it is.
pub(crate) fn method_handle_invoke_wrp(
    call_site: Option<&MethodRef>,
    args: &[i32],
) -> Result<Vec<i32>> {
    let handle_ref = args[0];
    let method_args = &args[1..];
    match call_site {
        Some(call_site) => invoke_generic(handle_ref, call_site, method_args)?,
        None => invoke_exact(handle_ref, method_args)?,
    }
    Ok(vec![])
}
