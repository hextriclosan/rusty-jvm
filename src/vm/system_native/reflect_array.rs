use crate::vm::error::Result;
use crate::vm::exception::pending_helpers::set_pending_negative_array_size_exception;
use crate::vm::gc;
use crate::vm::heap::heap::HEAP;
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

    gc::make_room_for_array(&decorated_array, &[length])?;
    let arr_ref = HEAP.create_array(&decorated_array, length);
    Ok(arr_ref)
}
