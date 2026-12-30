//! Finalization: `Object.finalize()`, which a class overrides to have something done before its
//! instances are collected. It is deprecated for removal from Java, and still there.
//!
//! An object of a class with a finalizer is *registered* when the constructor of `Object` returns
//! for it ([`register`]): the class library makes a `Finalizer` of it, a reference object that
//! sits on a list of its own until the object is finalized. When nothing else refers to the
//! object anymore, the collector does not take it. It hands its `Finalizer` to the Reference
//! Handler like a cleared reference, only that this one still has its referent
//! ([`references`](super::references)), and the Finalizer thread calls `finalize()` on the
//! object. That drops the `Finalizer`, and the next collection takes the object like any other,
//! unless its finalizer has put it where the program gets at it again. It is not finalized a
//! second time.
//!
//! Which classes have a finalizer is HotSpot's reading: those that declare a `finalize()` with
//! anything in it, and those that inherit one and do not override it with an empty one. An empty
//! `finalize()` is what `Object` itself has, and registers nothing.

use crate::vm::error::{Error, Result};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::opcode::RETURN;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::HeapValue;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::loaded_classes::CLASSES;
use std::sync::atomic::{AtomicBool, Ordering};

/// The name and descriptor of a finalizer.
pub(crate) const FINALIZE: &str = "finalize:()V";

/// Whether objects are finalized: unless `--finalization=disabled` says otherwise.
static ENABLED: AtomicBool = AtomicBool::new(true);

/// Whether a class that declares a finalizer has been loaded. Until one is, no object has one,
/// and the constructor of `Object` returns without a look at what it constructed.
static DECLARED: AtomicBool = AtomicBool::new(false);

/// Turns finalization on or off as `--finalization=enabled` or `--finalization=disabled` among
/// `launcher_options` says, and leaves it on without one.
pub(crate) fn init(launcher_options: &[String]) -> Result<()> {
    if let Some(enabled) = option(launcher_options)? {
        ENABLED.store(enabled, Ordering::Relaxed);
    }
    Ok(())
}

/// What the `--finalization=` option among `launcher_options` says, the last of them if there
/// are several, as on HotSpot: `None` without one. A value that is neither `enabled` nor
/// `disabled` is refused in HotSpot's words.
fn option(launcher_options: &[String]) -> Result<Option<bool>> {
    let mut enabled = None;
    for option in launcher_options {
        enabled = match option.strip_prefix("--finalization=") {
            Some("enabled") => Some(true),
            Some("disabled") => Some(false),
            Some(value) => {
                return Err(Error::new_execution(&format!(
                    "Invalid finalization value '{value}', must be 'disabled' or 'enabled'."
                )))
            }
            None => enabled,
        };
    }
    Ok(enabled)
}

/// Whether objects are finalized, which is what `Finalizer.isFinalizationEnabled()` tells the
/// class library: it starts the Finalizer thread only then.
pub(crate) fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Whether `method`, a class's `finalize()`, makes its class one with a finalizer. One whose code
/// is nothing but a `return` does not, as on HotSpot.
pub(crate) fn finalizes(method: &JavaMethod) -> bool {
    !method.is_static()
        && method
            .code_context()
            .map_or(true, |context| context.bytecode().as_slice() != [RETURN])
}

/// Where the flag is that says whether a class that declares a finalizer has been loaded: a
/// byte that is zero until one is. It is there for as long as the VM runs. Compiled code reads
/// it where it has the constructor of `Object` in itself.
pub(crate) fn declared_flag() -> *const u8 {
    DECLARED.as_ptr().cast()
}

/// Notes that a class which declares a finalizer has been loaded: from here on the constructor of
/// `Object` looks at what it constructed.
pub(crate) fn declared() {
    DECLARED.store(true, Ordering::Relaxed);
}

/// Registers `object` for finalization if its class has a finalizer: has the class library make
/// a `Finalizer` of it, which is Java and may collect. Whoever calls holds the object, in a frame
/// or in flight.
///
/// It is for an object the constructor of `Object` has just returned for, and for the copy
/// `Object.clone()` has made, which no constructor runs for.
pub(crate) fn register(object: i32) -> Result<()> {
    if !DECLARED.load(Ordering::Relaxed) || !enabled() {
        return Ok(());
    }
    let class = HEAP.inspect(object, |value| match value {
        HeapValue::Object(instance) => Some(instance.klass_id()),
        HeapValue::Arr(_) => None,
    });
    let Some(Some(class)) = class else {
        return Ok(());
    };
    if CLASSES.by_id(class)?.has_finalizer()? {
        Executor::invoke_static_method(
            "java/lang/ref/Finalizer",
            "register:(Ljava/lang/Object;)V",
            &[object.into()],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said_by(options: &[&str]) -> std::result::Result<Option<bool>, String> {
        let options: Vec<String> = options.iter().map(|option| option.to_string()).collect();
        option(&options).map_err(|error| error.to_string())
    }

    #[test]
    fn should_read_the_finalization_option() {
        assert_eq!(said_by(&[]), Ok(None));
        assert_eq!(
            said_by(&["--enable-preview", "--add-opens=a/b=c"]),
            Ok(None)
        );
        assert_eq!(said_by(&["--finalization=disabled"]), Ok(Some(false)));
        assert_eq!(said_by(&["--finalization=enabled"]), Ok(Some(true)));
        // the last of them counts
        assert_eq!(
            said_by(&["--finalization=enabled", "--finalization=disabled"]),
            Ok(Some(false))
        );
        assert_eq!(
            said_by(&[
                "--finalization=disabled",
                "--enable-preview",
                "--finalization=enabled"
            ]),
            Ok(Some(true))
        );
    }

    #[test]
    fn should_refuse_a_finalization_option_that_says_neither() {
        for (option, value) in [
            ("--finalization=maybe", "maybe"),
            ("--finalization=", ""),
            ("--finalization=Enabled", "Enabled"),
        ] {
            assert_eq!(
                said_by(&[option]),
                Err(format!(
                    "Execution Error: Invalid finalization value '{value}', must be 'disabled' \
                     or 'enabled'."
                ))
            );
        }
        // whichever comes first, even with a good one after it
        assert!(said_by(&["--finalization=maybe", "--finalization=enabled"]).is_err());
    }
}
