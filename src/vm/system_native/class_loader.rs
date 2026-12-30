use crate::vm::assertions::{java_assertions, AssertionOption};
use crate::vm::error::Result;
use crate::vm::execution_engine::static_init::StaticInit;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::{clazz_ref, klass, vec_to_i64};
use crate::vm::method_area::known_field::KnownField;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::method_area::with_method_area;
use crate::vm::method_area::primitives_helper::PRIMITIVE_TYPE_BY_CODE;
use crate::vm::system_native::string::get_utf8_string_by_ref;
use std::sync::atomic::{AtomicU32, Ordering};
use tracing::trace;

pub(crate) const SYNTH_CLASS_DELIM: char = '#';
static COUNTER: AtomicU32 = AtomicU32::new(1);

/// The flag of `defineClass0` that asks for a hidden class (`Lookup.ClassOption`, as
/// `MethodHandleNatives.Constants.HIDDEN_CLASS`).
const HIDDEN_CLASS: i32 = 0x2;

/// The flag of `defineClass0` that puts the new class in the nest of the class that defines it
/// (`Lookup.ClassOption.NESTMATE`, as `MethodHandleNatives.Constants.NESTMATE_CLASS`).
const NESTMATE_CLASS: i32 = 0x1;

static MODULE_OF_A_CLASS: KnownField = KnownField::new("java/lang/Class", "module");

/// `java/lang/ClassLoader:registerNatives:()V`
pub(crate) fn register_natives() -> Result<()> {
    Ok(()) // todo: implement me
}

const ASSERTION_STATUS_DIRECTIVES: &str = "java/lang/AssertionStatusDirectives";

/// `java/lang/ClassLoader:retrieveDirectives:()Ljava/lang/AssertionStatusDirectives;`
///
/// The `-ea`/`-da` options, which a class loader takes over once a program changes its assertion
/// status (e.g. `ClassLoader.setPackageAssertionStatus`). As in HotSpot, the options keep their
/// command-line order, so later ones override earlier ones, and names use dots.
pub(crate) fn retrieve_directives() -> Result<i32> {
    StaticInit::initialize(ASSERTION_STATUS_DIRECTIVES)?;
    let directives = with_method_area(|method_area| {
        method_area.create_instance_with_default_fields(ASSERTION_STATUS_DIRECTIVES)
    })?;
    let directives_ref = HEAP.create_instance(directives);

    let assertions = java_assertions();
    let (packages, package_enabled) = to_java_arrays(assertions.packages())?;
    let (classes, class_enabled) = to_java_arrays(assertions.classes())?;
    let fields = [
        ("packages", packages),
        ("packageEnabled", package_enabled),
        ("classes", classes),
        ("classEnabled", class_enabled),
        ("deflt", assertions.user_default() as i32),
    ];
    for (name, value) in fields {
        HEAP.set_object_field_value(
            directives_ref,
            ASSERTION_STATUS_DIRECTIVES,
            name,
            vec![value],
        )?;
    }
    Ok(directives_ref)
}

/// The parallel `String[]` names and `boolean[]` statuses of `options`.
fn to_java_arrays(options: &[AssertionOption]) -> Result<(i32, i32)> {
    let names = options
        .iter()
        .map(|option| StringPoolHelper::get_string(&option.name.replace('/', ".")))
        .collect::<Result<Vec<_>>>()?;
    let enabled = options
        .iter()
        .map(|option| option.enabled as i32)
        .collect::<Vec<_>>();
    Ok((
        HEAP.create_array_with_values("[Ljava/lang/String;", &names),
        HEAP.create_array_with_values("[Z", &enabled),
    ))
}

/// `java/lang/ClassLoader:defineClass0:(Ljava/lang/ClassLoader;Ljava/lang/Class;Ljava/lang/String;[BIILjava/security/ProtectionDomain;ZILjava/lang/Object;)Ljava/lang/Class;`
///
/// The class is defined next to the class `lookup_ref` mirrors: in its package, and so in its
/// module, which the new class is given. With the flags for it, the class is a hidden one, and
/// in the nest of that class.
pub(crate) fn define_class0(
    class_loader_ref: i32,
    lookup_ref: i32,
    name_ref: i32,
    buf_ref: i32,
    off: i32,
    len: i32,
    _protection_domain_ref: i32,
    _initialize: bool,
    flags: i32,
    _class_data_ref: i32,
) -> Result<i32> {
    let name = format!(
        "{}{SYNTH_CLASS_DELIM}0x{:016X}",
        get_utf8_string_by_ref(name_ref)?,
        increment_counter()
    );
    let buf = HEAP.get_entire_array(buf_ref)?;

    let vec = buf.get_entire_value();
    let byte_code: Vec<_> = vec
        .iter()
        .skip(off as usize)
        .take(len as usize)
        .map(|v| v[0] as u8)
        .collect();

    let hidden = flags & HIDDEN_CLASS != 0;
    let nest_host = match flags & NESTMATE_CLASS {
        0 => None,
        _ => Some(klass(lookup_ref)?.nest_host()?.to_string()),
    };
    let (internal_name, ..) = with_method_area(|method_area| {
        method_area.create_class_of(&name, &byte_code, class_loader_ref, hidden, nest_host)
    })?;

    let class_ref = clazz_ref(&internal_name)?;
    let module_ref = match lookup_ref {
        0 => 0,
        _ => MODULE_OF_A_CLASS.reference(lookup_ref)?,
    };
    if module_ref != 0 {
        HEAP.set_object_field_value(class_ref, "java/lang/Class", "module", vec![module_ref])?;
    }
    Ok(class_ref)
}

/// `java/lang/ClassLoader:defineClass1:(Ljava/lang/ClassLoader;Ljava/lang/String;[BIILjava/security/ProtectionDomain;Ljava/lang/String;)Ljava/lang/Class;`
pub(crate) fn define_class1(
    class_loader_ref: i32,
    name_ref: i32,
    buf_ref: i32,
    off: i32,
    len: i32,
    _protection_domain_ref: i32,
    _source_ref: i32,
) -> Result<i32> {
    let internal_name = get_utf8_string_by_ref(name_ref)?.replace(".", "/");
    let buf = HEAP.get_entire_array(buf_ref)?;

    let vec = buf.get_entire_value();
    let byte_code: Vec<_> = vec
        .iter()
        .skip(off as usize)
        .take(len as usize)
        .map(|v| v[0] as u8)
        .collect();

    let (name, ..) = with_method_area(|method_area| {
        method_area.create_metaclass(&internal_name, &byte_code, class_loader_ref)
    })?;

    clazz_ref(&name)
}

/// `java/lang/ClassLoader:defineClass2:(Ljava/lang/ClassLoader;Ljava/lang/String;Ljava/nio/ByteBuffer;IILjava/security/ProtectionDomain;Ljava/lang/String;)Ljava/lang/Class;`
pub(crate) fn define_class2(
    class_loader_ref: i32,
    name_ref: i32,
    nio_byte_buf_ref: i32,
    off: i32,
    len: i32,
    _protection_domain_ref: i32,
    _source_ref: i32,
) -> Result<i32> {
    let internal_name = get_utf8_string_by_ref(name_ref)?.replace(".", "/");
    let instance_name = HEAP.get_instance_name(nio_byte_buf_ref)?;
    let addr = HEAP.get_object_field_value(nio_byte_buf_ref, &instance_name, "address")?;
    let addr = vec_to_i64(&addr);

    let addr = addr as usize as *const u8;
    if addr.is_null() {
        return Err(crate::vm::error::Error::new_execution(
            "ByteBuffer address is null",
        ));
    }
    let byte_code = unsafe { std::slice::from_raw_parts(addr.add(off as usize), len as usize) };

    let (name, ..) = with_method_area(|method_area| {
        method_area.create_metaclass(&internal_name, byte_code, class_loader_ref)
    })?;

    clazz_ref(&name)
}

/// `java/lang/ClassLoader:findBootstrapClass:(Ljava/lang/String;)Ljava/lang/Class;`
pub(crate) fn find_bootstrap_class(name_ref: i32) -> Result<i32> {
    let name = get_utf8_string_by_ref(name_ref)?;
    let internal_name = &name.replace('.', "/");

    let opt_klass = with_method_area(|a| {
        let class_file_path = format!("{internal_name}.class");
        if a.modules_mapping().contains_key(&class_file_path) {
            Some(a.load_class_file(internal_name))
        } else if class_file_path.starts_with("java/") {
            // Try file-based loading for patched java.* classes (e.g. compiled with --patch-module java.base=.)
            // This is needed for hacky tests should_support_bootstrap_method_invoker, should_support_string_concat_helper, should_support_system_get_constant_pool
            // which operates with Test classes from java.lang.* package
            match a.load_class_file(internal_name) {
                Ok(klass) => Some(Ok(klass)),
                Err(e) => {
                    trace!(
                        "find_bootstrap_class: could not load patched class {internal_name}: {e}"
                    );
                    None
                }
            }
        } else {
            None
        }
    });
    if let Some(klass) = opt_klass {
        CLASSES.insert_klass(klass?, None)?;
    }

    loaded_class(internal_name)
}

/// `java/lang/ClassLoader:findLoadedClass0:(Ljava/lang/String;)Ljava/lang/Class;`
pub(crate) fn find_loaded_class0(_this: i32, name_ref: i32) -> Result<i32> {
    let name = get_utf8_string_by_ref(name_ref)?;
    let internal_name = &name.replace('.', "/");
    loaded_class(internal_name)
}

/// The mirror of the class `internal_name` if the VM has loaded it, or null.
///
/// The VM has the classes of the primitive types by their letters, `I` for `int`, but no loader
/// has a class of such a name.
fn loaded_class(internal_name: &str) -> Result<i32> {
    let primitive = PRIMITIVE_TYPE_BY_CODE.contains_key(internal_name);
    if primitive || !CLASSES.is_loaded(internal_name) {
        return Ok(0);
    }
    clazz_ref(internal_name)
}

fn increment_counter() -> u32 {
    COUNTER.fetch_add(1, Ordering::SeqCst)
}
