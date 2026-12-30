use crate::vm::error::{Error, Result};
use crate::vm::method_area::field::FieldValue;
use crate::vm::method_area::java_class::JavaClass;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::loaded_classes::CLASSES;
use indexmap::{IndexMap, IndexSet};
use jdescriptor::TypeDescriptor;
use std::sync::Arc;

/// Resolves a method of either kind, preferring an instance method and falling back
/// to a static one. Use [`lookup_instance_method`] or [`lookup_static_method`] when
/// the kind of method is known from the call site.
pub(crate) fn lookup_method(
    class_name: &str,
    full_method_signature: &str,
) -> Result<Option<Arc<JavaMethod>>> {
    if let Some(method) = lookup_instance_method(class_name, full_method_signature)? {
        return Ok(Some(method));
    }

    lookup_static_method(class_name, full_method_signature)
}

/// Resolves an instance method for the given class by first consulting the per-class
/// vtable cached in [`JavaClass`] and then falling back to a hierarchy/interface walk
/// when needed. Static methods are never returned. This helper is used for general
/// instance method resolution, not only virtual dispatch.
pub(crate) fn lookup_instance_method(
    class_name: &str,
    full_method_signature: &str,
) -> Result<Option<Arc<JavaMethod>>> {
    let klass = CLASSES.get(class_name)?;
    let vtable = klass.vtable()?;

    if let Some(method) = vtable.get(full_method_signature) {
        return Ok(Some(Arc::clone(method)));
    }

    // Fall back for polymorphic signature methods whose descriptor varies per call site
    Ok(
        lookup_for_instance_implementation(class_name, full_method_signature)
            .or_else(|| lookup_for_implementation_interface(class_name, full_method_signature)),
    )
}

/// Resolves a static method by walking the class and its superclasses. Instance
/// methods are never returned, and static methods of superinterfaces are not
/// inherited, so interfaces are only searched when `class_name` is one itself.
pub(crate) fn lookup_static_method(
    class_name: &str,
    full_method_signature: &str,
) -> Result<Option<Arc<JavaMethod>>> {
    Ok(lookup_for_static_implementation(
        class_name,
        full_method_signature,
    ))
}

/// Builds the vtable for `class_name` by collecting all method signatures reachable
/// through the class and interface hierarchy and resolving each to the method
/// selected by normal lookup. Some entries may still be abstract (for example,
/// unresolved interface methods or abstract superclass declarations) and will
/// error at invoke-time if no concrete implementation exists. The result is
/// cached by the caller ([`JavaClass::vtable`]).
pub(crate) fn build_vtable(class_name: &str) -> Result<IndexMap<String, Arc<JavaMethod>>> {
    let mut sigs: IndexSet<String> = IndexSet::new();
    collect_class_and_interface_method_signatures(class_name, &mut sigs)?;

    let mut vtable = IndexMap::new();
    for sig in sigs {
        if let Some(method) = lookup_for_instance_implementation(class_name, &sig)
            .or_else(|| lookup_for_implementation_interface(class_name, &sig))
        {
            vtable.insert(sig, method);
        }
    }
    Ok(vtable)
}

/// Resolves a static field by walking the class/interface hierarchy.
/// Returns the class where the field was found and a reference to the field value, or `None` if not found.
pub(crate) fn lookup_for_static_field(
    class_name: &str,
    field_name: &str,
) -> Result<Option<(String, Arc<FieldValue>)>> {
    let klass = CLASSES.get(class_name)?;

    if klass.is_interface() {
        lookup_for_static_field_in_interface(&klass, class_name, field_name)
    } else {
        lookup_for_static_field_in_class(&klass, class_name, field_name)
    }
}

pub(crate) fn lookup_for_static_field_by_descriptor(
    class_name: &str,
    field_name: &str,
    descriptor: &TypeDescriptor,
) -> Result<Option<(String, Arc<FieldValue>)>> {
    let klass = CLASSES.get(class_name)?;

    if let (Some(field), Some(field_info)) =
        (klass.static_field(field_name), klass.field_info(field_name))
    {
        if field_info.type_descriptor() == descriptor {
            return Ok(Some((class_name.to_string(), field)));
        }
    }

    for interface_name in klass.interfaces() {
        if let Some(field) =
            lookup_for_static_field_by_descriptor(interface_name, field_name, descriptor)?
        {
            return Ok(Some(field));
        }
    }

    match klass.parent() {
        Some(parent_name) => {
            lookup_for_static_field_by_descriptor(parent_name, field_name, descriptor)
        }
        None => Ok(None),
    }
}

/// Returns the [`TypeDescriptor`] for an instance field by walking up the class hierarchy.
pub(crate) fn lookup_for_field_descriptor(
    class_name: &str,
    field_name: &str,
) -> Option<TypeDescriptor> {
    let klass = CLASSES.get(class_name).ok()?;

    if let Some(type_descriptor) = klass.instance_field_descriptor(field_name) {
        Some(type_descriptor.clone())
    } else {
        let parent_class_name = klass.parent().clone()?;
        lookup_for_field_descriptor(&parent_class_name, field_name)
    }
}

pub(crate) fn lookup_for_instance_field(
    class_name: &str,
    field_name: &str,
    descriptor: &TypeDescriptor,
) -> Result<Option<String>> {
    let klass = CLASSES.get(class_name)?;

    if klass
        .instance_field_descriptor(field_name)
        .is_some_and(|field_descriptor| field_descriptor == descriptor)
    {
        return Ok(Some(class_name.to_string()));
    }

    match klass.parent() {
        Some(parent_class_name) => {
            lookup_for_instance_field(parent_class_name, field_name, descriptor)
        }
        None => Ok(None),
    }
}

/// The class `class_name` and those above it, `java.lang.Object` first and itself last: the
/// classes an instance of it has fields of.
pub(crate) fn lookup_class_with_those_above(class_name: &str) -> Result<Vec<Arc<JavaClass>>> {
    let klass = CLASSES.get(class_name)?;
    let mut classes = match klass.parent().as_ref() {
        Some(parent_class_name) => lookup_class_with_those_above(parent_class_name)?,
        None => Vec::new(),
    };
    classes.push(klass);
    Ok(classes)
}

/// What the instance fields of `class_name` take of an instance of it, in bytes: those it
/// declares and those of every class above it.
pub(crate) fn lookup_instance_fields_size(class_name: &str) -> Result<u64> {
    let klass = CLASSES.get(class_name)?;
    let inherited = match klass.parent().as_ref() {
        Some(parent_class_name) => lookup_instance_fields_size(parent_class_name)?,
        None => 0,
    };

    Ok(inherited + klass.declared_instance_fields_size())
}

// ── Private helpers ──────────────────────────────────────────────────────────

fn lookup_for_instance_implementation(
    class_name: &str,
    full_method_signature: &str,
) -> Option<Arc<JavaMethod>> {
    let klass = CLASSES.get(class_name).ok()?;

    if let Some(java_method) = klass
        .try_get_method(full_method_signature)
        .filter(|method| !method.is_static())
    {
        Some(Arc::clone(&java_method))
    } else if full_method_signature.starts_with("<init>:") {
        None
    } else {
        let parent_class_name = klass.parent().as_ref()?;
        lookup_for_instance_implementation(parent_class_name, full_method_signature)
    }
}

fn lookup_for_static_implementation(
    class_name: &str,
    full_method_signature: &str,
) -> Option<Arc<JavaMethod>> {
    let klass = CLASSES.get(class_name).ok()?;

    if let Some(java_method) = klass
        .try_get_method(full_method_signature)
        .filter(|method| method.is_static())
    {
        Some(Arc::clone(&java_method))
    } else {
        let parent_class_name = klass.parent().as_ref()?;
        lookup_for_static_implementation(parent_class_name, full_method_signature)
    }
}

fn lookup_for_implementation_interface(
    class_name: &str,
    full_method_signature: &str,
) -> Option<Arc<JavaMethod>> {
    let klass = CLASSES.get(class_name).ok()?;
    if let Some(java_method) =
        // lookup in interfaces for default methods
        lookup_in_interface_hierarchy(klass.interfaces(), full_method_signature)
    {
        return Some(java_method);
    }

    // if not found in interfaces of current class, lookup in parent class
    let parent_class_name = klass.parent().as_ref()?;
    lookup_for_implementation_interface(parent_class_name, full_method_signature)
}

fn lookup_in_interface_hierarchy(
    interfaces: &IndexSet<String>,
    full_method_signature: &str,
) -> Option<Arc<JavaMethod>> {
    for interface_name in interfaces.iter() {
        if let Some(interface_class) = CLASSES.get(interface_name).ok() {
            if let Some(java_method) = interface_class
                .try_get_method(full_method_signature)
                .filter(|method| !method.is_static())
            {
                return Some(java_method);
            }

            if let Some(java_method) =
                lookup_in_interface_hierarchy(interface_class.interfaces(), full_method_signature)
            {
                return Some(java_method);
            }
        }
    }

    None
}

fn collect_class_and_interface_method_signatures(
    class_name: &str,
    sigs: &mut IndexSet<String>,
) -> Result<()> {
    let mut visited = IndexSet::new();
    collect_class_and_interface_method_signatures_inner(class_name, sigs, &mut visited)
}

fn collect_class_and_interface_method_signatures_inner(
    class_name: &str,
    sigs: &mut IndexSet<String>,
    visited: &mut IndexSet<String>,
) -> Result<()> {
    if !visited.insert(class_name.to_string()) {
        // Class already visited, so we've already collected all of its methods.
        return Ok(());
    }

    let klass = CLASSES.get(class_name)?;
    for (_, method) in klass.get_methods() {
        sigs.insert(method.name_signature().to_string());
    }
    if let Some(parent) = klass.parent() {
        collect_class_and_interface_method_signatures_inner(parent, sigs, visited)?;
    }
    for iface in klass.interfaces() {
        collect_interface_method_signatures_inner(iface, sigs, visited)?;
    }
    Ok(())
}

fn collect_interface_method_signatures_inner(
    interface_name: &str,
    sigs: &mut IndexSet<String>,
    visited: &mut IndexSet<String>,
) -> Result<()> {
    if !visited.insert(interface_name.to_string()) {
        // Interface already visited, so we've already collected all of its methods.
        return Ok(());
    }

    let klass = CLASSES.get(interface_name)?;
    for (_, method) in klass.get_methods() {
        sigs.insert(method.name_signature().to_string());
    }
    for super_iface in klass.interfaces() {
        collect_interface_method_signatures_inner(super_iface, sigs, visited)?;
    }
    Ok(())
}

fn lookup_for_static_field_in_class(
    klass: &Arc<JavaClass>,
    class_name: &str,
    field_name: &str,
) -> Result<Option<(String, Arc<FieldValue>)>> {
    if let Some(field) = klass.static_field(field_name) {
        return Ok(Some((class_name.to_string(), Arc::clone(&field))));
    }
    // The interfaces that the class says it implements come before its superclass (JVMS
    // §5.4.3.2): a class has the static fields of its interfaces, and of theirs.
    for interface_name in klass.interfaces().iter() {
        if let Some(found) = lookup_for_static_field(interface_name, field_name)? {
            return Ok(Some(found));
        }
    }
    match klass.parent() {
        Some(parent_class_name) => lookup_for_static_field(parent_class_name, field_name),
        None => Err(Error::new_execution(&format!(
            "No field {class_name}.{field_name} found in class hierarchy"
        ))),
    }
}

fn lookup_for_static_field_in_interface(
    klass: &Arc<JavaClass>,
    class_name: &str,
    field_name: &str,
) -> Result<Option<(String, Arc<FieldValue>)>> {
    match klass.static_field(field_name) {
        Some(field) => Ok(Some((class_name.to_string(), Arc::clone(&field)))),
        None => {
            let interfaces = klass.interfaces();
            for interface_name in interfaces.iter() {
                match lookup_for_static_field(interface_name, field_name) {
                    Ok(Some((interface_class_name, field))) => {
                        return Ok(Some((interface_class_name, field)));
                    }
                    Ok(None) => continue,
                    Err(e) => return Err(e),
                }
            }

            Ok(None)
        }
    }
}
