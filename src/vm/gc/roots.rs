//! The roots of a collection: the objects that something outside the heap refers to, which is
//! where the collector starts from.
//!
//! Whatever holds a reference outside the heap has to be listed here, or what it refers to is
//! taken for garbage once nothing on the heap refers to it. The threads list their own
//! ([`JavaThread::roots`](crate::vm::jni::java_thread::JavaThread::roots)) when they stop; the
//! rest is the VM's.

use super::references;
use crate::vm::commons::together::together;
use crate::vm::error::Result;
use crate::vm::heap::heap::HEAP;
use crate::vm::jni::handles;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::method_area;
use crate::vm::safepoint::StoppedWorld;
use crate::vm::system_native::management::memory;
use crate::vm::{PLATFORM_CLASSLOADER_REF, SYSTEM_CLASSLOADER_REF, UNNAMED_MODULE_REF};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Every root there is with the world stopped as `world`, by kind. The kind is only for telling
/// where a reference that leads nowhere came from.
/// `threads` threads list those of the classes, at the most.
pub(super) fn all(world: &StoppedWorld, threads: usize) -> Result<Vec<(&'static str, Vec<i32>)>> {
    let of_classes = of_classes(threads)?;
    let of_the_vm = [
        PLATFORM_CLASSLOADER_REF.get(),
        SYSTEM_CLASSLOADER_REF.get(),
        UNNAMED_MODULE_REF.get(),
    ];

    Ok(vec![
        // frames, temporary root scopes, JNI local references, pending exceptions, `Thread`s
        ("a thread", world.roots().to_vec()),
        // mirrors, static fields, reflection objects, call sites
        ("a class", of_classes),
        // resolved constants, modules, the main thread and its groups
        ("the method area", method_area::roots()?),
        (
            "a class loader or module of the VM",
            of_the_vm.into_iter().flatten().copied().collect(),
        ),
        ("a JNI global reference", handles::global_targets()),
        // the first of them, which refers to the next, and so on
        ("the pending references", vec![references::pending_head()]),
        ("an interned string", HEAP.interned_strings()),
        ("a bean of the heap", memory::roots()),
    ])
}

/// How many classes a thread takes at a time.
const CLASSES_AT_A_TIME: usize = 64;

/// The roots of all classes. To list them is to look at each field and each method there is, of
/// ten thousand classes in a large program.
fn of_classes(threads: usize) -> Result<Vec<i32>> {
    let classes = CLASSES.all();
    let next = AtomicUsize::new(0);
    let listed = together(threads, || {
        let mut roots = Vec::new();
        loop {
            let piece = next.fetch_add(1, Ordering::Relaxed);
            let Some(classes) = classes.chunks(CLASSES_AT_A_TIME).nth(piece) else {
                return Ok(roots);
            };
            for class in classes {
                roots.extend(class.roots()?);
            }
        }
    });
    Ok(listed.into_iter().collect::<Result<Vec<_>>>()?.concat())
}
