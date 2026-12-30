use crate::vm::assertions::java_assertions;
use crate::vm::error::{Error, Result};
use crate::vm::exception::pending_helpers::{
    set_pending_class_not_found_exception, set_pending_null_pointer_exception,
};
use crate::vm::execution_engine::executor::Executor;
use crate::vm::execution_engine::static_init::StaticInit;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::{clazz_ref, klass};
use crate::vm::method_area::asking_loader::for_class;
use crate::vm::method_area::instance_checker::InstanceChecker;
use crate::vm::method_area::java_class::JavaClass;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::primitives_helper::{PRIMITIVE_CODE_BY_TYPE, PRIMITIVE_TYPE_BY_CODE};
use crate::vm::method_area::raw_attributes::RecordComponent;
use crate::vm::system_native::class_loader::bootstrap_class;
use crate::vm::system_native::constant_pool::CONSTANT_POOL_OOP;
use crate::vm::system_native::string::get_utf8_string_by_ref;
use jclassmodel::modifiers::ClassModifier;
use jclassmodel::{ClassFileVersion, ConstantPoolLookup};

const PUBLIC: u16 = 0x00000001;

/// `java.lang.Class.getSuperclass()Ljava/lang/Class;`
pub(crate) fn get_superclass(class_ref: i32) -> Result<i32> {
    let klass = klass(class_ref)?;
    let parent = if !klass.is_interface() {
        klass.parent().clone()
    } else {
        None
    };

    parent
        .map(|parent_name| clazz_ref(&parent_name))
        .unwrap_or(Ok(0))
}

/// `java.lang.Class.getPrimitiveClass(Ljava/lang/String;)Ljava/lang/Class;`
pub(crate) fn get_primitive_class(string_ref: i32) -> Result<i32> {
    let string_content = get_utf8_string_by_ref(string_ref)?;
    let mapped_class_name = map_primitive_class(&string_content)?;

    clazz_ref(mapped_class_name)
}
fn map_primitive_class(primitive_type: &str) -> Result<&str> {
    let matched = PRIMITIVE_CODE_BY_TYPE.get(primitive_type).ok_or_else(|| {
        Error::new_execution(&format!("Unsupported primitive type: {primitive_type}"))
    })?;

    Ok(matched)
}

/// `java.lang.Class.desiredAssertionStatus0(Ljava/lang/Class)Z`
///
/// Whether the `-ea`/`-da`/`-esa`/`-dsa` options enable assertions for the class, which counts as
/// a system class when the bootstrap class loader loaded it. Never for primitive and array classes.
pub(crate) fn desired_assertion_status0(class_ref: i32) -> Result<bool> {
    let klass = klass(class_ref)?;
    let name = klass.this_class_name();
    if name.starts_with('[') || PRIMITIVE_TYPE_BY_CODE.contains_key(name.as_str()) {
        return Ok(false);
    }
    let class_loader_ref =
        HEAP.get_object_field_value(class_ref, "java/lang/Class", "classLoader")?[0];
    Ok(java_assertions().enabled(name, class_loader_ref == 0))
}

/// `java.lang.Class.initClassName()Ljava/lang/String;`
///
/// Returns the class name for the given class reference.
/// Updates Class.name field in the heap.
pub(crate) fn init_class_name(class_ref: i32) -> Result<i32> {
    let klass = klass(class_ref)?;
    let class_name = klass.external_name();
    let string_ref = StringPoolHelper::get_string(class_name)?;

    HEAP.set_object_field_value(class_ref, "java/lang/Class", "name", vec![string_ref])?;

    Ok(string_ref)
}

/// `java.lang.Class.forName0(Ljava/lang/String;ZLjava/lang/ClassLoader;Ljava/lang/Class;)Ljava/lang/Class;`
/// (JDK 25)
pub(crate) fn for_name0_with_caller(
    name_ref: i32,
    initialize: bool,
    loader_ref: i32,
    _caller_ref: i32,
) -> Result<i32> {
    for_name0(name_ref, initialize, loader_ref)
}

/// `java.lang.Class.forName0(Ljava/lang/String;ZLjava/lang/ClassLoader;)Ljava/lang/Class;` (JDK 26+)
///
/// Finds the class of a name by a class loader, as `Class.forName` asks: the name of a class
/// with dots between its parts, or the name of a class of arrays as `Class.getName` gives
/// it, `[I` or `[Ljava.lang.String;`.
///
/// A class loader loads no class of arrays. The VM makes that one itself, once the loader has
/// found the class of its elements, which is not initialized for it. An array of primitives
/// needs no loader at all.
///
/// A name that is none is refused with a `ClassNotFoundException`, in the words of the
/// reference JVM: a name with a slash as it is, and any other that is no name of a class
/// ([`Named::of`]) as it is with slashes for its dots. So is the name of a class that is not
/// found, unless its loader threw: that exception goes to the caller as it is.
pub(crate) fn for_name0(name_ref: i32, initialize: bool, loader_ref: i32) -> Result<i32> {
    // JDK 25 gives the native what it was given, also no name at all. From JDK 26 on the Java
    // code of `Class.forName` looks at the name first, and throws this exception itself.
    if name_ref == 0 {
        set_pending_null_pointer_exception()?;
        return Ok(0);
    }
    let name = get_utf8_string_by_ref(name_ref)?;
    if name.contains('/') {
        set_pending_class_not_found_exception(&name)?;
        return Ok(0);
    }
    let internal_name = name.replace('.', "/");
    let Some(named) = Named::of(&internal_name) else {
        set_pending_class_not_found_exception(&internal_name)?;
        return Ok(0);
    };

    match named {
        Named::Class => {
            let Some(reflection_ref) = find_class(&internal_name, name_ref, loader_ref)? else {
                set_pending_class_not_found_exception(&internal_name)?;
                return Ok(0);
            };
            if initialize {
                StaticInit::initialize(&internal_name)?;
            }
            Ok(reflection_ref)
        }
        Named::ArrayOfPrimitives => clazz_ref(&internal_name),
        Named::ArrayOf(element) => {
            let element_name_ref = match loader_ref {
                0 => 0,
                _ => StringPoolHelper::create_string(&element.replace('/', "."))?,
            };
            if find_class(element, element_name_ref, loader_ref)?.is_none() {
                set_pending_class_not_found_exception(&internal_name)?;
                return Ok(0);
            }
            clazz_ref(&internal_name)
        }
    }
}

/// The mirror of the class `internal_name`, found by the class loader `loader_ref`, or by the
/// VM itself where that is null: the bootstrap loader. `name_ref` is the name with dots, as a
/// loader takes it.
///
/// `None` if the class is not found: by the VM, or by a loader that returned null or a class of
/// another name. What a loader throws is the error, whatever it is: most loaders tell of a
/// class they did not find by a `ClassNotFoundException` of their own.
///
/// The VM has the classes of the primitive types by their letters, `I` for `int`: no class is
/// found by such a name, as none is by `int`.
fn find_class(internal_name: &str, name_ref: i32, loader_ref: i32) -> Result<Option<i32>> {
    let primitive = PRIMITIVE_TYPE_BY_CODE.contains_key(internal_name);
    if loader_ref == 0 {
        let found = bootstrap_class(internal_name)?;
        return Ok(Some(found).filter(|found| *found != 0 && !primitive));
    }
    let returned = Executor::invoke_virtual_method(
        "loadClass:(Ljava/lang/String;)Ljava/lang/Class;",
        loader_ref,
        &[name_ref.into()],
    )?;
    let mirror_ref = returned.first().copied().unwrap_or(0);
    if mirror_ref == 0 || klass(mirror_ref)?.this_class_name() != internal_name {
        return Ok(None);
    }
    Ok(Some(mirror_ref))
}

/// What a name that `Class.forName` takes is the name of, with slashes for its dots.
#[derive(Debug, PartialEq, Eq)]
enum Named<'a> {
    /// A class or an interface.
    Class,
    /// A class of arrays whose innermost elements are of a primitive type: `[I`, `[[D`.
    ArrayOfPrimitives,
    /// A class of arrays whose innermost elements are of the class of this name:
    /// `java/lang/String` for `[[Ljava/lang/String;`.
    ArrayOf(&'a str),
}

impl<'a> Named<'a> {
    /// What `internal_name` names, or `None` if it is no name of a class, as the native of the
    /// JDK tells (`verifyClassname`):
    ///
    /// - the name of a class has parts with a slash between them. It has no `[`, no `;` and no
    ///   dot, and it is not empty;
    /// - the name of a class of arrays is `[`, 255 times at the most, and then the letter of
    ///   a primitive type that is not `void`, or `L`, the name of a class and `;`.
    fn of(internal_name: &'a str) -> Option<Self> {
        if !internal_name.starts_with('[') {
            return is_qualified_name(internal_name).then_some(Self::Class);
        }
        let element = internal_name.trim_start_matches('[');
        if internal_name.len() - element.len() > MAX_ARRAY_DIMENSIONS {
            return None;
        }
        match element.as_bytes() {
            [b'Z' | b'B' | b'C' | b'S' | b'I' | b'F' | b'J' | b'D'] => {
                Some(Self::ArrayOfPrimitives)
            }
            [b'L', .., b';'] => {
                let class_name = &element[1..element.len() - 1];
                is_qualified_name(class_name).then_some(Self::ArrayOf(class_name))
            }
            _ => None,
        }
    }
}

/// The most dimensions an array has (JVMS §4.4.1).
const MAX_ARRAY_DIMENSIONS: usize = 255;

/// Whether `name` can be the name of a class, with slashes between its parts: it is not empty,
/// it has none of the characters that a descriptor is made with, `[`, `;` and `.`, and no
/// slash at its start or after another one.
fn is_qualified_name(name: &str) -> bool {
    let mut last = None;
    for character in name.chars() {
        match character {
            '[' | ';' | '.' => return false,
            '/' if matches!(last, None | Some('/')) => return false,
            _ => {}
        }
        last = Some(character);
    }
    last.is_some()
}

/// `java.lang.Class.registerNatives()V`
pub(crate) fn register_natives() -> Result<()> {
    // todo implement me
    Ok(())
}

/// `java.lang.Class.getInterfaces0()[Ljava/lang/Class;`
pub(crate) fn get_interfaces0(class_ref: i32) -> Result<i32> {
    let klass = klass(class_ref)?;
    let interfaces = klass.interfaces();

    let interface_refs = interfaces
        .iter()
        .map(|interface| clazz_ref(interface))
        .collect::<Result<Vec<i32>>>()?;

    let result_ref = HEAP.create_array_with_values("[Ljava/lang/Class;", &interface_refs);
    Ok(result_ref)
}

/// `java.lang.Class.getPermittedSubclasses0()[Ljava/lang/Class;`
pub(crate) fn get_permitted_subclasses0(class_ref: i32) -> Result<i32> {
    let klass = klass(class_ref)?;
    let Some(subclasses) = klass
        .attributes()
        .get_permitted_subclasses(klass.constant_pool())?
    else {
        // not sealed
        return Ok(0);
    };

    // As in HotSpot, a permitted subclass that fails to load is left out rather than failing the
    // call, and so is one that names an array class
    let subclass_refs = subclasses
        .iter()
        .filter(|subclass| !subclass.starts_with('['))
        .filter_map(|subclass| clazz_ref(subclass).ok())
        .collect::<Vec<_>>();

    Ok(HEAP.create_array_with_values("[Ljava/lang/Class;", &subclass_refs))
}

/// `java.lang.Class.getDeclaringClass0()Ljava/lang/Class;`
pub(crate) fn get_declaring_class0(class_ref: i32) -> Result<i32> {
    let klass = klass(class_ref)?;
    let declaring_class_ref = klass
        .declaring_class()
        .as_ref()
        .map(|declaring_class| for_class(klass.this_class_name(), || clazz_ref(declaring_class)))
        .unwrap_or(Ok(0));

    declaring_class_ref
}

/// `java.lang.Class.getDeclaredFields0(Z)[Ljava/lang/reflect/Field;`
pub(crate) fn get_declared_fields0(class_ref: i32, public_only: bool) -> Result<i32> {
    let klass = klass(class_ref)?;

    let fields_info = klass.get_fields_info();
    let fields_info_ref = fields_info
        .iter()
        .filter_map(|field_info| {
            if public_only && (field_info.flags() & PUBLIC) == 0 {
                return None; // Skip non-public fields
            }

            Some(field_info.reflection_ref())
        })
        .collect::<Result<Vec<_>>>()?;

    let result_ref = HEAP.create_array_with_values("[Ljava/lang/reflect/Field;", &fields_info_ref);

    Ok(result_ref)
}

/// `java.lang.Class.getDeclaredMethods0(Z)[Ljava/lang/reflect/Method;`
pub(crate) fn get_declared_methods0(class_ref: i32, public_only: bool) -> Result<i32> {
    let klass = klass(class_ref)?;

    let method_refs = klass
        .get_methods()
        .filter_map(|(_, java_method)| {
            if (java_method.name() == "<init>") || (java_method.name() == "<clinit>") {
                return None; // Skip constructors and static initializers
            }

            if public_only && (java_method.access_flags() as u16 & PUBLIC) == 0 {
                return None; // Skip non-public methods
            }

            Some(java_method.reflection_ref())
        })
        .collect::<Result<Vec<_>>>()?;

    let result_ref = HEAP.create_array_with_values("[Ljava/lang/reflect/Method;", &method_refs);
    Ok(result_ref)
}

/// `java.lang.Class.getDeclaredConstructors0(Z)[Ljava/lang/reflect/Constructor;`
pub(crate) fn get_declared_constructors0(class_ref: i32, public_only: bool) -> Result<i32> {
    let klass = klass(class_ref)?;
    let method_refs = klass
        .get_methods()
        .filter(|(_, java_method)| java_method.name() == "<init>")
        .filter(|(_, java_method)| {
            !public_only || (java_method.access_flags() as u16 & PUBLIC) != 0
        })
        .map(|(_, java_method)| java_method.reflection_ref())
        .collect::<Result<Vec<_>>>()?;

    let result_ref =
        HEAP.create_array_with_values("[Ljava/lang/reflect/Constructor;", &method_refs);
    Ok(result_ref)
}

/// `java.lang.Class.getEnclosingMethod0()[Ljava/lang/Object;`
pub(crate) fn get_enclosing_method0(class_ref: i32) -> Result<i32> {
    let klass = klass(class_ref)?;
    let Some(enclosing_method) = klass.enclosing_method() else {
        return Ok(0);
    };

    let class_name_ref = for_class(klass.this_class_name(), || {
        clazz_ref(&enclosing_method.class_name)
    })?;

    // JVMS §4.7.7 allows the attribute to name an enclosing class without an enclosing method,
    // for a class declared in an initializer. `Class.EnclosingMethodInfo` accepts a null name and
    // descriptor (they must be null together), and `getEnclosingClass()` still reads element 0, so
    // the enclosing class has to be reported even when there is no method to go with it.
    let (name_ref, descriptor_ref) = match &enclosing_method.method {
        Some(method) => (
            StringPoolHelper::get_string(&method.name)?,
            StringPoolHelper::get_string(&method.descriptor)?,
        ),
        None => (0, 0),
    };

    let array_ref = HEAP.create_array_with_values(
        "[Ljava/lang/reflect/Method;",
        &[class_name_ref, name_ref, descriptor_ref],
    );
    Ok(array_ref) // new Object[] {class_name, name, descriptor}
}

/// `java.lang.Class.getRawAnnotations()[B`
pub(crate) fn get_raw_annotations(class_ref: i32) -> Result<i32> {
    let klass = klass(class_ref)?;
    let annotations_ref = klass
        .annotations_raw()
        .as_ref()
        .map(|annotations_raw| HEAP.create_byte_array(annotations_raw))
        .unwrap_or(0);

    Ok(annotations_ref)
}

/// `java.lang.Class.getGenericSignature0()Ljava/lang/String;`
pub(crate) fn get_generic_signature0(class_ref: i32) -> Result<i32> {
    let klass = klass(class_ref)?;

    // `null` when the declaration uses no generics, which is also what a primitive or an array
    // class answers
    match klass.signature() {
        Some(signature) => StringPoolHelper::get_string(signature),
        None => Ok(0),
    }
}

/// `java.lang.Class.getSimpleBinaryName0()Ljava/lang/String;`
pub(crate) fn get_simple_binary_name0(class_ref: i32) -> Result<i32> {
    let klass = klass(class_ref)?;

    let string_ref = klass
        .this_class_name()
        .rsplit_once('$')
        .map(|(_, last_token)| last_token)
        .filter(|s| s.parse::<u64>().is_err())
        .map(StringPoolHelper::get_string)
        .unwrap_or(Ok(0));
    string_ref
}

/// `java.lang.Class.isAssignableFrom(Ljava/lang/Class;)Z`
pub(crate) fn is_assignable_from(
    assignable_class_ref: i32,
    assignee_class_ref: i32,
) -> Result<bool> {
    let assignable = klass(assignable_class_ref)?;
    let assignee = klass(assignee_class_ref)?;

    InstanceChecker::checkcast(assignee.this_class_name(), assignable.this_class_name())
}

/// `java.lang.Class.isHidden()Z`
///
/// A class of arrays of a hidden class is not hidden itself.
pub(crate) fn is_hidden(class_ref: i32) -> Result<bool> {
    Ok(klass(class_ref)?.is_hidden())
}

/// `java.lang.Class.isInstance(Ljava/lang/Object;)Z`
pub(crate) fn class_is_instance(this_class_ref: i32, obj_ref_to_check: i32) -> Result<bool> {
    if obj_ref_to_check == 0 {
        return Ok(false);
    }

    let klass = klass(this_class_ref)?;
    let class_name_to_check = HEAP.get_instance_name(obj_ref_to_check)?;

    InstanceChecker::checkcast(&class_name_to_check, klass.this_class_name())
}

/// `java.lang.Class.getConstantPool()Ljdk/internal/reflect/ConstantPool;`
pub(crate) fn get_constant_pool(clazz_ref: i32) -> Result<i32> {
    const NAME: &str = "jdk/internal/reflect/ConstantPool";
    let constant_pool_ref = Executor::invoke_default_constructor(NAME)?;
    HEAP.set_object_field_value(constant_pool_ref, NAME, CONSTANT_POOL_OOP, vec![clazz_ref])?;

    Ok(constant_pool_ref)
}

/// `java.lang.Class.getClassFileVersion0()I`
///
/// The minor version in the upper half and the major version in the lower one. A primitive type
/// has the latest version, which is the one the JDK compiles its own `java.lang.Object` for.
pub(crate) fn get_class_file_version0(class_ref: i32) -> Result<i32> {
    let version = match klass(class_ref)?.class_file_version() {
        Some(version) => Some(version),
        None => CLASSES.get("java/lang/Object")?.class_file_version(),
    };

    version
        .map(packed_version)
        .ok_or_else(|| Error::new_execution("java.lang.Object has no class file version"))
}

fn packed_version(version: ClassFileVersion) -> i32 {
    i32::from(version.minor) << u16::BITS | i32::from(version.major)
}

/// `java.lang.Class.getNestHost0()Ljava/lang/Class;`
pub(crate) fn get_nest_host0(class_ref: i32) -> Result<i32> {
    clazz_ref(klass(class_ref)?.nest_host()?)
}

/// `java.lang.Class.getNestMembers0()[Ljava/lang/Class;`
///
/// The host first, then the members in the order of its class file. As in HotSpot, a class that
/// is not there, or that has another host, is left out.
pub(crate) fn get_nest_members0(class_ref: i32) -> Result<i32> {
    let klass = klass(class_ref)?;
    let host_name = klass.nest_host()?;
    let host = CLASSES.get(host_name)?;

    let mut member_refs = vec![host.mirror_clazz_ref()?];
    for member in host.nest_members()? {
        let Ok(member) = CLASSES.get(&member) else {
            continue;
        };
        if member.nest_host()? == host_name {
            member_refs.push(member.mirror_clazz_ref()?);
        }
    }
    Ok(HEAP.create_array_with_values("[Ljava/lang/Class;", &member_refs))
}

/// `java.lang.Class.isRecord0()Z`
pub(crate) fn is_record0(clazz_ref: i32) -> Result<bool> {
    let klass = klass(clazz_ref)?;
    let record = klass.record_components().is_some()
        && klass.class_modifiers().contains(ClassModifier::Final)
        && klass
            .parent()
            .as_ref()
            .is_some_and(|p| p == "java/lang/Record");
    Ok(record)
}

/// `java.lang.Class.getRecordComponents0()[Ljava/lang/reflect/RecordComponent;`
///
/// Null for a class without the attribute `Record`. The JDK asks only for a record.
pub(crate) fn get_record_components0(class_ref: i32) -> Result<i32> {
    let klass = klass(class_ref)?;
    let Some(components) = klass.record_components() else {
        return Ok(0);
    };

    let component_refs = components
        .iter()
        .map(|component| {
            for_class(klass.this_class_name(), || {
                new_record_component(class_ref, &klass, component)
            })
        })
        .collect::<Result<Vec<_>>>()?;

    Ok(HEAP.create_array_with_values("[Ljava/lang/reflect/RecordComponent;", &component_refs))
}

/// The class has no constructor that takes its fields: only the VM makes its instances.
fn new_record_component(
    class_ref: i32,
    klass: &JavaClass,
    component: &RecordComponent,
) -> Result<i32> {
    const CLASS: &str = "java/lang/reflect/RecordComponent";

    let utf8 = |index| {
        klass.constant_pool().get_utf8(index).ok_or_else(|| {
            Error::new_constant_pool(&format!("a record component has no text at {index}"))
        })
    };
    let name = utf8(component.name)?;
    let descriptor = utf8(component.descriptor)?;

    let component_ref = Executor::invoke_args_constructor(CLASS, "<init>:()V", &[], None)?;
    let set =
        |field, value: i32| HEAP.set_object_field_value(component_ref, CLASS, field, vec![value]);

    set("clazz", class_ref)?;
    set("name", StringPoolHelper::get_string(&name)?)?;
    set("type", clazz_ref(&descriptor)?)?;
    if let Some(signature) = component.signature {
        set(
            "signature",
            StringPoolHelper::get_string(&utf8(signature)?)?,
        )?;
    }
    if let Some(annotations) = &component.annotations {
        set("annotations", HEAP.create_byte_array(annotations))?;
    }
    if let Some(annotations) = &component.type_annotations {
        set("typeAnnotations", HEAP.create_byte_array(annotations))?;
    }
    let accessor = klass.get_methods().find(|(signature, method)| {
        **signature == format!("{name}:(){descriptor}") && !method.is_static()
    });
    if let Some((_, accessor)) = accessor {
        set("accessor", accessor.new_reflection_ref()?)?;
    }

    Ok(component_ref)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_pack_the_version_of_a_class_file_with_its_minor_part_above() {
        let packed = |major, minor| packed_version(ClassFileVersion { major, minor });

        assert_eq!(packed(69, 0), 69);
        // of Java 1.1
        assert_eq!(packed(45, 3), 0x3_002d);
        // with the features of a preview: the JDK shifts it back without a sign
        assert_eq!(packed(70, 0xffff), 0xffff_0046_u32 as i32);
    }

    #[test]
    fn should_tell_the_name_of_a_class_from_what_is_none() {
        for name in [
            "java/lang/String",
            "Main",
            "samples/Outer$Inner",
            "a/b/c/D",
            "I",
            "int",
            "V",
            "Lint",
            // characters that a name may have, as the JDK takes them
            "with space",
            " ",
            "a-b",
            "caf\u{e9}/Na\u{ef}ve",
            "trailing/",
        ] {
            assert_eq!(Named::of(name), Some(Named::Class), "{name:?}");
        }
        for name in [
            "",
            "/",
            "/java/lang/String",
            "java//lang/String",
            "java.lang.String",
            "java/lang/String;",
            "Ljava/lang/String;",
            "java/lang/String[]",
            "int[]",
            "a[b",
            " [I",
        ] {
            assert_eq!(Named::of(name), None, "{name:?}");
        }
    }

    #[test]
    fn should_tell_the_name_of_a_class_of_arrays_and_the_class_of_its_elements() {
        for name in [
            "[Z", "[B", "[C", "[S", "[I", "[F", "[J", "[D", "[[I", "[[[[J",
        ] {
            assert_eq!(Named::of(name), Some(Named::ArrayOfPrimitives), "{name}");
        }
        assert_eq!(
            Named::of("[Ljava/lang/String;"),
            Some(Named::ArrayOf("java/lang/String"))
        );
        assert_eq!(
            Named::of("[[[Lsamples/Outer$Inner;"),
            Some(Named::ArrayOf("samples/Outer$Inner"))
        );
        // the name of a class that is named like a primitive type
        assert_eq!(Named::of("[LI;"), Some(Named::ArrayOf("I")));
        assert_eq!(Named::of("[Lint;"), Some(Named::ArrayOf("int")));
    }

    #[test]
    fn should_tell_no_class_of_arrays_by_a_name_that_is_no_descriptor() {
        for name in [
            "[",
            "[[",
            "[L",
            "[L;",
            "[Ljava/lang/String",
            "[java/lang/String;",
            "[Ljava/lang/String;;",
            "[Ljava/lang/String;x",
            "[L/java/lang/String;",
            "[Ljava//lang/String;",
            "[Ljava.lang.String;",
            "[L[I;",
            "[X",
            "[V",
            "[[V",
            "[II",
            "[I;",
            "[i",
            "[I ",
            "[I[",
        ] {
            assert_eq!(Named::of(name), None, "{name:?}");
        }
    }

    #[test]
    fn should_tell_no_class_of_arrays_of_more_dimensions_than_an_array_can_have() {
        let of_255 = format!("{}I", "[".repeat(255));
        assert_eq!(Named::of(&of_255), Some(Named::ArrayOfPrimitives));
        let of_256 = format!("{}I", "[".repeat(256));
        assert_eq!(Named::of(&of_256), None);

        let of_255 = format!("{}Ljava/lang/Object;", "[".repeat(255));
        assert_eq!(Named::of(&of_255), Some(Named::ArrayOf("java/lang/Object")));
        let of_256 = format!("{}Ljava/lang/Object;", "[".repeat(256));
        assert_eq!(Named::of(&of_256), None);
    }
}
