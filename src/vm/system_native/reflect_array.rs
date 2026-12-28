use crate::vm::error::Result;
use crate::vm::exception::pending_helpers::{
    set_pending_illegal_argument_exception, set_pending_negative_array_size_exception,
    set_pending_null_pointer_exception,
};
use crate::vm::gc;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::{ArrayType, ClassKey};
use crate::vm::helper::{decorate, klass};

/// `java.lang.reflect.Array.newArray(Ljava/lang/Class;I)Ljava/lang/Object;`
///
/// What `anewarray` and `newarray` do for a type that is known only as the program runs, with
/// the same exception for a negative length and the same limit of the heap to stay within. Making
/// room may collect: the frame of the native method holds the class meanwhile.
pub(crate) fn new_array(component_type_clazz_ref: i32, length: i32) -> Result<i32> {
    let klass = klass(component_type_clazz_ref)?;
    let class_name = klass.this_class_name().to_owned();
    let decorated = decorate(class_name);
    let decorated_array = format!("[{decorated}");
    if length < 0 {
        set_pending_negative_array_size_exception(length)?;
        return Ok(0);
    }

    let of = ArrayType::of(&decorated_array);
    gc::make_room_for_array(of, length)?;
    let arr_ref = HEAP.create_array_of(of, length);
    Ok(arr_ref)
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
