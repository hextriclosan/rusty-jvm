use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::static_init::StaticInit;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::gc;
use crate::vm::helper::{clazz_ref, klass};
use crate::vm::jni::handles;
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::lookup;
use crate::vm::method_area::primitives_helper::PRIMITIVE_TYPE_BY_CODE;
use crate::vm::stack::stack_value::StackValueKind;
use jdescriptor::TypeDescriptor;
use jni_sys::{jclass, jmethodID, jsize, jvalue};
use std::ffi::c_char;
use std::ptr::null_mut;
use std::sync::Arc;
use tracing::warn;

#[macro_export]
macro_rules! from_mutf8_ptr {
    ($ptr:expr) => {{
        use std::ffi::CStr;
        // Convert the raw pointer to a byte slice
        let ptr = $ptr;
        assert!(!ptr.is_null(), "from_mutf8_ptr! received a null pointer");
        cesu8::from_java_cesu8(unsafe { CStr::from_ptr(ptr) }.to_bytes())
    }};
}

pub(super) fn get_instance_method_id_impl(
    clazz: jclass,
    name: *const c_char,
    sig: *const c_char,
) -> jmethodID {
    get_method_id_impl(clazz, name, sig, lookup::lookup_instance_method)
}

pub(super) fn get_static_method_id_impl(
    clazz: jclass,
    name: *const c_char,
    sig: *const c_char,
) -> jmethodID {
    get_method_id_impl(clazz, name, sig, lookup::lookup_static_method)
}

fn get_method_id_impl(
    clazz: jclass,
    name: *const c_char,
    sig: *const c_char,
    lookup_method: fn(&str, &str) -> Result<Option<Arc<JavaMethod>>>,
) -> jmethodID {
    let name_str = from_mutf8_ptr!(name).expect("Failed to convert method name from CESU-8");
    let sig_str = from_mutf8_ptr!(sig).expect("Failed to convert method signature from CESU-8");
    let declaring_klass =
        klass(handles::resolve(clazz)).expect("Failed to get class from reference");
    StaticInit::initialize_java_class(&declaring_klass)
        .expect("Failed to initialize class before getting method ID"); // todo: throw ExceptionInInitializerError here
    let full_signature = format!("{}:{}", name_str, sig_str);

    // Look up the method implementation in the class/interface hierarchy.
    let klass_name = declaring_klass.this_class_name().clone();
    let method_id = lookup_method(&klass_name, &full_signature)
        .unwrap_or_else(|e| panic!("Failed to find implementation of {full_signature}: {e}"))
        .and_then(|method| {
            let found_class_name = method.class_name();
            let found_clazz_ref = clazz_ref(found_class_name).ok()?;
            let found_klass = klass(found_clazz_ref).ok()?;
            let (idx, _) = found_klass.get_method_full(&full_signature)?;
            Some(encode_method_id(found_clazz_ref, idx) as jmethodID)
        });

    match method_id {
        Some(id) => id,
        None => {
            set_pending_no_such_method_error(&full_signature);
            null_mut()
        }
    }
}

pub(super) fn set_pending_no_such_method_error(signature: &str) {
    set_pending_error("java/lang/NoSuchMethodError", signature);
}

pub(super) fn set_pending_no_such_field_error(field_name: &str) {
    set_pending_error("java/lang/NoSuchFieldError", field_name);
}

pub(super) fn set_pending_instantiation_exception(class_name: &str) {
    set_pending_error("java/lang/InstantiationException", class_name);
}

pub(super) fn set_pending_illegal_access_exception(class_name: &str) {
    set_pending_error("java/lang/IllegalAccessException", class_name);
}

pub(super) fn set_pending_no_class_def_found_error(message: &str) {
    set_pending_error("java/lang/NoClassDefFoundError", message);
}

pub(super) fn set_pending_class_format_error(message: &str) {
    set_pending_error("java/lang/ClassFormatError", message);
}

pub(super) fn set_pending_linkage_error(message: &str) {
    set_pending_error("java/lang/LinkageError", message);
}

pub(super) fn set_pending_null_pointer_exception(message: &str) {
    set_pending_error("java/lang/NullPointerException", message);
}

/// For a method called on a null receiver, which HotSpot's `jni_invoke_nonstatic` throws without a
/// message.
pub(super) fn set_pending_null_receiver_exception() {
    set_pending_throwable("java/lang/NullPointerException", None);
}

pub(super) fn set_pending_negative_array_size_exception(len: jsize) {
    set_pending_error("java/lang/NegativeArraySizeException", &len.to_string());
}

pub(super) fn set_pending_array_index_out_of_bounds_exception(index: jsize, len: jsize) {
    set_pending_error(
        "java/lang/ArrayIndexOutOfBoundsException",
        &format!("Index {index} out of bounds for length {len}"),
    );
}

pub(super) fn set_pending_array_store_exception(
    value_class: &str,
    array_class: &str,
    index: jsize,
) {
    // Same message as HotSpot's SetObjectArrayElement: the innermost element type,
    // the index, and then a "[]" for each further dimension
    let dimensions = array_class.bytes().take_while(|&byte| byte == b'[').count();
    let element = &array_class[dimensions..];
    let element = match PRIMITIVE_TYPE_BY_CODE.get(element) {
        Some(primitive) => primitive,
        None => element
            .strip_prefix('L')
            .and_then(|name| name.strip_suffix(';'))
            .unwrap_or(element),
    };
    let message = format!(
        "type mismatch: can not store {} to {}[{index}]{}",
        value_class.replace('/', "."),
        element.replace('/', "."),
        "[]".repeat(dimensions.saturating_sub(1))
    );
    set_pending_error("java/lang/ArrayStoreException", &message);
}

pub(super) fn set_pending_array_region_out_of_bounds_exception(
    start: jsize,
    len: jsize,
    array_len: jsize,
) {
    // Same messages as HotSpot's check_bounds in jni.cpp
    let message = if len < 0 {
        format!("Length {len} is negative")
    } else {
        let end = start as i64 + len as i64;
        format!("Array region {start}..{end} out of bounds for length {array_len}")
    };
    set_pending_error("java/lang/ArrayIndexOutOfBoundsException", &message);
}

pub(crate) fn set_pending_internal_error(message: &str) {
    set_pending_error("java/lang/InternalError", message);
}

/// Leaves a Java exception that `error` carries pending as it is, such as the
/// `ExceptionInInitializerError` of a class that failed to initialize. An allocation the heap
/// had no room for is raised as its `OutOfMemoryError` first. Any other failure, the VM's own,
/// is left pending as an `InternalError` that `context` describes.
pub(super) fn set_pending_from_error(error: &Error, context: &str) {
    let raised = error.out_of_memory_message().map(gc::out_of_memory_error);
    let error = raised.as_ref().unwrap_or(error);
    match error.throwable_ref() {
        Some(throwable_ref) => {
            if let Err(e) = JavaThread::try_set_pending_exception(throwable_ref) {
                warn!("Dropping an exception in {context}: {e}");
            }
        }
        None => set_pending_internal_error(&format!("{context}: {error}")),
    }
}

pub(super) fn set_pending_string_index_out_of_bounds_exception() {
    // HotSpot throws it without a message from GetStringRegion and GetStringUTFRegion
    set_pending_throwable("java/lang/StringIndexOutOfBoundsException", None);
}

fn set_pending_error(exception_class: &str, message: &str) {
    set_pending_throwable(exception_class, Some(message));
}

fn set_pending_throwable(exception_class: &str, message: Option<&str>) {
    let log_message = message.unwrap_or("<no message>");
    // First-wins semantics: if an exception is already pending, preserve it and
    // do nothing, like OpenJDK does. This must never panic — `set_pending_throwable` is reachable from
    // `extern "system"` natives, and unwinding across that FFI boundary would
    // abort the VM and violate JNI semantics (the original pending exception
    // must survive and propagate to Java).
    //
    // We check *before* constructing the throwable so we never run Java code
    // (the exception constructor) while an exception is already pending, which
    // is itself unsafe.
    if let Some(pending_ref) = JavaThread::get_pending_exception() {
        warn!(
            "Dropping {exception_class} ('{log_message}'): an exception (ref={pending_ref}) is already pending"
        );
        return;
    }

    let result = match message {
        Some(message) => StringPoolHelper::get_string(message).and_then(|msg_ref| {
            Executor::invoke_args_constructor(
                exception_class,
                "<init>:(Ljava/lang/String;)V",
                &[StackValueKind::from(msg_ref)],
                None,
            )
        }),
        None => Executor::invoke_default_constructor(exception_class),
    };
    match result {
        Ok(throwable_ref) => match JavaThread::try_set_pending_exception(throwable_ref) {
            Ok(()) => (),
            // Constructing the throwable ran Java code, which may itself have
            // raised (and left pending) an exception in the meantime. Honor
            // first-wins and drop this one rather than panicking across FFI.
            Err(e) => warn!("Dropping {exception_class} ('{log_message}'): {e}"),
        },
        Err(e) => panic!("Failed to construct {exception_class} for '{log_message}': {e}"),
    }
}

#[cfg(not(target_pointer_width = "64"))]
compile_error!("src/vm/jni/utils.rs requires a 64-bit target because jmethodID values are encoded into usize using a 64-bit layout");
/// Encode a (class_ref, method_index) pair into a single `usize` suitable for use as a
/// `jmethodID`.
///
/// Layout (64-bit):
///   bits 63–32: declaring class heap reference (i32, zero-extended to u32)
///   bits 31–0: per-class method index (truncated to u32)
pub(super) fn encode_method_id(class_ref: i32, method_index: usize) -> usize {
    let class_bits = (class_ref as u32 as u64) << 32;
    let index_bits = method_index as u32 as u64; // mask to 32 bits to keep encoding contract
    (class_bits | index_bits) as usize
}

/// Decode the declaring class reference and method index from the encoded jmethodID.
/// Layout (see encode_method_id in utils.rs):
///   bits 63–32: declaring class heap reference (u32)
///   bits 31–0: per-class method index (u32)
/// Use u64 arithmetic to avoid signed arithmetic right-shift ambiguity.
pub(super) fn decode_method_id(method_id: usize) -> (i32, i64) {
    let raw = method_id as u64;
    let declaring_class_ref = (raw >> 32) as u32 as i32;
    let method_index = (raw & 0xFFFF_FFFF) as i64;
    (declaring_class_ref, method_index)
}

/// The method `method_id` names, or `None`, with an `InternalError` pending, when it names none.
pub(super) fn resolve_method_id(method_id: jmethodID) -> Option<Arc<JavaMethod>> {
    let (class_ref, method_index) = decode_method_id(method_id as usize);
    match klass(class_ref).and_then(|class| class.get_method_by_index(method_index)) {
        Ok(method) => Some(method),
        Err(error) => {
            set_pending_internal_error(&format!("Invalid jmethodID: {error}"));
            None
        }
    }
}

pub(super) fn transform_args_to_vec(
    method: &Arc<JavaMethod>,
    args: *const jvalue,
) -> Vec<StackValueKind> {
    let md = method.get_method_descriptor();
    let pt = md.parameter_types();
    let args_count = pt.len();

    if args_count == 0 {
        return vec![];
    }

    if args.is_null() {
        panic!("Null pointer passed as arguments for method that expects {args_count} arguments");
    }

    let args = unsafe { std::slice::from_raw_parts(args, args_count) };
    args.iter()
        .zip(pt.iter())
        .map(|(arg, pt)| resolve_stack_kind_value(*arg, pt))
        .collect::<Vec<_>>()
}

pub(super) fn resolve_stack_kind_value(
    value: jvalue,
    type_descriptor: &TypeDescriptor,
) -> StackValueKind {
    match type_descriptor {
        // read as the byte it is in C, which may hold any nonzero value for true
        TypeDescriptor::Boolean => ((unsafe { value.b } != 0) as i32).into(),
        TypeDescriptor::Byte => (unsafe { value.b } as i32).into(),
        TypeDescriptor::Char => (unsafe { value.c } as i32).into(),
        TypeDescriptor::Short => (unsafe { value.s } as i32).into(),
        TypeDescriptor::Integer => unsafe { value.i }.into(),
        TypeDescriptor::Long => unsafe { value.j }.into(),
        TypeDescriptor::Float => unsafe { value.f }.into(),
        TypeDescriptor::Double => unsafe { value.d }.into(),
        TypeDescriptor::Object(_) | TypeDescriptor::Array(_, _) => {
            handles::resolve(unsafe { value.l }).into()
        }
        TypeDescriptor::Void => panic!("Void type cannot be used as argument"),
    }
}
