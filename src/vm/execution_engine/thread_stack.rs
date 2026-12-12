//! The size of a thread's Java stack, as `-Xss` or the `Thread` constructor sets it, and the
//! frames that fill it (JVMS §2.5.2). Frames live on the heap here, not on the OS thread's stack,
//! so the size is a budget: each frame is charged what HotSpot's interpreter would lay out for it,
//! a fixed overhead plus a word per local and per operand stack slot, and a call whose frame would
//! take the budget past its end raises `StackOverflowError`, so that runaway recursion ends the way
//! it does on HotSpot instead of in the VM eating memory, and at a depth that responds to `-Xss`
//! the same way.
//!
//! The OS thread's stack still holds the VM's own frames, those of every interpreter run nested in
//! another: a native calling back into Java, a class initializer, a reflective call. It is sized
//! after the Java stack, and a run that would start too close to its end raises
//! `StackOverflowError` as well, rather than the process dying of the overflow.

use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::jni::java_thread::JavaThread;
use std::io;
use std::sync::OnceLock;
use std::thread::{Builder, JoinHandle, Scope, ScopedJoinHandle};

/// HotSpot's default `ThreadStackSize` on 64-bit Linux.
pub(crate) const DEFAULT_STACK_SIZE: usize = 1024 * K;

/// The smallest stack HotSpot gives a Java thread on 64-bit Linux, refusing a smaller `-Xss`.
const MIN_STACK_SIZE: usize = 136 * K;

/// The largest `-Xss` HotSpot takes, on every platform.
const MAX_STACK_SIZE: u64 = 1024 * 1024 * 1024;

/// HotSpot's interpreted frame on a 64-bit platform, less its locals and operand stack: the
/// return address and saved frame pointer, the method, the bytecode pointer, the constant pool
/// cache, the pointers to the locals and to the sender's stack pointer, the monitor block, and
/// the like.
const FRAME_OVERHEAD_WORDS: usize = 10;
const WORD: usize = 8;
const K: usize = 1024;

/// How many times the Java stack the OS stack under it is. A nested interpreter run takes far
/// more of the OS stack than the frame or two it adds to the Java stack, so a deep enough nesting
/// of them runs out of the one long before the other however the two compare; a stack this many
/// times the size lets `-Xss` raise both together.
const NATIVE_STACK_PER_JAVA_STACK: usize = 8;

/// The least OS stack a Java thread gets: what the main thread ran on before it had one of its own.
const MIN_NATIVE_STACK_SIZE: usize = 8 * 1024 * K;

/// The most OS stack a Java thread gets, which is reserved, not committed, until it is used.
const MAX_NATIVE_STACK_SIZE: usize = 1024 * 1024 * K;

/// The part of the OS stack an interpreter run may not start in, kept for what a run does
/// without starting another, the natives it calls, and for raising a `StackOverflowError`, which
/// takes runs of its own.
const NATIVE_STACK_RESERVE: usize = 1024 * K;

static STACK_SIZE: OnceLock<usize> = OnceLock::new();

/// Sets the stack size from the last `-Xss` among `jvm_options`, or to the default without one,
/// as HotSpot reads it: a number of bytes, in decimal or in hexadecimal after `0x`, with an
/// optional `k`, `m`, `g` or `t` suffix in either case, rounded up to a whole kilobyte. Every
/// `-Xss` has to be a size of at most 1 GB, zero meaning the default; the one that counts, at
/// least the smallest stack a thread can have.
pub(crate) fn init_stack_size(jvm_options: &[String]) -> Result<()> {
    let mut size = 0;
    for option in jvm_options {
        if let Some(value) = option.strip_prefix("-Xss") {
            size = parse_size(value).ok_or_else(|| {
                Error::new_execution(&format!("Invalid thread stack size: {option}"))
            })?;
            if size > MAX_STACK_SIZE {
                return Err(Error::new_execution(&format!(
                    "Invalid thread stack size: {option}\n\
                     The specified size exceeds the maximum representable size."
                )));
            }
        }
    }
    let size = match size as usize {
        0 => DEFAULT_STACK_SIZE,
        size => size.next_multiple_of(K),
    };
    if size < MIN_STACK_SIZE {
        return Err(Error::new_execution(&format!(
            "The Java thread stack size specified is too small. Specify at least {}k",
            MIN_STACK_SIZE / K
        )));
    }
    STACK_SIZE
        .set(size)
        .map_err(|_| Error::new_execution("Thread stack size already set"))
}

/// The size of the Java stack of a thread that asks for none: `-Xss`'s.
pub(crate) fn stack_size() -> usize {
    STACK_SIZE.get().copied().unwrap_or(DEFAULT_STACK_SIZE)
}

/// The size of the Java stack of a thread the `Thread` constructor asked `requested` bytes for:
/// `-Xss`'s for zero or less, as on HotSpot, which otherwise takes it rounded up, only never
/// smaller than the smallest stack a thread can have.
pub(crate) fn thread_stack_size(requested: i64) -> usize {
    match usize::try_from(requested) {
        Ok(0) | Err(_) => stack_size(),
        Ok(requested) => requested
            .checked_next_multiple_of(K)
            .unwrap_or(usize::MAX)
            .max(MIN_STACK_SIZE),
    }
}

/// What a frame with `locals` locals and `operand_stack` operand stack slots takes of the stack.
pub(crate) fn frame_bytes(locals: usize, operand_stack: usize) -> usize {
    (FRAME_OVERHEAD_WORDS + locals + operand_stack) * WORD
}

/// What the frames of a new segment of the current thread's Java stack may take of that stack,
/// together with those of the segments below it: all of it, or no end of it while a
/// `StackOverflowError` is being raised, which takes frames of its own that must not overflow in
/// turn.
pub(crate) fn stack_limit() -> usize {
    if JavaThread::raising_stack_overflow() {
        return usize::MAX;
    }
    match JavaThread::stack_size() {
        0 => stack_size(),
        size => size,
    }
}

/// Whether the OS stack of the current thread is too far gone to start another interpreter run
/// on, which has to raise `StackOverflowError` instead. Never while one is being raised, which the
/// stack kept in reserve is for, nor on a thread whose stack is unknown.
pub(crate) fn native_stack_exhausted() -> bool {
    let limit = JavaThread::native_stack_limit();
    limit != 0 && stack_pointer() < limit && !JavaThread::raising_stack_overflow()
}

/// A `StackOverflowError`, without a message as HotSpot's, for a call the current thread has no
/// stack left for (JVMS §2.5.2), as the error to unwind with to where it is thrown. The limits are
/// suspended while it is made, which takes frames, and runs, of its own.
pub(crate) fn stack_overflow_error() -> Error {
    let _raising = JavaThread::raise_stack_overflow();
    match Executor::invoke_default_constructor("java/lang/StackOverflowError") {
        Ok(throwable_ref) => Error::uncaught_exception(throwable_ref),
        Err(error) => error,
    }
}

/// Spawns the OS thread a Java thread with a Java stack of `java_stack_size` bytes runs `body` on,
/// with an OS stack sized after it.
pub(crate) fn spawn<F, T>(java_stack_size: usize, body: F) -> io::Result<JoinHandle<T>>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    os_thread(java_stack_size).spawn(move || {
        enter(java_stack_size);
        body()
    })
}

/// [`spawn`] in `scope`, under `name`.
pub(crate) fn spawn_scoped<'scope, 'env, F, T>(
    scope: &'scope Scope<'scope, 'env>,
    name: &str,
    java_stack_size: usize,
    body: F,
) -> io::Result<ScopedJoinHandle<'scope, T>>
where
    F: FnOnce() -> T + Send + 'scope,
    T: Send + 'scope,
{
    os_thread(java_stack_size)
        .name(name.to_string())
        .spawn_scoped(scope, move || {
            enter(java_stack_size);
            body()
        })
}

/// The OS stack under a Java stack of `java_stack_size` bytes.
fn native_stack_size(java_stack_size: usize) -> usize {
    java_stack_size
        .saturating_mul(NATIVE_STACK_PER_JAVA_STACK)
        .clamp(MIN_NATIVE_STACK_SIZE, MAX_NATIVE_STACK_SIZE)
}

fn os_thread(java_stack_size: usize) -> Builder {
    Builder::new().stack_size(native_stack_size(java_stack_size))
}

/// Gives the current thread, first thing on it, a Java stack of `java_stack_size` bytes, and the
/// limit of the OS stack `os_thread` sized for it, which grows down from about here on every
/// platform the VM runs on.
fn enter(java_stack_size: usize) {
    let native_stack_limit =
        stack_pointer().saturating_sub(native_stack_size(java_stack_size) - NATIVE_STACK_RESERVE);
    JavaThread::set_stack(java_stack_size, native_stack_limit);
}

/// About where the current thread's OS stack is at: the address of a local.
#[inline(always)]
fn stack_pointer() -> usize {
    let marker = 0u8;
    std::hint::black_box(&marker) as *const u8 as usize
}

/// `-Xss`'s value in bytes, as HotSpot reads it: `512k`, `1m`, `1048576`, `0x100000`, ... `None`
/// for anything else, a size past what 64 bits hold included.
fn parse_size(value: &str) -> Option<u64> {
    let (digits, radix) = match value.strip_prefix("0x").or(value.strip_prefix("0X")) {
        Some(hex) => (hex, 16),
        None => (value, 10),
    };
    let end = digits
        .find(|c: char| !c.is_digit(radix))
        .unwrap_or(digits.len());
    let (digits, suffix) = digits.split_at(end);
    if digits.is_empty() {
        return None;
    }
    let multiplier: u64 = match suffix {
        "" => 1,
        "k" | "K" => 1 << 10,
        "m" | "M" => 1 << 20,
        "g" | "G" => 1 << 30,
        "t" | "T" => 1 << 40,
        _ => return None,
    };
    u64::from_str_radix(digits, radix)
        .ok()?
        .checked_mul(multiplier)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_parse_sizes_as_hotspot_spells_them() {
        assert_eq!(parse_size("1048576"), Some(1024 * 1024));
        assert_eq!(parse_size("512k"), Some(512 * 1024));
        assert_eq!(parse_size("512K"), Some(512 * 1024));
        assert_eq!(parse_size("2m"), Some(2 * 1024 * 1024));
        assert_eq!(parse_size("1G"), Some(1024 * 1024 * 1024));
        assert_eq!(parse_size("1t"), Some(1 << 40));
        assert_eq!(parse_size("0x100000"), Some(1024 * 1024));
        assert_eq!(parse_size("0X1k"), Some(1024));
        assert_eq!(parse_size("0x1b"), Some(27));
        assert_eq!(parse_size("01m"), Some(1024 * 1024));
        assert_eq!(parse_size("0"), Some(0));
        assert_eq!(parse_size("18446744073709551615"), Some(u64::MAX));
    }

    #[test]
    fn should_reject_what_is_not_a_size() {
        assert_eq!(parse_size(""), None);
        assert_eq!(parse_size("k"), None);
        assert_eq!(parse_size("0x"), None);
        assert_eq!(parse_size("abc"), None);
        assert_eq!(parse_size("1x"), None);
        assert_eq!(parse_size("1kk"), None);
        assert_eq!(parse_size("1.5m"), None);
        assert_eq!(parse_size("-1m"), None);
        assert_eq!(parse_size("+1m"), None);
        assert_eq!(parse_size(" 1m"), None);
        assert_eq!(parse_size("18446744073709551616"), None);
        assert_eq!(parse_size("99999999999999999k"), None);
    }

    #[test]
    fn should_size_a_thread_as_its_constructor_asks() {
        assert_eq!(thread_stack_size(0), stack_size());
        assert_eq!(thread_stack_size(-1), stack_size());
        assert_eq!(thread_stack_size(1), MIN_STACK_SIZE);
        assert_eq!(thread_stack_size(1 << 28), 1 << 28);
        assert_eq!(thread_stack_size((1 << 28) + 1), (1 << 28) + K);
        assert_eq!(thread_stack_size(i64::MAX), 1 << 63);
    }

    #[test]
    fn should_size_the_os_stack_after_the_java_stack() {
        assert_eq!(native_stack_size(MIN_STACK_SIZE), MIN_NATIVE_STACK_SIZE);
        assert_eq!(native_stack_size(16 * 1024 * K), 128 * 1024 * K);
        assert_eq!(native_stack_size(usize::MAX), MAX_NATIVE_STACK_SIZE);
    }

    #[test]
    fn should_charge_a_frame_for_its_slots_and_overhead() {
        assert_eq!(frame_bytes(0, 0), FRAME_OVERHEAD_WORDS * WORD);
        assert_eq!(frame_bytes(3, 2), (FRAME_OVERHEAD_WORDS + 5) * WORD);
    }
}
