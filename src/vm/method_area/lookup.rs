use crate::vm::commons::tables::{IndexMap, IndexSet};
use crate::vm::error::{Error, Result};
use crate::vm::method_area::field::FieldValue;
use crate::vm::method_area::instance_checker::InstanceChecker;
use crate::vm::method_area::java_class::JavaClass;
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::loaded_classes::CLASSES;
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
    let mut sigs: IndexSet<String> = IndexSet::default();
    collect_class_and_interface_method_signatures(class_name, &mut sigs)?;

    let interfaces = interfaces_of(class_name);
    let mut vtable = IndexMap::default();
    for sig in sigs {
        if let Some(method) = lookup_for_instance_implementation(class_name, &sig)
            .or_else(|| method_of_the_interfaces(&interfaces, &sig))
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
    method_of_the_interfaces(&interfaces_of(class_name), full_method_signature)
}

/// The interfaces of the class `class_name`, each once, in the order that a method is looked
/// for in them: those that the class names, each with the interfaces above it, and then those
/// of the classes above the class.
fn interfaces_of(class_name: &str) -> Vec<Arc<JavaClass>> {
    fn add(
        names: &IndexSet<String>,
        seen: &mut IndexSet<String>,
        found: &mut Vec<Arc<JavaClass>>,
    ) {
        for name in names.iter() {
            if !seen.insert(name.clone()) {
                continue;
            }
            if let Ok(interface) = CLASSES.get(name) {
                found.push(Arc::clone(&interface));
                add(interface.interfaces(), seen, found);
            }
        }
    }

    let mut seen = IndexSet::default();
    let mut found = Vec::new();
    let mut klass = CLASSES.get(class_name).ok();
    while let Some(current) = klass {
        add(current.interfaces(), &mut seen, &mut found);
        klass = current
            .parent()
            .as_ref()
            .and_then(|parent_class_name| CLASSES.get(parent_class_name).ok());
    }
    found
}

/// The method that a class with the interfaces `interfaces` gets from them for
/// `full_method_signature`, where no class has the method.
fn method_of_the_interfaces(
    interfaces: &[Arc<JavaClass>],
    full_method_signature: &str,
) -> Option<Arc<JavaMethod>> {
    let declared: Vec<Arc<JavaMethod>> = interfaces
        .iter()
        .filter_map(|interface| interface.try_get_method(full_method_signature))
        .filter(|method| !method.is_static())
        .collect();
    let is_below = |below: &str, above: &str| {
        below != above && InstanceChecker::checkcast(below, above).unwrap_or(false)
    };
    method_of_the_most_specific_interface(&declared, is_below).cloned()
}

/// Of the methods `declared` that the interfaces of a class have for one signature, in the
/// order of [`interfaces_of`], the one that the class gets (JVMS §5.4.3.3 and §5.4.6).
///
/// An interface is one of the most specific if no interface below it declares the method
/// too. If one method of those has code, it is the method: the default of an interface goes
/// before the abstract method that it implements, wherever the class names the two
/// interfaces. Otherwise the class gets a method that no call can run: an abstract one, or
/// the first of several defaults. `is_below` tells whether its first interface is below its
/// second.
fn method_of_the_most_specific_interface(
    declared: &[Arc<JavaMethod>],
    is_below: impl Fn(&str, &str) -> bool,
) -> Option<&Arc<JavaMethod>> {
    if declared.len() < 2 {
        return declared.first();
    }
    // a private method is of its interface alone: no class gets it, and it hides nothing
    let inherited = || declared.iter().filter(|method| !method.is_private());
    let most_specific: Vec<&Arc<JavaMethod>> = inherited()
        .filter(|method| {
            !inherited().any(|other| is_below(other.class_name(), method.class_name()))
        })
        .collect();
    let mut with_code = most_specific.iter().filter(|method| !method.is_abstract());
    match (with_code.next(), with_code.next()) {
        (Some(the_one), None) => Some(*the_one),
        _ => most_specific
            .iter()
            .find(|method| method.is_abstract())
            .or(most_specific.first())
            .copied()
            .or(declared.first()),
    }
}

fn collect_class_and_interface_method_signatures(
    class_name: &str,
    sigs: &mut IndexSet<String>,
) -> Result<()> {
    let mut visited = IndexSet::default();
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const ABSTRACT: i32 = 0x0400;
    const PRIVATE: i32 = 0x0002;
    const WITH_CODE: i32 = 0;

    /// The method `check` as the interface `interface` declares it.
    fn check_of(interface: &str, access_flags: i32) -> Arc<JavaMethod> {
        Arc::new(JavaMethod::new(
            "()V".parse().unwrap(),
            interface,
            "check:()V",
            None,
            false,
            Vec::new(),
            access_flags,
            "check",
            None,
            None,
            HashSet::new(),
            None,
            0,
        ))
    }

    /// The interface of the method that a class gets of `declared`, where each pair of
    /// `below` has an interface and one above it.
    fn got<'a>(declared: &'a [Arc<JavaMethod>], below: &[(&str, &str)]) -> Option<&'a str> {
        let is_below = |lower: &str, upper: &str| below.contains(&(lower, upper));
        method_of_the_most_specific_interface(declared, is_below).map(|method| method.class_name())
    }

    #[test]
    fn should_get_the_default_of_the_interface_below_the_one_that_declares_the_method() {
        let below = [("SelfChecked", "Checked")];
        // the class names the interface with only the declaration first
        let declared = [
            check_of("Checked", ABSTRACT),
            check_of("SelfChecked", WITH_CODE),
        ];
        assert_eq!(got(&declared, &below), Some("SelfChecked"));
        // and second
        let declared = [
            check_of("SelfChecked", WITH_CODE),
            check_of("Checked", ABSTRACT),
        ];
        assert_eq!(got(&declared, &below), Some("SelfChecked"));
    }

    #[test]
    fn should_get_the_default_that_is_below_another_default() {
        let below = [
            ("SelfChecked", "Checked"),
            ("DeeplyChecked", "SelfChecked"),
            ("DeeplyChecked", "Checked"),
        ];
        let declared = [
            check_of("Checked", ABSTRACT),
            check_of("SelfChecked", WITH_CODE),
            check_of("DeeplyChecked", WITH_CODE),
        ];
        assert_eq!(got(&declared, &below), Some("DeeplyChecked"));
    }

    #[test]
    fn should_get_the_one_default_among_interfaces_with_nothing_between_them() {
        let declared = [check_of("Plain", ABSTRACT), check_of("Labelled", WITH_CODE)];
        assert_eq!(got(&declared, &[]), Some("Labelled"));
    }

    #[test]
    fn should_get_a_method_with_no_code_where_an_interface_below_takes_the_code_away() {
        // `Strict` is below `SelfChecked` and declares the method again, with no code
        let below = [("Strict", "SelfChecked")];
        let declared = [
            check_of("SelfChecked", WITH_CODE),
            check_of("Strict", ABSTRACT),
        ];
        assert_eq!(got(&declared, &below), Some("Strict"));
    }

    #[test]
    fn should_get_the_first_of_two_defaults_with_nothing_between_them() {
        let declared = [check_of("Left", WITH_CODE), check_of("Right", WITH_CODE)];
        assert_eq!(got(&declared, &[]), Some("Left"));
    }

    #[test]
    fn should_get_the_method_of_the_one_interface_that_declares_it() {
        assert_eq!(got(&[], &[]), None);
        assert_eq!(got(&[check_of("Checked", ABSTRACT)], &[]), Some("Checked"));
        assert_eq!(got(&[check_of("Checked", PRIVATE)], &[]), Some("Checked"));
    }

    #[test]
    fn should_not_have_a_private_method_of_an_interface_hide_a_default() {
        // a private method is no method of the classes below its interface
        let below = [("Inner", "SelfChecked")];
        let declared = [
            check_of("SelfChecked", WITH_CODE),
            check_of("Inner", PRIVATE),
        ];
        assert_eq!(got(&declared, &below), Some("SelfChecked"));
        // and the only methods being private, the class gets the first, as before
        let declared = [check_of("Inner", PRIVATE), check_of("Other", PRIVATE)];
        assert_eq!(got(&declared, &[]), Some("Inner"));
    }
}
