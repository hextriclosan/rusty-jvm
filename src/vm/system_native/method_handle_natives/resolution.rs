use crate::vm::error::{Error, Result};
use crate::vm::heap::heap::HEAP;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::system_native::method_handle_natives::member_name::{
    set_reference_kind, MemberName,
};
use crate::vm::system_native::method_handle_natives::method_type::MethodType;
use crate::vm::system_native::method_handle_natives::resolved_method_name::ResolvedMethodName;
use crate::vm::system_native::method_handle_natives::types::ReferenceKind;
use crate::vm::system_native::method_handle_natives::types::ReferenceKind::*;
use jclassmodel::modifiers::MethodModifier;

pub fn resolve(
    member_name_ref: i32,
    _caller_class_ref: i32,
    _lookup_mode: i32,
    _speculative_resolve: bool,
) -> Result<i32> {
    let mut member_name = MemberName::new(member_name_ref)?;
    let reference_kind = member_name.reference_kind();
    match reference_kind {
        REF_invokeVirtual | REF_invokeStatic | REF_invokeSpecial | REF_newInvokeSpecial
        | REF_invokeInterface => resolve_method(&mut member_name),
        REF_getField | REF_putField => resolve_instance_field(&mut member_name),
        REF_getStatic | REF_putStatic => resolve_static_field(&mut member_name),
    }
}

/// Sets MemberName.method instance of ResolvedMethodName with injected `long vmtarget` (which is a pointer to the target method's vtable (Method* in HotSpot)).
/// Also sets ResolvedMethodName.vmholder - the class that declares the resolved method.
fn resolve_method(member_name: &mut MemberName) -> Result<i32> {
    let type_obj_ref = member_name.type_obj_ref();
    let method_type = MethodType::new(type_obj_ref)?;
    let method_name = member_name.name();
    let ptype_names = method_type.ptype_names();
    let rtype_name = method_type.rtype_name();
    let full_method_signature = format!("{method_name}:{ptype_names}{rtype_name}");

    let class_name = member_name.class_name();
    let arc = CLASSES.get(class_name)?;
    let (method_index, method) = match arc.get_method_full(&full_method_signature) {
        Some((method_index, method)) => (method_index, method),
        None => {
            return Ok(0); // return null-ref if method not found
        }
    };

    let current_flags = member_name.flags();
    let flags_to_enrich_with = method.access_flags();
    let enriched_flags = current_flags | flags_to_enrich_with;
    member_name.propagate_flags(enriched_flags)?;

    let reflection_ref = arc.mirror_clazz_ref()?;

    let resolved_method_name =
        ResolvedMethodName::new_create_instance(reflection_ref, method_index as i64)?;
    member_name.propagate_method(resolved_method_name)?;

    Ok(member_name.member_name_ref())
}

fn resolve_static_field(member_name: &mut MemberName) -> Result<i32> {
    let class_name = member_name.class_name();
    let static_field_name = member_name.name();

    let klass = CLASSES.get(class_name)?;
    let field_info = klass.field_info(static_field_name).ok_or_else(|| {
        Error::new_execution(&format!(
            "Static field not found: {class_name}:{static_field_name}"
        ))
    })?; // todo throw NoSuchFieldError if field not found

    let current_flags = member_name.flags();
    let flags_to_enrich_with = field_info.flags() as i32;
    let enriched_flags = current_flags | flags_to_enrich_with;
    member_name.propagate_flags(enriched_flags)?;

    Ok(member_name.member_name_ref())
}

/// Gives an instance field's `MemberName` the field's access flags, from the class that declares
/// it, the named class or a superclass, as `resolve_static_field` does for a static field. The JDK
/// reads them off the `MemberName`: a `final` field gets a `VarHandle` that only reads, and a
/// `volatile` one getters and setters that order their accesses.
///
/// A field no class in the hierarchy declares is left as it is, as every instance field was
/// before.
fn resolve_instance_field(member_name: &mut MemberName) -> Result<i32> {
    let mut class_name = Some(member_name.class_name().to_string());
    while let Some(name) = class_name {
        let klass = CLASSES.get(&name)?;
        if let Some(field_info) = klass.field_info(member_name.name()) {
            let enriched_flags = member_name.flags() | field_info.flags() as i32;
            member_name.propagate_flags(enriched_flags)?;
            break;
        }
        class_name = klass.parent().clone();
    }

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
            let kind = if method_flags.contains(MethodModifier::Static) {
                REF_invokeStatic
            } else {
                todo!("member_name_init: Handle non-static method resolution")
            };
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
        "java/lang/reflect/Field" => {
            // fill in vmtarget, vmindex while we have Field ref in hand:
            todo!("Implement from Field initialization logic")
        }
        _ => {
            return Err(Error::new_execution(&format!(
                "method_handle_natives_init_wrp: Unsupported object type: {obj_name}"
            )));
        }
    }

    Ok(())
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
