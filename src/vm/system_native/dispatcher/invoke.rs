use crate::vm::error::{Error, Result};
use crate::vm::exception::pending_helpers::{
    set_pending_unsatisfied_link_error, set_pending_unsatisfied_link_error_without_message,
};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::jni::handles;
use crate::vm::jni::jni_env::get_jni_env;
use crate::vm::jni::local_frames::NativeFrame;
use crate::vm::jni::native_registration_impl::external_signature;
use crate::vm::jni::native_registration_impl::RegisteredNative;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::safepoint;
use crate::vm::system_native::dispatcher::args::{fill_args, ArgStorage};
use crate::vm::system_native::dispatcher::utils::get_symbol_address;
use jdescriptor::TypeDescriptor;
use jni_sys::jobject;
use libffi::high::CodePtr;
use libffi::middle::{Arg, Cif};
use std::ffi::c_void;

/// What a native method returned, as the VM holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Returned {
    /// Nothing: the method is `void`, or it left an exception pending.
    Nothing,
    /// One chunk: an `int`, the bits of a `float`, a reference, or anything smaller.
    Narrow(i32),
    /// The two chunks of a `long`, or the bits of a `double`.
    Wide(i64),
}

impl Returned {
    /// The value in chunks of 32 bits, the upper one first, and how many of the two it takes.
    pub(crate) fn chunks(&self) -> ([i32; 2], usize) {
        match *self {
            Returned::Nothing => ([0, 0], 0),
            Returned::Narrow(chunk) => ([chunk, 0], 1),
            Returned::Wide(chunks) => ([(chunks >> 32) as i32, chunks as i32], 2),
        }
    }
}

/// How many arguments a native method has at most to have them built on the stack of the VM.
const FEW_ARGUMENTS: usize = 8;

/// Room for `count` values, each `filler` at first: on the stack for the few arguments a native
/// method usually takes, and on the heap for more.
struct Room<T, const FEW: usize> {
    few: [T; FEW],
    many: Vec<T>,
    count: usize,
}

impl<T: Clone, const FEW: usize> Room<T, FEW> {
    fn new(count: usize, filler: T) -> Self {
        let many = if count > FEW {
            vec![filler.clone(); count]
        } else {
            Vec::new()
        };
        Self {
            few: std::array::from_fn(|_| filler.clone()),
            many,
            count,
        }
    }

    fn values(&mut self) -> &mut [T] {
        if self.count > FEW {
            &mut self.many
        } else {
            &mut self.few[..self.count]
        }
    }
}

/// Calls the native method `java_method` with `args`, the receiver first for an instance method.
///
/// What the calls of a method have in common is kept with the method ([`NativeCall`]): the
/// function, how it is called, and the class a static method is handed. A call looks at what
/// `RegisterNatives` bound to the method, which may change between two calls, and goes by what
/// is kept for the rest.
///
/// [`NativeCall`]: crate::vm::system_native::dispatcher::native_call::NativeCall
pub(crate) fn invoke(java_method: &JavaMethod, args: &[i32]) -> Result<Returned> {
    let native = java_method.native_call();
    let is_static = java_method.is_static();
    // like HotSpot, a binding of RegisterNatives takes precedence
    let (symbol_address, is_builtin) = match native.registered() {
        Some(RegisteredNative::Function(address)) => (address, false),
        Some(RegisteredNative::Unlinked) => {
            set_pending_unsatisfied_link_error_without_message()?;
            return Ok(Returned::Nothing);
        }
        None => match native.builtin() {
            Some(address) => (address, true),
            None => match library_function(java_method)? {
                Some(address) => (address, false),
                // no library has a function for the method: the call throws, as it does on
                // the reference JVM, and the program can catch that
                None => {
                    let descriptor = java_method.get_method_descriptor().to_string();
                    let (class_name, name) = (java_method.class_name(), java_method.name());
                    let message = not_linked(class_name, name, &descriptor);
                    set_pending_unsatisfied_link_error(&message)?;
                    return Ok(Returned::Nothing);
                }
            },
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
    let clazz_handle = match is_static {
        true => Some(to_reference(native.clazz(java_method.class_name())?)),
        false => None,
    };

    // The arguments as libffi takes them, each in a place of its own that the call points to:
    // the environment, the class of a static method, and then those of the method, its receiver
    // first.
    let method_descriptor = java_method.get_method_descriptor();
    let parameter_types = method_descriptor.parameter_types();
    let mut storage: Room<ArgStorage, FEW_ARGUMENTS> = Room::new(
        parameter_types.len() + usize::from(!is_static),
        ArgStorage::I32(0),
    );
    let storage = storage.values();
    fill_args(storage, args, parameter_types, is_static, to_reference);

    let mut ffi_args: Room<Arg, { FEW_ARGUMENTS + 2 }> =
        Room::new(1 + usize::from(is_static) + storage.len(), Arg::new(&env));
    let ffi_args = ffi_args.values();
    let of_the_method = match &clazz_handle {
        Some(clazz_handle) => {
            ffi_args[1] = Arg::new(clazz_handle);
            2
        }
        None => 1,
    };
    for (ffi_arg, stored) in ffi_args[of_the_method..].iter_mut().zip(storage.iter()) {
        *ffi_arg = stored.as_arg();
    }

    let code_ptr = CodePtr(fun_ptr);

    let safe_cif = native.cif(method_descriptor)?;
    call_native(
        &safe_cif.0,
        code_ptr,
        ffi_args,
        method_descriptor.return_type(),
        is_builtin,
    )
}

/// The function a loaded library has for the native method `java_method`: looked for the first
/// time, and each time after until it is found, as the library may be loaded meanwhile.
///
/// Looking runs Java, so it is done before what is kept with the method is touched: a thread
/// that waited there meanwhile could not be stopped for a garbage collection.
///
/// `None` if no library that is loaded has a function for the method.
fn library_function(java_method: &JavaMethod) -> Result<Option<i64>> {
    let native = java_method.native_call();
    if let Some(address) = native.library() {
        return Ok(Some(address));
    }
    let class_name = java_method.class_name();
    let method_name = java_method.name();
    let descriptor = java_method.get_method_descriptor().to_string();
    let (short_name, long_name) =
        jniname::c_name(class_name, method_name, &descriptor).map_err(|_| {
            Error::new_native(&format!(
                "Failed to convert {class_name}:{method_name}:{descriptor} to C name"
            ))
        })?;
    let address = resolve_library_symbol(native.clazz(class_name)?, &short_name, &long_name)?;
    Ok(address.map(|address| native.keep_library(address)))
}

/// What an `UnsatisfiedLinkError` tells of a native method that no library has a function
/// for, the method `name` of the class `class_name` with the descriptor `descriptor`: the
/// method as Java source has it, in quotes, as the reference JVM tells it.
/// `'void java.lang.ProcessImpl.init()'`.
fn not_linked(class_name: &str, name: &str, descriptor: &str) -> String {
    let (parameters, return_type) = external_signature(descriptor);
    format!(
        "'{return_type} {}.{name}({})'",
        class_name.replace('/', "."),
        parameters.join(", ")
    )
}

/// Resolves the address of a native symbol exported by a loaded native library,
/// trying the overloaded (long) name first and then the simple (short) name. `None` if no
/// library has either.
fn resolve_library_symbol(
    clazz_ref: i32,
    short_name: &str,
    long_name: &str,
) -> Result<Option<i64>> {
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
        Some(address) => Ok(Some(address)),
        None => get_symbol_address(short_name, native_libraries_ref),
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
) -> Result<Returned> {
    // A native of the VM's own is VM code, and runs as such. Any other is none of the VM's
    // business for as long as it runs: it may block, or take its time, and the thread is safe
    // meanwhile, with what the call was given on file. It is running again by the time the
    // result is read.
    let in_native = !is_builtin;
    unsafe {
        match ret {
            TypeDescriptor::Array(_, _) | TypeDescriptor::Object(_) if !is_builtin => {
                let result: jobject = call(cif, code_ptr, args, in_native);
                Ok(Returned::Narrow(handles::resolve(result)))
            }
            TypeDescriptor::Byte
            | TypeDescriptor::Char
            | TypeDescriptor::Integer
            | TypeDescriptor::Short
            | TypeDescriptor::Boolean
            | TypeDescriptor::Array(_, _)
            | TypeDescriptor::Object(_) => {
                let result: i32 = call(cif, code_ptr, args, in_native); // look like cif correctly truncates result to the corresponding return type, so no need to cast
                Ok(Returned::Narrow(result))
            }
            TypeDescriptor::Float => {
                let result: f32 = call(cif, code_ptr, args, in_native);
                Ok(Returned::Narrow(result.to_bits() as i32))
            }
            TypeDescriptor::Long => {
                let result: i64 = call(cif, code_ptr, args, in_native);
                Ok(Returned::Wide(result))
            }
            TypeDescriptor::Double => {
                let result: f64 = call(cif, code_ptr, args, in_native);
                Ok(Returned::Wide(result.to_bits() as i64))
            }
            TypeDescriptor::Void => {
                call::<()>(cif, code_ptr, args, in_native);
                Ok(Returned::Nothing)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::helper::i64_to_vec;

    /// What a native method returned goes on in the chunks the rest of the VM hands values
    /// about in: the upper one first.
    #[test]
    fn should_give_what_was_returned_in_chunks() {
        assert_eq!(Returned::Nothing.chunks().1, 0);
        for value in [0, 1, -1, i32::MIN, i32::MAX] {
            let (chunks, taken) = Returned::Narrow(value).chunks();
            assert_eq!(&chunks[..taken], &[value]);
        }
        for value in [0, 1, -1, i64::MIN, i64::MAX, 0x1_0000_0005, -5_000_000_000] {
            let (chunks, taken) = Returned::Wide(value).chunks();
            assert_eq!(&chunks[..taken], &i64_to_vec(value)[..]);
        }
    }

    #[test]
    fn should_tell_a_native_method_with_no_function_as_java_source_has_it() {
        assert_eq!(
            not_linked("java/lang/ProcessImpl", "init", "()V"),
            "'void java.lang.ProcessImpl.init()'"
        );
        // each parameter by its type, arrays with their brackets, and the type that is returned
        assert_eq!(
            not_linked("Counter", "count", "(J[Ljava/lang/String;[[IZ)[D"),
            "'double[] Counter.count(long, java.lang.String[], int[][], boolean)'"
        );
        assert_eq!(
            not_linked("a/b/C$D", "of", "(Ljava/lang/Object;)La/b/C$D;"),
            "'a.b.C$D a.b.C$D.of(java.lang.Object)'"
        );
    }

    #[test]
    fn should_have_room_for_any_number_of_arguments() {
        for count in [0, 1, 3, 4, 5, 255] {
            let mut room: Room<i32, 4> = Room::new(count, 7);
            assert_eq!(room.values(), &vec![7; count][..], "{count} values");
            for (place, value) in room.values().iter_mut().enumerate() {
                *value = place as i32;
            }
            let expected: Vec<i32> = (0..count as i32).collect();
            assert_eq!(room.values(), &expected[..], "{count} values");
            // the few are where the room is, and only the many on the heap
            assert_eq!(room.many.is_empty(), count <= 4, "{count} values");
        }
    }
}
