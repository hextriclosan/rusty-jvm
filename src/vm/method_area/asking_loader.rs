//! Which class loader finds a class that another class names: the one that defined that other class
//! (JVMS §5.3). The VM has its classes by their names, so whoever asks for a class says only its
//! name. The loader comes from where the thread is.
//!
//! - An instruction names a class: the newest frame is the one of its method.
//! - A native method of the JDK asks for a class: the frames of the JDK are passed over, as the
//!   classes of the bootstrap loader have no loader object, and the newest frame of a class with
//!   one is the one that called it.
//! - The VM itself asks for the types in a class: its superclass, or the parameters of a method. It
//!   says so by [`for_loader`] or [`for_class`], as the frames tell of whoever wants to know.
//!
//! Where none of them gives a loader, it is the system class loader.

use crate::vm::jni::java_thread::JavaThread;
use crate::vm::method_area::known_field::KnownField;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::{PLATFORM_CLASSLOADER_REF, SYSTEM_CLASSLOADER_REF};
use std::cell::RefCell;

static LOADER_OF_A_CLASS: KnownField = KnownField::new("java/lang/Class", "classLoader");

thread_local! {
    /// The loaders the VM asks for on its own account, the last one being the one that counts, each
    /// with the number of runs of Java there were on the stack: a loader runs Java, and what that
    /// asks for is another matter.
    static ASKED_FOR: RefCell<Vec<(usize, i32)>> = const { RefCell::new(Vec::new()) };
}

/// Takes back what [`for_loader`] said, also when the work fails.
struct Asking;

impl Drop for Asking {
    fn drop(&mut self) {
        ASKED_FOR.with_borrow_mut(|asked_for| asked_for.pop());
    }
}

/// Runs `work`, in which the class loader `loader_ref` finds the classes that the VM asks for. The
/// caller holds the loader. Null leaves it to the frames.
pub(crate) fn for_loader<T>(loader_ref: i32, work: impl FnOnce() -> T) -> T {
    if loader_ref == 0 {
        return work();
    }
    let runs = JavaThread::runs_on_the_stack();
    ASKED_FOR.with_borrow_mut(|asked_for| asked_for.push((runs, loader_ref)));
    let _asking = Asking;
    work()
}

/// [`for_loader`] with the loader of the class `class_name`, which is loaded.
pub(crate) fn for_class<T>(class_name: &str, work: impl FnOnce() -> T) -> T {
    for_loader(loader_of(class_name), work)
}

/// The class loader of the class `class_name`, null if it is that of the bootstrap loader, or if
/// it is not loaded.
fn loader_of(class_name: &str) -> i32 {
    let mirror_ref = CLASSES.is_loaded(class_name).then(|| {
        CLASSES
            .get(class_name)
            .and_then(|class| class.mirror_clazz_ref())
    });
    match mirror_ref {
        Some(Ok(mirror_ref)) => LOADER_OF_A_CLASS.reference(mirror_ref).unwrap_or(0),
        _ => 0,
    }
}

/// The class loader for the class that is asked for now, null before there is a system class
/// loader. A class, a frame of a method or the VM holds it.
pub(crate) fn asking_loader() -> i32 {
    let runs = JavaThread::runs_on_the_stack();
    let asked_for = ASKED_FOR.with_borrow(|asked_for| asked_for.last().copied());
    if let Some((_, loader_ref)) = asked_for.filter(|(at, _)| *at == runs) {
        return loader_ref;
    }
    let of_the_frames = JavaThread::with_frames(|frames| {
        let mut loaders = frames.map(|frame| loader_of(frame.method().class_name()));
        loaders.find(|loader_ref| *loader_ref != 0)
    });
    let of_the_frames = of_the_frames.ok().flatten();
    of_the_frames.unwrap_or_else(|| SYSTEM_CLASSLOADER_REF.get().copied().unwrap_or(0))
}

/// The class loader of the newest frame of a method that is not of the JDK, null if there is none:
/// neither the bootstrap loader nor the platform one counts.
pub(crate) fn latest_loader_of_the_program() -> i32 {
    let platform = PLATFORM_CLASSLOADER_REF.get().copied().unwrap_or(0);
    let latest = JavaThread::with_frames(|frames| {
        let mut loaders = frames.map(|frame| loader_of(frame.method().class_name()));
        loaders.find(|loader_ref| *loader_ref != 0 && *loader_ref != platform)
    });
    latest.ok().flatten().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_ask_the_loader_that_the_vm_said_last() {
        assert_eq!(asking_loader(), 0);
        for_loader(7, || {
            assert_eq!(asking_loader(), 7);
            for_loader(8, || assert_eq!(asking_loader(), 8));
            assert_eq!(asking_loader(), 7);
            // null says nothing
            for_loader(0, || assert_eq!(asking_loader(), 7));
        });
        assert_eq!(asking_loader(), 0);
    }
}
