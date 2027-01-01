use crate::vm::error::{Error, Result};
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::ArrayType;
use crate::vm::helper::undecorate;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::primitives_helper::name_of_type;

pub(crate) struct InstanceChecker {}

impl InstanceChecker {
    /// Whether the object `value_ref` can be an element of an array of the type `of_array`, as
    /// `aastore` asks before it stores a reference (JVMS §6.5). Null always can.
    ///
    /// The class of the object tells. What it tells is found by the names of the two classes
    /// once, and kept with the type of the array ([`ArrayType::takes`]): a later store of an
    /// object of that class into an array of that type compares no name.
    #[cfg_attr(optimized, inline(always))]
    pub(crate) fn can_store_in_array(value_ref: i32, of_array: &ArrayType) -> Result<bool> {
        // anything fits in an Object[], so the class of the value is not looked at
        if value_ref == 0 || of_array.takes_any_object() {
            return Ok(true);
        }

        let of_value = HEAP.class_key(value_ref).ok_or_else(|| {
            Error::new_execution(&format!("no object with reference {value_ref}"))
        })?;
        if let Some(takes) = of_array.takes(of_value) {
            return Ok(takes);
        }
        let value_class = HEAP.get_instance_name(value_ref)?;
        let takes = Self::checkcast(&value_class, of_array.element_type_name())?;
        of_array.keep_takes(of_value, takes);
        Ok(takes)
    }

    pub fn checkcast(class_cast_from: &str, class_cast_to: &str) -> Result<bool> {
        let (class_cast_from, class_cast_to) =
            Self::try_unwrap_arrays(class_cast_from, class_cast_to);

        if let Some(base_of) = Self::is_base_of(class_cast_to, class_cast_from) {
            return Ok(base_of);
        }

        let class = CLASSES.get(class_cast_to)?;
        if class.is_interface() {
            if let Some(implements) = Self::implements(class_cast_to, class_cast_from) {
                return Ok(implements);
            }
        }

        Ok(false)
    }

    fn try_unwrap_arrays<'a>(first: &'a str, second: &'a str) -> (&'a str, &'a str) {
        if first.starts_with('[') && second.starts_with('[') {
            let (mut first, mut second) = (&first[1..], &second[1..]);
            while first.starts_with('[') && second.starts_with('[') {
                (first, second) = (&first[1..], &second[1..]);
            }
            // the types of elements are descriptors, where `I` is no class of this name
            (name_of_type(first), name_of_type(second))
        } else {
            // `undecorate` also checks for the trailing ';', so a class that merely starts
            // with 'L' (e.g. `Lamp` in the unnamed package) keeps its name
            (undecorate(first), undecorate(second))
        }
    }

    fn is_base_of(base: &str, child: &str) -> Option<bool> {
        if base == child {
            return Some(true);
        }

        let class = CLASSES.get(child).ok()?;
        let class_name = class.parent().clone()?;

        Self::is_base_of(base, &class_name)
    }

    fn implements(interface: &str, implementor: &str) -> Option<bool> {
        let class_implementor = CLASSES.get(implementor).ok()?;

        let interfaces = class_implementor.interfaces();
        for interface_name in interfaces.iter() {
            if interface_name == interface {
                return Some(true);
            }

            if let Some(implements) = Self::implements(interface, interface_name) {
                return Some(implements);
            }
        }

        let class_name = class_implementor.parent().clone()?;

        Self::implements(interface, &class_name)
    }
}
