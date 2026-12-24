//! The way from native code into the VM.
//!
//! A function of the JNI is written as an ordinary Rust function. What native code gets to call
//! through the function table is its [`entry`]: the same function with the calling convention of
//! the platform, which gets the thread running again before the function touches anything
//! ([`safepoint::in_vm`]). A thread that is in native code counts as stopped, and the heap may be
//! collected under it; it has to wait for that to be over, and be counted as running, before it
//! reads or writes the heap.
//!
//! Since the table takes nothing but functions of the platform's calling convention, and the
//! functions of the JNI are none, a function cannot get into the table without its entry.
//!
//! A call from native code is also a poll for the collector ([`from_native`]), as an instruction
//! is for the interpreter. Native code may call into the VM in a loop with no Java in between,
//! and what the VM puts on the heap for it meanwhile would be collected at no instruction.

use crate::vm::gc;
use crate::vm::jni::utils::set_pending_internal_error;
use crate::vm::safepoint::{self, InVm};
use std::cell::Cell;

/// Of how many calls from native code one polls for the collector, as the interpreter polls
/// every so many instructions. A power of two so the modulo is a cheap mask. Under
/// `-XX:+GCStressAtSafepoints` every poll is a collection, and one at every call would have a
/// test that makes half a million calls take a quarter of an hour.
const POLL_INTERVAL: u32 = 64;

thread_local! {
    /// How many calls native code has made into the VM on this thread.
    static CALLS: Cell<u32> = const { Cell::new(0) };
}

/// What every way from native code into the VM starts with: gets the thread running for as long
/// as what is returned lives ([`safepoint::in_vm`]), and every [`POLL_INTERVAL`] calls has the
/// collector collect if it is due ([`gc::poll`]), starting with the first call of the thread. At
/// this point a thread that comes from native code holds nothing but what its frames and the
/// references of that code hold: a function of the JNI has taken no object out of a reference
/// yet.
pub(super) fn from_native() -> InVm {
    let in_vm = safepoint::in_vm();
    if in_vm.came_from_native() {
        let calls = CALLS.replace(CALLS.get().wrapping_add(1));
        if calls % POLL_INTERVAL == 0 {
            if let Err(error) = gc::poll() {
                set_pending_internal_error(&error.to_string());
            }
        }
    }
    in_vm
}

/// A Rust function that takes `Arguments` and returns `Returned`, as a function of the JNI is
/// written.
pub(super) trait Function<Arguments, Returned>: Copy {
    /// What the function table holds for such a function.
    type Entry;
    /// The entry of this function.
    const ENTRY: Self::Entry;
}

macro_rules! impl_function {
    ($($argument:ident: $type:ident),+) => {
        impl<F, $($type,)+ Returned> Function<($($type,)+), Returned> for F
        where
            F: Fn($($type),+) -> Returned + Copy,
        {
            type Entry = unsafe extern "system" fn($($type),+) -> Returned;
            const ENTRY: Self::Entry = {
                unsafe extern "system" fn entry<F, $($type,)+ Returned>(
                    $($argument: $type),+
                ) -> Returned
                where
                    F: Fn($($type),+) -> Returned + Copy,
                {
                    let _in_vm = from_native();
                    // SAFETY: `F` is the type of a function, as the check below has it: a type
                    // of no size, whose one value has nothing to it.
                    let function: F = unsafe { std::mem::zeroed() };
                    function($($argument),+)
                }
                assert!(size_of::<F>() == 0, "an entry is that of a function, not of a pointer to one");
                entry::<F, $($type,)+ Returned>
            };
        }
    };
}
impl_function!(a: A);
impl_function!(a: A, b: B);
impl_function!(a: A, b: B, c: C);
impl_function!(a: A, b: B, c: C, d: D);
impl_function!(a: A, b: B, c: C, d: D, e: E);
impl_function!(a: A, b: B, c: C, d: D, e: E, g: G);

/// What the function table holds for `function`: the function as native code calls it, which
/// gets the thread running again first, and leaves it as it was.
pub(super) const fn entry<F, Arguments, Returned>(_function: F) -> F::Entry
where
    F: Function<Arguments, Returned>,
{
    F::ENTRY
}
