use crate::vm::error::{Error, Result};
use crate::vm::exception::pending_helpers::set_pending_no_such_field_error;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::{decorate, klass};
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::lookup::{
    lookup_for_instance_field, lookup_for_static_field_by_descriptor,
};
use crate::vm::system_native::method_handle_natives::member_name::{
    set_reference_kind, MemberName,
};
use crate::vm::system_native::method_handle_natives::method_type::MethodType;
use crate::vm::system_native::method_handle_natives::resolved_method_name::ResolvedMethodName;
use crate::vm::system_native::method_handle_natives::types::ReferenceKind;
use crate::vm::system_native::method_handle_natives::types::ReferenceKind::*;
use crate::vm::system_native::string::get_utf8_string_by_ref;
use jclassmodel::modifiers::MethodModifier;
use jdescriptor::TypeDescriptor;
use std::sync::Arc;

pub fn resolve(
    member_name_ref: i32,
    _caller_class_ref: i32,
    _lookup_mode: i32,
    speculative_resolve: bool,
) -> Result<i32> {
    let mut member_name = MemberName::new(member_name_ref)?;
    let reference_kind = member_name.reference_kind();
    match reference_kind {
        REF_invokeVirtual | REF_invokeStatic | REF_invokeSpecial | REF_newInvokeSpecial
        | REF_invokeInterface => resolve_method(&mut member_name),
        REF_getField | REF_putField | REF_getStatic | REF_putStatic => {
            resolve_field(&mut member_name, speculative_resolve)
        }
    }
}

/// Sets MemberName.method instance of ResolvedMethodName with injected `long vmtarget` (which is a pointer to the target method's vtable (Method* in HotSpot)).
/// Also sets ResolvedMethodName.vmholder - the class that declares the resolved method.
///
/// The method is looked up in the named class and then in its superclasses, as the JVM resolves a
/// method (JVMS §5.4.3.3): `VarForm` resolves the access modes of a `VarHandle` this way, by the
/// handle's class, and a read-write handle inherits its modes that read from the read-only one.
fn resolve_method(member_name: &mut MemberName) -> Result<i32> {
    let type_obj_ref = member_name.type_obj_ref();
    let method_type = MethodType::new(type_obj_ref)?;
    let method_name = member_name.name();
    let ptype_names = method_type.ptype_names();
    let rtype_name = method_type.rtype_name();
    let full_method_signature = format!("{method_name}:{ptype_names}{rtype_name}");

    let named_class = CLASSES.get(member_name.class_name())?;
    let (declaring_class, method_index, method) =
        match named_class.get_method_full(&full_method_signature) {
            Some((method_index, method)) => (named_class, method_index, method),
            None => {
                // A superclass's method of the same signature only: one of its polymorphic ones,
                // such as `VarHandle.set`, which `get_method_full` would match by name, implements
                // none of a subclass's static access modes.
                let mut class_name = named_class.parent().clone();
                loop {
                    let Some(name) = class_name else {
                        return Ok(0); // return null-ref if method not found
                    };
                    let klass = CLASSES.get(&name)?;
                    let found = klass
                        .get_methods()
                        .enumerate()
                        .find(|(_, (signature, _))| **signature == full_method_signature)
                        .map(|(method_index, (_, method))| (method_index, Arc::clone(method)));
                    if let Some((method_index, method)) = found {
                        break (klass, method_index, method);
                    }
                    class_name = klass.parent().clone();
                }
            }
        };

    let current_flags = member_name.flags();
    let flags_to_enrich_with = method.access_flags();
    let enriched_flags = current_flags | flags_to_enrich_with;
    member_name.propagate_flags(enriched_flags)?;

    let reflection_ref = declaring_class.mirror_clazz_ref()?;
    // Like HotSpot, the class that declares the method becomes the `MemberName`'s class, which
    // `Lookup` checks access against.
    member_name.propagate_class(reflection_ref, declaring_class.this_class_name())?;

    let resolved_method_name =
        ResolvedMethodName::new_create_instance(reflection_ref, method_index as i64)?;
    member_name.propagate_method(resolved_method_name)?;

    Ok(member_name.member_name_ref())
}

/// Resolves a field's `MemberName` as HotSpot does: it finds the field of the `MemberName`'s name
/// and type in the named class, its superinterfaces or its superclasses, makes the class that
/// declares it the `MemberName`'s class, gives it the field's access flags, and its reference kind,
/// a static one for a static field. The JDK reads them all off the `MemberName`: the class to find
/// the field's offset by and to check access against, a `final` field gets a `VarHandle` that only
/// reads, a `volatile` one getters and setters that order their accesses, and a lookup that asked
/// for an instance field and found a static one, or the other way round, fails.
///
/// A field that is not found raises `NoSuchFieldError`, which the JDK turns into
/// `NoSuchFieldException`, unless the resolution is speculative, which only gives `null`.
fn resolve_field(member_name: &mut MemberName, speculative_resolve: bool) -> Result<i32> {
    let field_name = member_name.name().to_string();
    let field_type: TypeDescriptor = decorate(
        klass(member_name.type_obj_ref())?
            .this_class_name()
            .to_owned(),
    )
    .parse()?;
    let class_name = member_name.class_name().to_string();

    // A static field can be a superinterface's, an instance field only a superclass's. A field
    // of the kind asked for is looked for first.
    let instance_field = || {
        lookup_for_instance_field(&class_name, &field_name, &field_type)
            .map(|found| found.map(|class_name| (class_name, false)))
    };
    let static_field = || {
        lookup_for_static_field_by_descriptor(&class_name, &field_name, &field_type)
            .map(|found| found.map(|(class_name, _)| (class_name, true)))
    };
    let found = if matches!(member_name.reference_kind(), REF_getStatic | REF_putStatic) {
        static_field()?.map_or_else(instance_field, |found| Ok(Some(found)))?
    } else {
        instance_field()?.map_or_else(static_field, |found| Ok(Some(found)))?
    };

    let Some((declaring_class, is_static)) = found else {
        if !speculative_resolve {
            set_pending_no_such_field_error(&field_name)?;
        }
        return Ok(0);
    };

    let declaring_class = CLASSES.get(&declaring_class)?;
    let field_info = declaring_class.field_info(&field_name).ok_or_else(|| {
        Error::new_execution(&format!(
            "No field info for {}.{field_name}",
            declaring_class.this_class_name()
        ))
    })?;
    let reference_kind = match (member_name.reference_kind(), is_static) {
        (REF_getField | REF_getStatic, false) => REF_getField,
        (REF_putField | REF_putStatic, false) => REF_putField,
        (REF_getField | REF_getStatic, true) => REF_getStatic,
        (_, _) => REF_putStatic,
    };
    let flags = set_reference_kind(
        member_name.flags() | field_info.flags() as i32,
        reference_kind,
    );
    member_name.propagate_flags(flags)?;
    member_name.propagate_class(
        declaring_class.mirror_clazz_ref()?,
        declaring_class.this_class_name(),
    )?;

    Ok(member_name.member_name_ref())
}

/// Resolves MemberName instance based on `obj_ref` which is expected to be a `java/lang/reflect/Method`, `java/lang/reflect/Constructor`, or `java/lang/reflect/Field`.
/// It initializes the `vmtarget` and `vmindex` fields of the MemberName
pub(crate) fn member_name_init(member_name_ref: i32, obj_ref: i32) -> Result<()> {
    // MethodHandleNatives.Constants
    const MN_IS_METHOD: i32 = 0x00010000; // method (not constructor)
    const MN_IS_CONSTRUCTOR: i32 = 0x00020000; // constructor

    let obj_name = HEAP.get_instance_name(obj_ref)?;

    match obj_name.as_str() {
        "java/lang/reflect/Method" => {
            // fill in vmtarget, vmindex while we have Method ref in hand:
            let modifiers =
                HEAP.get_object_field_value(obj_ref, obj_name.as_str(), "modifiers")?[0];
            let method_flags = MethodModifier::from_bits_truncate(modifiers as u16);
            let clazz_ref = HEAP.get_object_field_value(obj_ref, obj_name.as_str(), "clazz")?[0];
            let kind = kind_of_a_method(method_flags, klass(clazz_ref)?.is_interface());
            init_from_method_or_constructor(member_name_ref, obj_ref, kind, MN_IS_METHOD)?;
        }
        "java/lang/reflect/Constructor" => {
            // fill in vmtarget, vmindex while we have Constructor ref in hand:
            init_from_method_or_constructor(
                member_name_ref,
                obj_ref,
                REF_newInvokeSpecial,
                MN_IS_CONSTRUCTOR,
            )?;
        }
        "java/lang/reflect/Field" => init_from_field(member_name_ref, obj_ref)?,
        _ => {
            return Err(Error::new_execution(&format!(
                "method_handle_natives_init_wrp: Unsupported object type: {obj_name}"
            )));
        }
    }

    Ok(())
}

/// How a method of the modifiers `flags` is called through a handle that is made of its
/// `Method`: a static one as `invokestatic` calls it; one that nothing can override, a private
/// or a final one, as it is; one of an interface by what the class of the object has for it,
/// as `invokeinterface` finds it; and any other as `invokevirtual` does.
fn kind_of_a_method(flags: MethodModifier, of_an_interface: bool) -> ReferenceKind {
    if flags.contains(MethodModifier::Static) {
        REF_invokeStatic
    } else if flags.intersects(MethodModifier::Private | MethodModifier::Final) {
        REF_invokeSpecial
    } else if of_an_interface {
        REF_invokeInterface
    } else {
        REF_invokeVirtual
    }
}

/// Makes `member_name_ref` the member name of the field that `field_ref` reflects, as
/// HotSpot's `init_field_MemberName` does: the class that declares the field, and the flags
/// of the field with the kind of a read of it, `getstatic` for a static field and
/// `getfield` for any other. The JDK fills in the name and the type itself, and makes the
/// kind that of a write where it wants a setter.
fn init_from_field(member_name_ref: i32, field_ref: i32) -> Result<()> {
    const FIELD: &str = "java/lang/reflect/Field";
    const STATIC: i32 = 0x0008;

    let clazz_ref = HEAP.get_object_field_value(field_ref, FIELD, "clazz")?[0];
    let name_ref = HEAP.get_object_field_value(field_ref, FIELD, "name")?[0];
    let modifiers = HEAP.get_object_field_value(field_ref, FIELD, "modifiers")?[0];
    let field_name = get_utf8_string_by_ref(name_ref)?;
    // what the class has of the field, with the flags that the VM adds to those it is
    // declared with
    let declared = klass(clazz_ref)?
        .field_info(&field_name)
        .map_or(modifiers & 0xffff, |field_info| field_info.flags() as i32);
    let flags = flags_of_a_field(declared, modifiers & STATIC != 0);

    HEAP.set_object_field_value(
        member_name_ref,
        "java/lang/invoke/MemberName",
        "clazz",
        vec![clazz_ref],
    )?;
    HEAP.set_object_field_value(
        member_name_ref,
        "java/lang/invoke/MemberName",
        "flags",
        vec![flags],
    )
}

/// The flags of the member name of a field with the flags `declared`, which is a static one
/// if `is_static` is set: that it is a field, and the kind of a read of it.
fn flags_of_a_field(declared: i32, is_static: bool) -> i32 {
    // MethodHandleNatives.Constants
    const MN_IS_FIELD: i32 = 0x00040000;

    let kind = match is_static {
        true => REF_getStatic,
        false => REF_getField,
    };
    set_reference_kind(declared | MN_IS_FIELD, kind)
}

fn init_from_method_or_constructor(
    member_name_ref: i32,
    obj_ref: i32,
    kind: ReferenceKind,
    internal_flag: i32,
) -> Result<()> {
    let obj_name = HEAP.get_instance_name(obj_ref)?;
    let clazz_ref = HEAP.get_object_field_value(obj_ref, obj_name.as_str(), "clazz")?[0];
    let modifiers = HEAP.get_object_field_value(obj_ref, obj_name.as_str(), "modifiers")?[0];
    let slot = HEAP.get_object_field_value(obj_ref, obj_name.as_str(), "slot")?[0];

    let resolved_method_name = ResolvedMethodName::new_create_instance(clazz_ref, slot as i64)?;
    resolved_method_name.propagate_all()?;
    let method_ref = resolved_method_name.resolved_method_name_ref();

    let enriched_with_kind = set_reference_kind(modifiers, kind);
    let enriched_with_internal_flags = enriched_with_kind | internal_flag;

    HEAP.set_object_field_value(
        member_name_ref,
        "java/lang/invoke/MemberName",
        "clazz",
        vec![clazz_ref],
    )?;
    HEAP.set_object_field_value(
        member_name_ref,
        "java/lang/invoke/MemberName",
        "flags",
        vec![enriched_with_internal_flags],
    )?;
    HEAP.set_object_field_value(
        member_name_ref,
        "java/lang/invoke/MemberName",
        "method",
        vec![method_ref],
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_tell_a_field_and_the_kind_of_a_read_of_it_by_the_flags() {
        const PRIVATE_FINAL: i32 = 0x0002 | 0x0010;
        const KIND_SHIFT: u32 = 24;
        let of_an_object = flags_of_a_field(PRIVATE_FINAL, false);
        // what it is declared with stays, and it is a field
        assert_eq!(of_an_object & 0xffff, PRIVATE_FINAL);
        assert_eq!(of_an_object & 0x0004_0000, 0x0004_0000);
        // no method, and no constructor
        assert_eq!(of_an_object & 0x0003_0000, 0);
        assert_eq!((of_an_object as u32) >> KIND_SHIFT, REF_getField as u32);
        let of_a_class = flags_of_a_field(0x0008, true);
        assert_eq!((of_a_class as u32) >> KIND_SHIFT, REF_getStatic as u32);
        assert_eq!(of_a_class & 0xffff, 0x0008);
    }

    #[test]
    fn should_call_a_static_method_as_it_is() {
        let of_a_class = kind_of_a_method(MethodModifier::Public | MethodModifier::Static, false);
        assert_eq!(of_a_class, REF_invokeStatic);
        // of an interface too, and a final or private one all the same
        let flags = MethodModifier::Static | MethodModifier::Private | MethodModifier::Final;
        assert_eq!(kind_of_a_method(flags, true), REF_invokeStatic);
    }

    #[test]
    fn should_call_a_method_nothing_overrides_as_it_is() {
        assert_eq!(
            kind_of_a_method(MethodModifier::Private, false),
            REF_invokeSpecial
        );
        let of_a_class = kind_of_a_method(MethodModifier::Public | MethodModifier::Final, false);
        assert_eq!(of_a_class, REF_invokeSpecial);
        // a private method of an interface is not looked for in the class of the object
        assert_eq!(
            kind_of_a_method(MethodModifier::Private, true),
            REF_invokeSpecial
        );
    }

    #[test]
    fn should_call_any_other_method_by_the_class_of_the_object() {
        assert_eq!(
            kind_of_a_method(MethodModifier::Public, false),
            REF_invokeVirtual
        );
        let abstract_one = MethodModifier::Public | MethodModifier::Abstract;
        assert_eq!(kind_of_a_method(abstract_one, false), REF_invokeVirtual);
        assert_eq!(kind_of_a_method(abstract_one, true), REF_invokeInterface);
        // a default method of an interface
        assert_eq!(
            kind_of_a_method(MethodModifier::Public, true),
            REF_invokeInterface
        );
    }
}
