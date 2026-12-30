//! `set_pending_*` exception helpers for the FFI/dispatcher native path.
//!
//! Unlike [`crate::vm::exception::helpers`], which construct an exception **and**
//! immediately unwind the Rust-side [`StackFrames`](crate::vm::stack::stack_frame::StackFrames),
//! these helpers only *construct* the throwable and record it as the current
//! thread's **pending** exception (the JNI convention). The actual stack unwinding
//! is performed later by the invoker, which owns the `StackFrames` and checks
//! [`JavaThread::take_pending_exception`] after every native call.
//!
//! This lets built-in natives implemented as `extern "system"` functions (which
//! cannot receive `&mut StackFrames` across the libffi boundary) raise precise
//! Java exceptions without threading the call stack into the FFI layer.

use crate::vm::error::Result;
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::method_area::known_field::KnownField;
use crate::vm::stack::stack_value::StackValueKind;
use tracing::warn;

/// Sets a pending `NullPointerException` (no message), mirroring
/// `throw_null_pointer_exception`.
pub(crate) fn set_pending_null_pointer_exception() -> Result<()> {
    set_pending_exception("java/lang/NullPointerException", "<init>:()V", &[])
}

pub(crate) fn set_pending_null_pointer_exception_with_message(message: &str) -> Result<()> {
    set_pending_exception_with_message("java/lang/NullPointerException", message)
}

/// Sets a pending `NullPointerException` with no message at all, for code of the VM that
/// stands for Java code of the JDK and has no frame of its own: a call through a method
/// handle, an access through a var handle.
///
/// The newest frame of such an exception is that of the caller, at the instruction that
/// called the handle. For an exception with no message the JDK asks the VM what was null at
/// that instruction (JEP 358), and the answer would be about the handle, which was there. On
/// the reference JVM the exception is made by Java code of the JDK, and has no such message.
/// So the exception is told that its message was looked for, and that there is none.
pub(crate) fn set_pending_null_pointer_exception_of_no_instruction() -> Result<()> {
    if let Some(pending_ref) = JavaThread::get_pending_exception() {
        warn!(
            "Dropping a NullPointerException: an exception (ref={pending_ref}) is already pending"
        );
        return Ok(());
    }

    let throwable_ref =
        Executor::invoke_args_constructor(NULL_POINTER_EXCEPTION, "<init>:()V", &[], None)?;
    EXTENDED_MESSAGE_STATE.set_int(throwable_ref, MESSAGE_LOOKED_FOR)?;

    if let Err(e) = JavaThread::try_set_pending_exception(throwable_ref) {
        warn!("Dropping a NullPointerException: {e}");
    }
    Ok(())
}

const NULL_POINTER_EXCEPTION: &str = "java/lang/NullPointerException";
/// Where a `NullPointerException` keeps how far the look for its message came.
static EXTENDED_MESSAGE_STATE: KnownField =
    KnownField::new(NULL_POINTER_EXCEPTION, "extendedMessageState");
/// The state of a `NullPointerException` whose message was looked for: what is in its
/// `extendedMessage` then is its message, and null is none.
const MESSAGE_LOOKED_FOR: i32 = 2;

/// Sets a pending `InternalError` (no message).
pub(crate) fn set_pending_internal_error() -> Result<()> {
    set_pending_exception("java/lang/InternalError", "<init>:()V", &[])
}

/// Sets a pending `InternalError` with the given message.
pub(crate) fn set_pending_internal_error_with_message(message: &str) -> Result<()> {
    set_pending_exception_with_message("java/lang/InternalError", message)
}

/// Sets a pending `ArrayStoreException` with the given message.
pub(crate) fn set_pending_array_store_exception(message: &str) -> Result<()> {
    set_pending_exception_with_message("java/lang/ArrayStoreException", message)
}

/// Sets a pending `NegativeArraySizeException` that says `length`, as HotSpot's does.
pub(crate) fn set_pending_negative_array_size_exception(length: i32) -> Result<()> {
    set_pending_exception_with_message("java/lang/NegativeArraySizeException", &length.to_string())
}

/// Sets a pending `ArrayIndexOutOfBoundsException` with the given message.
pub(crate) fn set_pending_array_index_out_of_bounds_exception(message: &str) -> Result<()> {
    set_pending_exception_with_message("java/lang/ArrayIndexOutOfBoundsException", message)
}

/// Sets a pending `ClassCastException` with the given message.
pub(crate) fn set_pending_class_cast_exception(message: &str) -> Result<()> {
    set_pending_exception_with_message("java/lang/ClassCastException", message)
}

/// Sets a pending `java.lang.invoke.WrongMethodTypeException` with the given message.
pub(crate) fn set_pending_wrong_method_type_exception(message: &str) -> Result<()> {
    set_pending_exception_with_message("java/lang/invoke/WrongMethodTypeException", message)
}

/// Sets a pending `NoSuchFieldError` with the given message.
pub(crate) fn set_pending_no_such_field_error(message: &str) -> Result<()> {
    set_pending_exception_with_message("java/lang/NoSuchFieldError", message)
}

/// Sets a pending `ClassNotFoundException` with the given message.
pub(crate) fn set_pending_class_not_found_exception(message: &str) -> Result<()> {
    set_pending_exception_with_message("java/lang/ClassNotFoundException", message)
}

/// Sets a pending `FileNotFoundException` with the given file path and message.
pub(crate) fn set_pending_file_not_found_exception(path_ref: i32, message: &str) -> Result<()> {
    let reason_ref = StringPoolHelper::get_string(message)?;
    let args = vec![path_ref.into(), StackValueKind::from(reason_ref)];
    set_pending_exception(
        "java/io/FileNotFoundException",
        "<init>:(Ljava/lang/String;Ljava/lang/String;)V",
        &args,
    )
}

/// Sets a pending `IOException` with the given message.
pub(crate) fn set_pending_io_exception(message: &str) -> Result<()> {
    set_pending_exception_with_message("java/io/IOException", message)
}

/// Sets a pending `SyncFailedException` with the given message.
pub(crate) fn set_pending_sync_failed_exception(message: &str) -> Result<()> {
    set_pending_exception_with_message("java/io/SyncFailedException", message)
}

/// Sets a pending `UnknownHostException` with the given message.
pub(crate) fn set_pending_unknown_host_exception(message: &str) -> Result<()> {
    set_pending_exception_with_message("java/net/UnknownHostException", message)
}

/// Sets a pending `SocketException` with the given message.
pub(crate) fn set_pending_socket_exception(message: &str) -> Result<()> {
    set_pending_exception_with_message("java/net/SocketException", message)
}

/// Sets a pending `IllegalArgumentException` with the given message.
pub(crate) fn set_pending_illegal_argument_exception(message: &str) -> Result<()> {
    set_pending_exception_with_message("java/lang/IllegalArgumentException", message)
}

/// Sets a pending `IllegalArgumentException` (no message).
pub(crate) fn set_pending_illegal_argument_exception_without_message() -> Result<()> {
    set_pending_exception("java/lang/IllegalArgumentException", "<init>:()V", &[])
}

/// Sets a pending `UnsatisfiedLinkError` (no message).
pub(crate) fn set_pending_unsatisfied_link_error_without_message() -> Result<()> {
    set_pending_exception("java/lang/UnsatisfiedLinkError", "<init>:()V", &[])
}

/// Sets a pending `UnsatisfiedLinkError` with the given message.
pub(crate) fn set_pending_unsatisfied_link_error(message: &str) -> Result<()> {
    set_pending_exception_with_message("java/lang/UnsatisfiedLinkError", message)
}

/// Sets a pending `IllegalMonitorStateException` — raised when `wait`/`notify`/`notifyAll` (or
/// `monitorexit`) is attempted by a thread that does not own the object's monitor.
pub(crate) fn set_pending_illegal_monitor_state_exception(message: &str) -> Result<()> {
    set_pending_exception_with_message("java/lang/IllegalMonitorStateException", message)
}

/// Sets a pending `InterruptedException` — raised by `Object.wait`/`Thread.sleep` when the blocked
/// thread is interrupted (the interrupt status has already been cleared by the caller).
pub(crate) fn set_pending_interrupted_exception() -> Result<()> {
    set_pending_exception("java/lang/InterruptedException", "<init>:()V", &[])
}

/// Sets a pending exception of the class `class_name`, made with `message`.
pub(crate) fn set_pending_exception_with_message(class_name: &str, message: &str) -> Result<()> {
    let message_ref = StringPoolHelper::get_string(message)?;
    set_pending_exception(
        class_name,
        "<init>:(Ljava/lang/String;)V",
        &[StackValueKind::from(message_ref)],
    )
}

/// Constructs `class_name` via `constructor_signature`/`args` and records it as the
/// current thread's pending exception.
///
/// First-wins semantics: if an exception is already pending it is preserved and
/// this one is dropped (like OpenJDK), and the throwable is *not* constructed —
/// so we never run a Java constructor while an exception is already pending.
pub(super) fn set_pending_exception(
    class_name: &str,
    constructor_signature: &str,
    args: &[StackValueKind],
) -> Result<()> {
    if let Some(pending_ref) = JavaThread::get_pending_exception() {
        warn!("Dropping {class_name}: an exception (ref={pending_ref}) is already pending");
        return Ok(());
    }

    let throwable_ref =
        Executor::invoke_args_constructor(class_name, constructor_signature, args, None)?;

    if let Err(e) = JavaThread::try_set_pending_exception(throwable_ref) {
        // Constructing the throwable ran Java code, which may itself have raised a
        // pending exception in the meantime. Honor first-wins and drop this one.
        warn!("Dropping {class_name}: {e}");
    }
    Ok(())
}
