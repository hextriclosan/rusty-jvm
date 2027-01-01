//! The size of a thread's Java stack, as `-Xss` or the `Thread` constructor sets it, and the
//! frames that fill it (JVMS §2.5.2). Frames live in memory of their own here, not on the OS
//! thread's stack, so the size is a budget: each frame takes of it what it takes of that memory,
//! eleven words and a word per local and per operand stack slot, which is about what HotSpot's
//! interpreter lays out for it. A call whose frame would take the budget past its end raises
//! `StackOverflowError`, so that runaway recursion ends the way it does on HotSpot instead of in the
//! VM eating memory, and at a depth that responds to `-Xss` the same way.
//!
//! Nobody counts what the frames take: the place of the newest one tells it. The frames of a thread
//! are in one piece of memory and their slots in another, so how far up the two are, together, is
//! what all of them take ([`place_on_stack`]).
//!
//! The OS thread's stack still holds the VM's own frames, those of every interpreter run nested in
//! another: a native calling back into Java, a class initializer, a reflective call. It is sized
//! after the Java stack, and a run that would start too close to its end raises
//! `StackOverflowError` as well, rather than the process dying of the overflow.

use crate::vm::commons::memory_size::parse_memory_size;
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
            size = parse_memory_size(value).ok_or_else(|| {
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

/// How far up a thread's Java stack is whose next frame goes to `next`, and whose newest frame has its
/// slots up to `slots`: a number that grows by the bytes that frames and slots take.
#[inline(always)]
pub(crate) fn place_on_stack<F, S>(next: *const F, slots: *const S) -> usize {
    next.addr().wrapping_add(slots.addr())
}

/// The place where a Java stack of `bytes` bytes ends that starts at the place `start`.
pub(crate) fn end_of_stack(start: usize, bytes: usize) -> usize {
    start.saturating_add(bytes)
}

/// How many bytes of the OS stack count as one of the Java stack for a call of compiled code: the
/// machine frame of a method is mostly smaller than its frame here, and the OS stack is this many
/// times the size (`NATIVE_STACK_PER_JAVA_STACK`), as a power of two.
pub(crate) const MACHINE_STACK_SHIFT: u32 = NATIVE_STACK_PER_JAVA_STACK.ilog2();

/// How much higher on its OS stack than now the current thread may run Java later: what counts as
/// used of the stack from the start. A thread of the VM first runs Java near the top of its stack. One
/// that native code attached can come from anywhere, and its stack has no known end.
const MACHINE_STACK_ABOVE: usize = 64 * K;
const MACHINE_STACK_ABOVE_WHERE_NOT_KNOWN: usize = 1024 * K;

/// How far up the current thread may go by a call that compiled code makes by itself. The code
/// takes the place on the Java stack that the frame of the call would get up to, less the address
/// where the machine stack is, divided by eight, and compares it with this number once.
///
/// As much as it allows, neither stack is past its end: what is used of the two is added up, and may
/// be `bytes`, the Java stack from the place `start` on, or what the OS stack has down to
/// `native_stack_limit` if that is less. A call past it is made by the VM, which asks for each stack
/// by itself. So the calls of a very deep recursion are slower, and it gets as deep as it can.
pub(crate) fn limit_of_calls_by_code(
    start: usize,
    bytes: usize,
    native_stack_limit: usize,
) -> i64 {
    let here = stack_pointer();
    let (machine_stack, of_the_machine) = match native_stack_limit {
        0 => (here + MACHINE_STACK_ABOVE_WHERE_NOT_KNOWN, usize::MAX),
        limit => (here + MACHINE_STACK_ABOVE, here.saturating_sub(limit)),
    };
    let may_be_used = bytes.min(of_the_machine >> MACHINE_STACK_SHIFT);
    (start as i64)
        .wrapping_sub((machine_stack >> MACHINE_STACK_SHIFT) as i64)
        .wrapping_add(may_be_used as i64)
}

/// Where the frames of a new segment of the current thread's Java stack have to end: where the stack
/// ends, or nowhere while a `StackOverflowError` is being raised, which takes frames of its own that
/// must not overflow in turn.
pub(crate) fn stack_end() -> usize {
    match JavaThread::raising_stack_overflow() {
        true => usize::MAX,
        false => JavaThread::stack_end(),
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn should_let_code_call_as_far_as_both_stacks_go() {
        let here = stack_pointer();
        let start = 1 << 40;
        let used_up_to = |limit: i64| {
            let of_the_machine = (stack_pointer() >> MACHINE_STACK_SHIFT) as i64;
            limit - start as i64 + of_the_machine
        };
        let about = |limit: i64, bytes: i64| (used_up_to(limit) - bytes).abs() < 1024;
        let limit =
            |native_stack_limit| limit_of_calls_by_code(start, 1 << 20, native_stack_limit);
        // an OS stack with no known end, one with more than is asked for, and one with less
        let above = (MACHINE_STACK_ABOVE_WHERE_NOT_KNOWN >> MACHINE_STACK_SHIFT) as i64;
        assert!(about(limit(0), (1 << 20) - above));
        let above = (MACHINE_STACK_ABOVE >> MACHINE_STACK_SHIFT) as i64;
        assert!(about(limit(here - (64 << 20)), (1 << 20) - above));
        assert!(about(limit(here - (1 << 20)), (1 << 17) - above));
        // one that is used up
        assert!(used_up_to(limit(usize::MAX)) < 0);
    }
}
