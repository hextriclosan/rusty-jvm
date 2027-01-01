use crate::vm::error::{Error, Result};
use crate::vm::exception::pending_helpers::{
    set_pending_illegal_argument_exception,
    set_pending_illegal_argument_exception_without_message,
    set_pending_negative_array_size_exception, set_pending_null_pointer_exception,
};
use crate::vm::gc;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::{ArrayType, ClassKey, Element};
use crate::vm::helper::{decorate, klass};

/// The most dimensions an array has (JVMS §4.4.1).
const MAX_DIMENSIONS: usize = 255;

/// `java.lang.reflect.Array.newArray(Ljava/lang/Class;I)Ljava/lang/Object;`
///
/// What `anewarray` and `newarray` do for a type that is known only as the program runs, with
/// the same exception for a negative length and the same limit of the heap to stay within. Making
/// room may collect: the frame of the native method holds the class meanwhile.
///
/// What is wrong with the arguments is told as HotSpot tells it, and in its order: a
/// `NullPointerException` for no component type, a `NegativeArraySizeException` for a length
/// below zero, and an `IllegalArgumentException` for `void` and for a component type that has
/// as many dimensions as an array can have.
pub(crate) fn new_array(component_type_clazz_ref: i32, length: i32) -> Result<i32> {
    if component_type_clazz_ref == 0 {
        set_pending_null_pointer_exception()?;
        return Ok(0);
    }
    if length < 0 {
        set_pending_negative_array_size_exception(length)?;
        return Ok(0);
    }
    let klass = klass(component_type_clazz_ref)?;
    let Some(type_name) = type_of_arrays(klass.this_class_name(), 1) else {
        set_pending_illegal_argument_exception_without_message()?;
        return Ok(0);
    };

    let of = ArrayType::of(&type_name);
    gc::make_room_for_array(of, length)?;
    let arr_ref = HEAP.create_array_of(of, length);
    Ok(arr_ref)
}

/// `java.lang.reflect.Array.multiNewArray(Ljava/lang/Class;[I)Ljava/lang/Object;`
///
/// What `multianewarray` does for a type that is known only as the program runs:
/// `Array.newInstance(Class, int...)`. The array has a dimension for each of `dimensions`, on
/// top of those of the component type if that is a type of arrays itself. What is wrong with
/// the arguments is told as HotSpot tells it, and in its order:
///
/// - no component type, or no array of dimensions: a `NullPointerException`;
/// - no dimension, or more than 255: an `IllegalArgumentException`;
/// - a dimension below zero: a `NegativeArraySizeException` that says the dimension, also
///   when a dimension of zero before it would leave its arrays unmade;
/// - `void` for the component type, or more than 255 dimensions with those of the component
///   type: an `IllegalArgumentException`.
///
/// Room is made for all the arrays at once, which may collect: the frame of the native method
/// holds the class meanwhile.
pub(crate) fn multi_new_array(component_type_clazz_ref: i32, dimensions_ref: i32) -> Result<i32> {
    if component_type_clazz_ref == 0 || dimensions_ref == 0 {
        set_pending_null_pointer_exception()?;
        return Ok(0);
    }

    let (_, count) = HEAP
        .array_type_and_len(dimensions_ref)
        .ok_or_else(|| Error::new_execution("Array.multiNewArray: the dimensions are no array"))?;
    if count == 0 || count as usize > MAX_DIMENSIONS {
        set_pending_illegal_argument_exception_without_message()?;
        return Ok(0);
    }
    let mut dimensions = Vec::with_capacity(count as usize);
    for index in 0..count {
        let Some(Element::Narrow(dimension)) = HEAP.get_array_element(dimensions_ref, index)?
        else {
            return Err(Error::new_execution(
                "Array.multiNewArray: the dimensions are no array of int",
            ));
        };
        if dimension < 0 {
            set_pending_negative_array_size_exception(dimension)?;
            return Ok(0);
        }
        dimensions.push(dimension);
    }

    let klass = klass(component_type_clazz_ref)?;
    let Some(type_name) = type_of_arrays(klass.this_class_name(), dimensions.len()) else {
        set_pending_illegal_argument_exception_without_message()?;
        return Ok(0);
    };

    let of = ArrayType::of(&type_name);
    gc::make_room_for_arrays(of, &dimensions)?;
    HEAP.create_array_of_arrays(of, &dimensions)
}

/// The name of the type of arrays with `dimensions` dimensions whose innermost elements are of
/// the class `component_class_name`, as the VM names a class: a primitive type as Java does,
/// and a class of arrays by its descriptor. `None` for `void`, and for a type that would have
/// more dimensions than an array can have, with those of the component.
fn type_of_arrays(component_class_name: &str, dimensions: usize) -> Option<String> {
    let component = decorate(component_class_name.to_owned());
    let of_the_component = component.bytes().take_while(|byte| *byte == b'[').count();
    if component == "V" || of_the_component + dimensions > MAX_DIMENSIONS {
        return None;
    }
    Some(format!("{}{component}", "[".repeat(dimensions)))
}

/// `java.lang.reflect.Array.getLength(Ljava/lang/Object;)I`
///
/// What `arraylength` does for an array that is known only as an object, with HotSpot's
/// exceptions: a `NullPointerException` for no object, and an `IllegalArgumentException` for an
/// object that is no array.
pub(crate) fn get_length(array_ref: i32) -> Result<i32> {
    if array_ref == 0 {
        set_pending_null_pointer_exception()?;
        return Ok(0);
    }
    if !matches!(HEAP.class_key(array_ref), Some(ClassKey::Array(_))) {
        set_pending_illegal_argument_exception("Argument is not an array")?;
        return Ok(0);
    }
    HEAP.get_array_len(array_ref)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_name_the_type_of_arrays_of_a_component_type() {
        // a primitive type as Java does, a class by its name
        assert_eq!(type_of_arrays("int", 1).as_deref(), Some("[I"));
        assert_eq!(type_of_arrays("long", 3).as_deref(), Some("[[[J"));
        assert_eq!(
            type_of_arrays("java/lang/String", 2).as_deref(),
            Some("[[Ljava/lang/String;")
        );
        // a component type that is a type of arrays: the dimensions go on top of its own
        assert_eq!(type_of_arrays("[I", 2).as_deref(), Some("[[[I"));
        assert_eq!(
            type_of_arrays("[[Ljava/lang/Object;", 1).as_deref(),
            Some("[[[Ljava/lang/Object;")
        );
    }

    #[test]
    fn should_name_no_type_of_arrays_of_void() {
        assert_eq!(type_of_arrays("void", 1), None);
        assert_eq!(type_of_arrays("void", 4), None);
        // a class whose name only starts like it
        assert_eq!(type_of_arrays("Void", 1).as_deref(), Some("[LVoid;"));
        assert_eq!(
            type_of_arrays("java/lang/Void", 1).as_deref(),
            Some("[Ljava/lang/Void;")
        );
    }

    #[test]
    fn should_name_no_type_of_more_dimensions_than_an_array_can_have() {
        let name = type_of_arrays("int", 255).unwrap();
        assert_eq!(name.len(), 256);
        assert!(name.bytes().take(255).all(|byte| byte == b'[') && name.ends_with('I'));
        assert_eq!(type_of_arrays("int", 256), None);

        // with those of the component type
        let of_254 = format!("{}Ljava/lang/String;", "[".repeat(254));
        assert!(type_of_arrays(&of_254, 1).is_some());
        assert_eq!(type_of_arrays(&of_254, 2), None);
        let of_255 = format!("{}I", "[".repeat(255));
        assert_eq!(type_of_arrays(&of_255, 1), None);
        assert_eq!(type_of_arrays("[I", 254).map(|name| name.len()), Some(256));
        assert_eq!(type_of_arrays("[I", 255), None);
    }
}
