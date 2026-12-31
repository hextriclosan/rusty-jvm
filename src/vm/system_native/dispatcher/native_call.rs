//! What a call of a native method needs of the method, found once.
//!
//! A call of a native method goes to a function: one `RegisterNatives` bound to the method, or
//! else one of the VM's own, or else one a loaded library has by the name the JNI gives the
//! method. Which it is, and how the function takes its arguments, is the same every time the
//! method is called, but for a binding of `RegisterNatives`, which native code may make and take
//! back as it likes. So what was found is kept here with the method, the binding apart from the
//! rest, and a call looks at the binding and then goes by what is kept.

use crate::vm::error::Result;
use crate::vm::helper::clazz_ref;
use crate::vm::jni::native_registration_impl::RegisteredNative;
use crate::vm::system_native::dispatcher::builtin_call::BuiltinNative;
use crate::vm::system_native::dispatcher::builtin_natives::find_builtin_native;
use crate::vm::system_native::dispatcher::cif_cache::{get_cif, SafeCif};
use jdescriptor::MethodDescriptor;
use once_cell::sync::OnceCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

/// What `registered` holds for a method that `RegisterNatives` bound nothing to.
const UNBOUND: u64 = 0;
/// What it holds for a method bound to no function. No function is at this address.
const UNLINKED: u64 = 1;

/// What the calls of one native method have in common. There is one of these for each native
/// method that was called or bound, and it lives as long as the method does.
#[derive(Debug)]
pub(crate) struct NativeCall {
    /// The function of the VM's own for the method, if it has one.
    builtin: Option<BuiltinNative>,
    /// What `RegisterNatives` bound to the method: [`UNBOUND`], [`UNLINKED`], or the address of
    /// a function. It is read for every call, and written when native code binds the method.
    registered: AtomicU64,
    /// The function a loaded library has for the method, once it was found there. A library
    /// stays loaded, and so does its function.
    library: OnceLock<i64>,
    /// How a function of the method is called, by its descriptor: made for the first call.
    cif: OnceCell<Arc<SafeCif>>,
    /// The `java.lang.Class` of the class that declares the method, which a static method is
    /// handed and a library is found by. The class has it for good.
    clazz: OnceCell<i32>,
}

impl NativeCall {
    /// Of the method `name_signature`, its name and its descriptor with a colon between, that
    /// the class `class_name` declares.
    pub(crate) fn new(class_name: &str, name_signature: &str) -> Self {
        Self {
            builtin: find_builtin_native(&format!("{class_name}:{name_signature}")),
            registered: AtomicU64::new(UNBOUND),
            library: OnceLock::new(),
            cif: OnceCell::new(),
            clazz: OnceCell::new(),
        }
    }

    /// The function of the VM's own for the method, if it has one.
    pub(crate) fn builtin(&self) -> Option<BuiltinNative> {
        self.builtin
    }

    /// What `RegisterNatives` bound to the method, `None` if nothing.
    pub(crate) fn registered(&self) -> Option<RegisteredNative> {
        match self.registered.load(Ordering::Acquire) {
            UNBOUND => None,
            UNLINKED => Some(RegisteredNative::Unlinked),
            address => Some(RegisteredNative::Function(address as i64)),
        }
    }

    /// Binds the method as `RegisterNatives` asks. The next call of it goes by that.
    pub(crate) fn register(&self, binding: RegisteredNative) {
        let registered = match binding {
            RegisteredNative::Function(address) => address as u64,
            RegisteredNative::Unlinked => UNLINKED,
        };
        self.registered.store(registered, Ordering::Release);
    }

    /// Takes back what `RegisterNatives` bound to the method.
    pub(crate) fn unregister(&self) {
        self.registered.store(UNBOUND, Ordering::Release);
    }

    /// The function a loaded library was found to have for the method, `None` if none was yet.
    pub(crate) fn library(&self) -> Option<i64> {
        self.library.get().copied()
    }

    /// Keeps `address` as the function a loaded library has for the method, and returns what is
    /// kept: that of the first thread to find it, as they all find the same.
    pub(crate) fn keep_library(&self, address: i64) -> i64 {
        *self.library.get_or_init(|| address)
    }

    /// How a function of the method is called: by `descriptor`, which is the method's.
    pub(super) fn cif(&self, descriptor: &MethodDescriptor) -> Result<&SafeCif> {
        self.cif
            .get_or_try_init(|| get_cif(descriptor))
            .map(Arc::as_ref)
    }

    /// The `java.lang.Class` of `class_name`, which is the class that declares the method.
    pub(crate) fn clazz(&self, class_name: &str) -> Result<i32> {
        self.clazz
            .get_or_try_init(|| clazz_ref(class_name))
            .copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_know_a_native_of_the_vms_own_by_its_class_and_signature() {
        let nano_time = NativeCall::new("java/lang/System", "nanoTime:()J");
        assert!(nano_time.builtin().is_some());
        // by the class that declares it, and by the whole of its descriptor
        assert!(NativeCall::new("java/lang/Runtime", "nanoTime:()J")
            .builtin()
            .is_none());
        assert!(NativeCall::new("java/lang/System", "nanoTime:()I")
            .builtin()
            .is_none());
        assert!(NativeCall::new("Test", "of:(I)I").builtin().is_none());
    }

    #[test]
    fn should_keep_what_register_natives_bound_until_it_is_taken_back() {
        let native = NativeCall::new("Test", "of:(I)I");
        assert!(native.registered().is_none());

        native.register(RegisteredNative::Function(0x7000_1234));
        assert!(matches!(
            native.registered(),
            Some(RegisteredNative::Function(0x7000_1234))
        ));
        // bound again, to another function and to none
        native.register(RegisteredNative::Function(0x7000_5678));
        assert!(matches!(
            native.registered(),
            Some(RegisteredNative::Function(0x7000_5678))
        ));
        native.register(RegisteredNative::Unlinked);
        assert!(matches!(
            native.registered(),
            Some(RegisteredNative::Unlinked)
        ));

        native.unregister();
        assert!(native.registered().is_none());
    }

    /// A binding is apart from what else is kept: it takes nothing of that with it when it goes.
    #[test]
    fn should_keep_the_function_of_a_library_whatever_is_bound() {
        let native = NativeCall::new("Test", "of:(I)I");
        assert_eq!(native.library(), None);
        assert_eq!(native.keep_library(0x7000_1234), 0x7000_1234);
        // the first one found stays
        assert_eq!(native.keep_library(0x7000_5678), 0x7000_1234);

        native.register(RegisteredNative::Function(0x7000_9abc));
        native.unregister();
        assert_eq!(native.library(), Some(0x7000_1234));
    }

    #[test]
    fn should_make_how_a_function_is_called_once() {
        let native = NativeCall::new("Test", "of:(IJ)D");
        let descriptor: MethodDescriptor = "(IJ)D".parse().unwrap();
        let first: *const SafeCif = native.cif(&descriptor).unwrap();
        let second: *const SafeCif = native.cif(&descriptor).unwrap();
        assert!(std::ptr::eq(first, second));
    }
}
