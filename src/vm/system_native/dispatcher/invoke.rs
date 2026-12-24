use crate::vm::error::{Error, Result};
use crate::vm::exception::pending_helpers::set_pending_unsatisfied_link_error_without_message;
use crate::vm::execution_engine::executor::Executor;
use crate::vm::helper::clazz_ref;
use crate::vm::jni::handles;
use crate::vm::jni::jni_env::get_jni_env;
use crate::vm::jni::local_frames::NativeFrame;
use crate::vm::jni::native_registration_impl::{registered_native, RegisteredNative};
use crate::vm::safepoint;
use crate::vm::stack::stack_value::StackValue;
use crate::vm::system_native::dispatcher::args::build_args;
use crate::vm::system_native::dispatcher::builtin_natives::find_builtin_native;
use crate::vm::system_native::dispatcher::cif_cache::get_cif;
use crate::vm::system_native::dispatcher::utils::get_symbol_address;
use jdescriptor::{MethodDescriptor, TypeDescriptor};
use jni_sys::jobject;
use libffi::high::CodePtr;
use libffi::middle::{Arg, Cif};
use std::ffi::c_void;

pub(crate) fn invoke(method_signature: &str, args: &[i32], is_static: bool) -> Result<Vec<i32>> {
    let split: Vec<_> = method_signature.split(":").collect();
    if split.len() != 3 {
        return Err(Error::new_native(&format!(
            "Dynamic JNI dispatch requires full method descriptor (expected class:method:descriptor, got: {method_signature})"
        )));
    }
    let class_name = split[0];
    let method_name = split[1];
    let descriptor = split[2];

    let (short_name, long_name) =
        jniname::c_name(class_name, method_name, descriptor).map_err(|_| {
            Error::new_native(&format!("Failed to convert {method_signature} to C name"))
        })?;
    let clazz_ref = clazz_ref(class_name)?;
    let name_signature = format!("{method_name}:{descriptor}");
    // like HotSpot, a binding of RegisterNatives takes precedence
    let (symbol_address, is_builtin) = match registered_native(class_name, &name_signature) {
        Some(RegisteredNative::Function(address)) => (address, false),
        Some(RegisteredNative::Unlinked) => {
            set_pending_unsatisfied_link_error_without_message()?;
            return Ok(vec![]);
        }
        None => match find_builtin_native(method_signature) {
            Some(address) => (address, true),
            None => (
                resolve_library_symbol(clazz_ref, &short_name, &long_name)?,
                false,
            ),
        },
    };

    let fun_ptr: *mut c_void =
        std::ptr::with_exposed_provenance_mut::<c_void>(symbol_address as usize);

    // A native of the VM's own is written against the heap, and takes its references as they are
    // there: the frame of the call holds them for as long as it runs. Any other is native code
    // proper, which gets local references, in a frame that lasts until it returns.
    let _native_frame = (!is_builtin).then(NativeFrame::enter);
    let to_reference = |reference: i32| -> *mut c_void {
        if is_builtin {
            reference as usize as *mut c_void
        } else {
            handles::new_local(reference).cast()
        }
    };

    let env = get_jni_env();
    let mut ffi_args = vec![Arg::new(&env)];
    let clazz_handle = is_static.then(|| to_reference(clazz_ref));
    if let Some(clazz_handle) = &clazz_handle {
        ffi_args.push(Arg::new(clazz_handle));
    }

    let method_descriptor: MethodDescriptor = descriptor.parse()?;
    let storage = build_args(
        args,
        method_descriptor.parameter_types(),
        is_static,
        to_reference,
    );
    let ffi_args_from_descriptor = storage.iter().map(|s| s.as_arg()).collect::<Vec<_>>();
    ffi_args.extend(ffi_args_from_descriptor);

    let code_ptr = CodePtr(fun_ptr);

    let safe_cif = get_cif(&method_descriptor)?;
    call_native(
        &safe_cif.0,
        code_ptr,
        &ffi_args,
        method_descriptor.return_type(),
        is_builtin,
    )
}

/// Resolves the address of a native symbol exported by a loaded native library,
/// trying the overloaded (long) name first and then the simple (short) name.
fn resolve_library_symbol(clazz_ref: i32, short_name: &str, long_name: &str) -> Result<i64> {
    let class_loader_ref = Executor::invoke_non_static_method(
        "java/lang/Class",
        "getClassLoader:()Ljava/lang/ClassLoader;",
        clazz_ref,
        &[],
    )?[0];
    let native_libraries_ref = Executor::invoke_static_method(
        "java/lang/ClassLoader",
        "nativeLibrariesFor:(Ljava/lang/ClassLoader;)Ljdk/internal/loader/NativeLibraries;",
        &[class_loader_ref.into()],
    )?[0];

    match get_symbol_address(long_name, native_libraries_ref)? {
        Some(v) => Ok(v),
        None => get_symbol_address(short_name, native_libraries_ref)?.ok_or_else(|| {
            Error::new_native(&format!(
                "Failed to find symbol for both short and long names: {short_name}, {long_name}"
            ))
        }),
    }
}

/// Calls the native at `code_ptr` and returns its result as the VM holds it. One that is not
/// `is_builtin` returns an object as a reference to it, of any kind, which is resolved here,
/// while the frame the reference may be local to is still there.
fn call_native(
    cif: &Cif,
    code_ptr: CodePtr,
    args: &[Arg],
    ret: &TypeDescriptor,
    is_builtin: bool,
) -> Result<Vec<i32>> {
    // A native of the VM's own is VM code, and runs as such. Any other is none of the VM's
    // business for as long as it runs: it may block, or take its time, and the thread is safe
    // meanwhile, with what the call was given on file. It is running again by the time the
    // result is read.
    let in_native = !is_builtin;
    unsafe {
        match ret {
            TypeDescriptor::Array(_, _) | TypeDescriptor::Object(_) if !is_builtin => {
                let result: jobject = call(cif, code_ptr, args, in_native);
                Ok(handles::resolve(result).to_vec())
            }
            TypeDescriptor::Byte
            | TypeDescriptor::Char
            | TypeDescriptor::Integer
            | TypeDescriptor::Short
            | TypeDescriptor::Boolean
            | TypeDescriptor::Array(_, _)
            | TypeDescriptor::Object(_) => {
                let result: i32 = call(cif, code_ptr, args, in_native); // look like cif correctly truncates result to the corresponding return type, so no need to cast
                Ok(result.to_vec())
            }
            TypeDescriptor::Float => {
                let result: f32 = call(cif, code_ptr, args, in_native);
                Ok(result.to_vec())
            }
            TypeDescriptor::Long => {
                let result: i64 = call(cif, code_ptr, args, in_native);
                Ok(result.to_vec())
            }
            TypeDescriptor::Double => {
                let result: f64 = call(cif, code_ptr, args, in_native);
                Ok(result.to_vec())
            }
            TypeDescriptor::Void => {
                call::<()>(cif, code_ptr, args, in_native);
                Ok(vec![])
            }
        }
    }
}

/// Calls the function at `code_ptr` with `args`, with the thread safe for as long as the call
/// takes if `in_native` says that the function is native code that is none of the VM's own.
///
/// # Safety
///
/// As for [`Cif::call`]: the function is of the signature `cif` describes, and returns an `R`.
unsafe fn call<R>(cif: &Cif, code_ptr: CodePtr, args: &[Arg], in_native: bool) -> R {
    if in_native {
        safepoint::in_native(|| unsafe { cif.call(code_ptr, args) })
    } else {
        unsafe { cif.call(code_ptr, args) }
    }
}
