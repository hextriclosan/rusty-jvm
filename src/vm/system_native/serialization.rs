//! The natives that Java serialization needs, of `java.io.ObjectStreamClass` and of
//! `jdk.internal.misc.VM`, and the one of `sun.rmi.transport.GC`, for the remote calls that are
//! made with it.

use crate::vm::error::Result;
use crate::vm::gc;
use crate::vm::helper::klass;
use crate::vm::method_area::asking_loader::latest_loader_of_the_program;
use std::time::Instant;

/// `java.io.ObjectStreamClass.initNative()V`
pub(crate) fn init_native() -> Result<()> {
    Ok(())
}

/// `java.io.ObjectStreamClass.hasStaticInitializer(Ljava/lang/Class;)Z`
///
/// Whether the class declares a static initializer, which counts for the version that a class
/// without a `serialVersionUID` gets.
pub(crate) fn has_static_initializer(class_ref: i32) -> Result<bool> {
    Ok(klass(class_ref)?.get_method("<clinit>:()V").is_ok())
}

/// `jdk.internal.misc.VM.latestUserDefinedLoader0()Ljava/lang/ClassLoader;`
///
/// The class loader by which an `ObjectInputStream` finds a class: that of the newest method on the
/// stack that is not of the JDK. Null if there is none.
pub(crate) fn latest_user_defined_loader0() -> Result<i32> {
    Ok(latest_loader_of_the_program())
}

/// `sun.rmi.transport.GC.maxObjectInspectionAge()J`
///
/// How many milliseconds ago the collector last looked at every object: remote calls ask for a
/// collection if that is long ago, to learn which remote objects nobody has any more.
pub(crate) fn max_object_inspection_age() -> Result<i64> {
    let last = gc::history().last;
    let since = last.map_or_else(gc::since_the_start, |last| {
        Instant::now().saturating_duration_since(last.ended)
    });
    Ok(since.as_millis() as i64)
}
