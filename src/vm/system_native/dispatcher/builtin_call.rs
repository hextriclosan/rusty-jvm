//! How a native of the VM's own is called.
//!
//! Such a native is a Rust function that takes and returns values of Rust types. The table of
//! natives (`builtin_natives!`) has a function for each of them that is of one type for all, a
//! [`BuiltinNative`]: it reads the arguments out of the chunks that a call has them in, calls the
//! native, and gives back what it returned. The types are known when the VM is compiled, so
//! nothing is looked at for a call.

use crate::vm::error::{Error, Result};
use crate::vm::helper::i32toi64;
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::jni::set_pending_internal_error;
use crate::vm::system_native::dispatcher::invoke::Returned;

/// A native of the VM's own, as a call has it: it takes the arguments in chunks of 32 bits, the
/// receiver of an instance method first, as they lie in the locals of a frame.
pub(crate) type BuiltinNative = fn(&[i32]) -> Returned;

/// The arguments of a call that are not read yet.
pub(super) struct Arguments<'a> {
    chunks: std::slice::Iter<'a, i32>,
}

impl<'a> Arguments<'a> {
    pub(super) fn of(chunks: &'a [i32]) -> Self {
        Self {
            chunks: chunks.iter(),
        }
    }

    /// The next argument, which is of the type `T`.
    pub(super) fn next<T: Argument>(&mut self) -> T {
        T::take(self)
    }

    /// The next chunk. A call is checked to have as many as the descriptor of the method says
    /// before it gets here, and the natives are declared by the same descriptors.
    fn chunk(&mut self) -> i32 {
        let chunk = self.chunks.next();
        *chunk.expect("a native is called with the arguments of its descriptor")
    }
}

/// A type that a native of the VM's own takes. A reference is an `i32`.
pub(super) trait Argument {
    fn take(arguments: &mut Arguments) -> Self;
}

/// A type that a native of the VM's own returns.
pub(super) trait Return {
    fn returned(self) -> Returned;
}

/// The types smaller than an `int`, and `int` itself, which take one chunk. An argument is cut to
/// its type, and a result is extended to an `int` by the sign that the type has or has not.
macro_rules! narrow {
    ($($integer:ty),*) => {
        $(
            impl Argument for $integer {
                fn take(arguments: &mut Arguments) -> Self {
                    arguments.chunk() as $integer
                }
            }

            impl Return for $integer {
                fn returned(self) -> Returned {
                    Returned::Narrow(self as i32)
                }
            }
        )*
    };
}

narrow!(i8, i16, u16, i32);

impl Argument for bool {
    fn take(arguments: &mut Arguments) -> Self {
        arguments.chunk() as u8 != 0
    }
}

impl Return for bool {
    fn returned(self) -> Returned {
        Returned::Narrow(i32::from(self))
    }
}

impl Argument for f32 {
    fn take(arguments: &mut Arguments) -> Self {
        f32::from_bits(arguments.chunk() as u32)
    }
}

impl Return for f32 {
    fn returned(self) -> Returned {
        Returned::Narrow(self.to_bits() as i32)
    }
}

impl Argument for i64 {
    /// The lower half comes first, as it lies in the locals of a frame.
    fn take(arguments: &mut Arguments) -> Self {
        let low = arguments.chunk();
        let high = arguments.chunk();
        i32toi64(high, low)
    }
}

impl Return for i64 {
    fn returned(self) -> Returned {
        Returned::Wide(self)
    }
}

impl Argument for f64 {
    fn take(arguments: &mut Arguments) -> Self {
        f64::from_bits(arguments.next::<i64>() as u64)
    }
}

impl Return for f64 {
    fn returned(self) -> Returned {
        Returned::Wide(self.to_bits() as i64)
    }
}

impl Return for () {
    fn returned(self) -> Returned {
        Returned::Nothing
    }
}

/// What a native gave, for the call. A native that failed leaves an exception pending and returns
/// nothing.
pub(super) fn finish<T: Return>(result: Result<T>) -> Returned {
    match result {
        Ok(value) => value.returned(),
        Err(error) => {
            set_pending_from_error(error);
            Returned::Nothing
        }
    }
}

/// Reports a failed built-in native to Java. A Java exception that came back uncaught from code
/// the native called is left pending as it is, for the call site to throw, like an exception the
/// native raised itself. An allocation of the native's that the heap had no room for is raised
/// as its `OutOfMemoryError` first. Anything else is the VM's own failure, reported as an
/// `InternalError`.
#[cold]
fn set_pending_from_error(error: Error) {
    let error = match error.out_of_memory_message() {
        Some(message) => crate::vm::gc::out_of_memory_error(message),
        None => error,
    };
    match error.throwable_ref() {
        Some(throwable_ref) => {
            if let Err(e) = JavaThread::try_set_pending_exception(throwable_ref) {
                tracing::warn!("Dropping an exception out of a built-in native: {e}");
            }
        }
        None => set_pending_internal_error(&error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_read_each_argument_by_its_type() {
        let long = -5_000_000_000_i64;
        let double = 2.5_f64.to_bits() as i64;
        let chunks = [
            7,
            long as i32,
            (long >> 32) as i32,
            1.5_f32.to_bits() as i32,
            double as i32,
            (double >> 32) as i32,
            1,
            0,
        ];
        let mut arguments = Arguments::of(&chunks);
        assert_eq!(arguments.next::<i32>(), 7);
        assert_eq!(arguments.next::<i64>(), long);
        assert_eq!(arguments.next::<f32>(), 1.5);
        assert_eq!(arguments.next::<f64>(), 2.5);
        assert!(arguments.next::<bool>());
        assert!(!arguments.next::<bool>());
    }

    /// An argument of a type smaller than an `int` is the lower bits of its chunk.
    #[test]
    fn should_cut_an_argument_to_its_type() {
        let chunks = [0x1_80, 0x1_8000, 0x1_ffff, 0x1_00];
        let mut arguments = Arguments::of(&chunks);
        assert_eq!(arguments.next::<i8>(), i8::MIN);
        assert_eq!(arguments.next::<i16>(), i16::MIN);
        assert_eq!(arguments.next::<u16>(), u16::MAX);
        assert!(!arguments.next::<bool>());
    }

    #[test]
    fn should_extend_a_result_to_an_int() {
        assert_eq!((-1_i8).returned(), Returned::Narrow(-1));
        assert_eq!(i16::MIN.returned(), Returned::Narrow(-32768));
        // a `char` has no sign
        assert_eq!(u16::MAX.returned(), Returned::Narrow(65535));
        assert_eq!(true.returned(), Returned::Narrow(1));
    }

    #[test]
    fn should_give_a_result_by_its_bits() {
        assert_eq!(().returned(), Returned::Nothing);
        assert_eq!(i64::MIN.returned(), Returned::Wide(i64::MIN));
        assert_eq!(
            (-0.0_f32).returned(),
            Returned::Narrow((-0.0_f32).to_bits() as i32)
        );
        assert_eq!(
            (-0.0_f64).returned(),
            Returned::Wide((-0.0_f64).to_bits() as i64)
        );
        assert_eq!(finish(Ok(9_i32)), Returned::Narrow(9));
    }
}
