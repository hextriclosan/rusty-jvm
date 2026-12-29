use crate::vm::error::{Error, Result};
use crate::vm::exception::pending_helpers::{
    set_pending_array_index_out_of_bounds_exception, set_pending_array_store_exception,
    set_pending_null_pointer_exception,
};
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::{ArrayType, Element};
use crate::vm::helper::undecorate;
use crate::vm::method_area::instance_checker::InstanceChecker;
use crate::vm::method_area::lookup;
use crate::vm::method_area::primitives_helper::PRIMITIVE_TYPE_BY_CODE;
use crate::vm::system_native::string::get_utf8_string_by_ref;
use std::sync::LazyLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Nanoseconds of `time` since the Unix epoch, negative when `time` is before it.
pub(crate) fn epoch_nanos(time: SystemTime) -> i128 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(since) => since.as_nanos() as i128,
        Err(before) => -(before.duration().as_nanos() as i128),
    }
}

/// Milliseconds of `time` since the Unix epoch, rounded down like HotSpot's, so a time before
/// the epoch gives a negative value instead of an error.
fn epoch_millis(time: SystemTime) -> i64 {
    epoch_nanos(time).div_euclid(1_000_000) as i64
}

/// `java.lang.System.currentTimeMillis()J`
pub(crate) fn current_time_millis() -> Result<i64> {
    Ok(epoch_millis(SystemTime::now()))
}

/// Fixed origin of [`nano_time`], shared by all threads of the VM: when the VM started
/// ([`start_nano_time`]).
static NANO_TIME_ORIGIN: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Takes the origin of [`nano_time`], for the VM to do as it starts, before a program asks the
/// time.
///
/// Left to the first call, the origin was the time of that call, and the call told how long it
/// took the clock to be read twice: nothing at all where the clock had not ticked in between,
/// as that of Windows may not have, which ticks every hundred nanoseconds. A program that
/// takes a time of zero for no time told, as HotSpot never tells one, was then wrong once in a
/// while.
pub(crate) fn start_nano_time() {
    LazyLock::force(&NANO_TIME_ORIGIN);
}

/// `java.lang.System.nanoTime()J`
pub(crate) fn nano_time() -> Result<i64> {
    Ok(NANO_TIME_ORIGIN.elapsed().as_nanos() as i64)
}

/// `java.lang.System.arraycopy(Ljava/lang/Object;ILjava/lang/Object;II)V`
///
/// The types of the two arrays tell what can be copied, with no name read: the type of an
/// array is one place for all the arrays of the type, so two arrays are of one type when they
/// have the same one. Names are read only for the message of an exception.
///
/// What is checked, and in which order, is what HotSpot checks, with its messages.
pub(crate) fn arraycopy(
    src_ref: i32,
    src_pos: i32,
    dest_ref: i32,
    dest_pos: i32,
    length: i32,
) -> Result<()> {
    if src_ref == 0 || dest_ref == 0 {
        set_pending_null_pointer_exception()?;
        return Ok(());
    }

    let (Some((of_src, src_len)), Some((of_dest, dest_len))) = (
        HEAP.array_type_and_len(src_ref),
        HEAP.array_type_and_len(dest_ref),
    ) else {
        return throw_for_no_array(src_ref, dest_ref);
    };

    let primitive = !of_src.holds_references();
    // Whether the elements need no look each: those of an array of primitives, and references
    // to an array of a type that takes every one of them.
    let by_the_lot = if primitive {
        if of_dest.holds_references() {
            let src_type_name = primitive_element_type_name(of_src)?;
            set_pending_array_store_exception(&format!(
                "arraycopy: type mismatch: can not copy {src_type_name}[] into object array[]"
            ))?;
            return Ok(());
        }
        if !std::ptr::eq(of_src, of_dest) {
            let src_type_name = primitive_element_type_name(of_src)?;
            let dest_type_name = primitive_element_type_name(of_dest)?;
            set_pending_array_store_exception(&format!(
                "arraycopy: type mismatch: can not copy {src_type_name}[] into {dest_type_name}[]"
            ))?;
            return Ok(());
        }
        true
    } else {
        if !of_dest.holds_references() {
            let dest_type_name = primitive_element_type_name(of_dest)?;
            set_pending_array_store_exception(&format!(
                "arraycopy: type mismatch: can not copy object array[] into {dest_type_name}[]"
            ))?;
            return Ok(());
        }
        takes_every_element(of_dest, of_src)?
    };

    // the array as a message names it
    let named = |of: &'static ArrayType| -> Result<&'static str> {
        if primitive {
            primitive_element_type_name(of)
        } else {
            Ok("object array")
        }
    };
    if src_pos < 0 || dest_pos < 0 || length < 0 {
        let msg = if src_pos < 0 {
            let src_array = named(of_src)?;
            format!("arraycopy: source index {src_pos} out of bounds for {src_array}[{src_len}]")
        } else if dest_pos < 0 {
            let dest_array = named(of_dest)?;
            format!("arraycopy: destination index {dest_pos} out of bounds for {dest_array}[{dest_len}]")
        } else {
            format!("arraycopy: length {length} is negative")
        };
        set_pending_array_index_out_of_bounds_exception(&msg)?;
        return Ok(());
    }

    if src_pos as u32 + length as u32 > src_len as u32
        || dest_pos as u32 + length as u32 > dest_len as u32
    {
        let msg = if src_pos as u32 + length as u32 > src_len as u32 {
            format!(
                "arraycopy: last source index {} out of bounds for {}[{}]",
                src_pos as u32 + length as u32,
                named(of_src)?,
                src_len
            )
        } else {
            format!(
                "arraycopy: last destination index {} out of bounds for {}[{}]",
                dest_pos as u32 + length as u32,
                named(of_dest)?,
                dest_len
            )
        };
        set_pending_array_index_out_of_bounds_exception(&msg)?;
        return Ok(());
    }

    // nothing to copy
    if length == 0 {
        return Ok(());
    }

    if by_the_lot {
        return HEAP.copy_array_elements(
            src_ref,
            src_pos as usize,
            dest_ref,
            dest_pos as usize,
            length as usize,
        );
    }

    // The others go one by one, as far as the first that the type of the destination does not
    // take: those before it are copied. The two are not one array, which would be of one type.
    let (src_pos, dest_pos, length) = (src_pos as usize, dest_pos as usize, length as usize);
    let mut copied = 0;
    while copied < length {
        // for as long as the type of the destination has the answer at hand
        copied += HEAP.copy_array_references(
            src_ref,
            src_pos + copied,
            dest_ref,
            dest_pos + copied,
            length - copied,
        )?;
        if copied == length {
            break;
        }

        // The next one is of a class that the type has no answer for yet, or one that it does
        // not take: the names of the classes tell, and the answer is kept.
        let next = (src_pos + copied) as i32;
        let Some(Element::Narrow(value_to_set)) = HEAP.get_array_element(src_ref, next)? else {
            return Err(Error::new_execution(&format!(
                "arraycopy: no reference at index {next} of the source array"
            )));
        };
        if !InstanceChecker::can_store_in_array(value_to_set, of_dest)? {
            let src_type_name = to_external(undecorate(of_src.element_type_name()));
            let dest_type_name = to_external(undecorate(of_dest.element_type_name()));
            // HotSpot's two messages: the element is the wrong one among those that the source
            // can have, or the two types have nothing that could be copied but null
            let msg = if InstanceChecker::checkcast(of_dest.name(), of_src.name())? {
                format!(
                    "arraycopy: element type mismatch: can not cast one of the elements of {src_type_name}[] to the type of the destination array, {dest_type_name}"
                )
            } else {
                format!(
                    "arraycopy: type mismatch: can not copy {src_type_name}[] into {dest_type_name}[]"
                )
            };
            set_pending_array_store_exception(&msg)?;
            return Ok(());
        }
        HEAP.set_array_element(
            dest_ref,
            (dest_pos + copied) as i32,
            value_to_set as u32 as u64,
        )?;
        copied += 1;
    }

    Ok(())
}

/// Throws the `ArrayStoreException` of a copy from `src_ref` to `dest_ref`, one of which is no
/// array: the first of the two that is none is named.
fn throw_for_no_array(src_ref: i32, dest_ref: i32) -> Result<()> {
    let src_name = HEAP.get_instance_name(src_ref)?;
    let msg = if !src_name.starts_with('[') {
        format!(
            "arraycopy: source type {} is not an array",
            to_external(&src_name)
        )
    } else {
        format!(
            "arraycopy: destination type {} is not an array",
            to_external(&HEAP.get_instance_name(dest_ref)?)
        )
    };
    set_pending_array_store_exception(&msg)
}

/// Whether an array of the type `of_dest` takes every element that an array of the type
/// `of_src` can have, both of them types of arrays of references: the elements are then
/// copied by the lot, with no look at each.
///
/// Two arrays of one type, and an array of `Object` with any other, need nothing looked up.
/// For two other types the names of their classes tell the first time, and the answer is
/// kept with the type of the destination ([`ArrayType::takes_all_of`]).
fn takes_every_element(of_dest: &'static ArrayType, of_src: &'static ArrayType) -> Result<bool> {
    if std::ptr::eq(of_src, of_dest) || of_dest.takes_any_object() {
        return Ok(true);
    }
    if let Some(takes) = of_dest.takes_all_of(of_src) {
        return Ok(takes);
    }
    let takes = InstanceChecker::checkcast(of_src.name(), of_dest.name())?;
    of_dest.keep_takes_all_of(of_src, takes);
    Ok(takes)
}

fn to_external(internal_name: &str) -> String {
    internal_name.replace('/', ".")
}

/// The type of the elements of an array of the type `of`, a type of arrays of primitives, as
/// Java names it: `int` for `[I`.
fn primitive_element_type_name(of: &ArrayType) -> Result<&'static str> {
    PRIMITIVE_TYPE_BY_CODE
        .get(of.element_type_name())
        .ok_or_else(|| {
            Error::new_execution(&format!("Unknown primitive array type: {}", of.name()))
        })
        .copied()
}

/// `java.lang.System.setIn0(Ljava/io/InputStream;)V`
pub(crate) fn set_in0(input_stream_ref: i32) -> Result<()> {
    let (_, field_ref) = lookup::lookup_for_static_field("java/lang/System", "in")?
        .ok_or_else(|| Error::new_execution("Field System.in not found"))?;
    field_ref.set_raw_value(vec![input_stream_ref])
}

/// `java.lang.System.setOut0(Ljava/io/PrintStream;)V`
pub(crate) fn set_out0(print_stream_ref: i32) -> Result<()> {
    let (_, field_ref) = lookup::lookup_for_static_field("java/lang/System", "out")?
        .ok_or_else(|| Error::new_execution("Field System.out not found"))?;
    field_ref.set_raw_value(vec![print_stream_ref])
}

/// `java.lang.System.setErr0(Ljava/io/PrintStream;)V`
pub(crate) fn set_err0(print_stream_ref: i32) -> Result<()> {
    let (_, field_ref) = lookup::lookup_for_static_field("java/lang/System", "err")?
        .ok_or_else(|| Error::new_execution("Field System.err not found"))?;
    field_ref.set_raw_value(vec![print_stream_ref])
}

/// `java.lang.System.mapLibraryName(Ljava/lang/String;)Ljava/lang/String;`
pub(crate) fn map_library_name(name_ref: i32) -> Result<i32> {
    let name = get_utf8_string_by_ref(name_ref)?;
    let library_name = libloading::library_filename(name).into_string()?;
    let library_name_ref = StringPoolHelper::get_string(&library_name)?;

    Ok(library_name_ref)
}

/// `java.lang.System.registerNatives()V`
pub(crate) fn register_natives() -> Result<()> {
    // todo implement me
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn should_count_nano_time_from_the_start_and_not_from_its_first_call() {
        start_nano_time();
        std::thread::sleep(Duration::from_millis(2));
        // counted from this call, the first one, it would tell of no time at all
        assert!(nano_time().unwrap() >= 2_000_000);
    }

    #[test]
    fn epoch_millis_is_negative_before_the_epoch() {
        assert_eq!(epoch_millis(UNIX_EPOCH + Duration::from_millis(1500)), 1500);
        assert_eq!(
            epoch_millis(UNIX_EPOCH - Duration::from_millis(1500)),
            -1500
        );
        // rounded down, as HotSpot does (1 µs, as Windows' SystemTime counts in 100 ns steps)
        assert_eq!(epoch_millis(UNIX_EPOCH - Duration::from_micros(1)), -1);
    }

    #[test]
    fn should_copy_by_the_lot_between_arrays_of_one_type_and_into_an_array_of_objects() {
        // types of their own for this test, of classes that are not there: a look at a name
        // would fail
        let shapes = ArrayType::of("[Ltest/copy/Shape;");
        let circles = ArrayType::of("[Ltest/copy/Circle;");
        let objects = ArrayType::of("[Ljava/lang/Object;");
        assert!(takes_every_element(shapes, shapes).unwrap());
        assert!(takes_every_element(objects, shapes).unwrap());
        assert!(takes_every_element(objects, ArrayType::of("[[I")).unwrap());
        assert!(takes_every_element(objects, objects).unwrap());

        // two other types: by what was kept for the type of the destination
        shapes.keep_takes_all_of(circles, true);
        circles.keep_takes_all_of(shapes, false);
        assert!(takes_every_element(shapes, circles).unwrap());
        assert!(!takes_every_element(circles, shapes).unwrap());
        // an array of objects gives nothing to an array of another type by the lot
        circles.keep_takes_all_of(objects, false);
        assert!(!takes_every_element(circles, objects).unwrap());
    }

    #[test]
    fn should_name_the_elements_of_an_array_of_primitives_as_java_does() {
        for (type_name, name) in [
            ("[Z", "boolean"),
            ("[B", "byte"),
            ("[S", "short"),
            ("[C", "char"),
            ("[I", "int"),
            ("[F", "float"),
            ("[J", "long"),
            ("[D", "double"),
        ] {
            let of = ArrayType::of(type_name);
            assert_eq!(primitive_element_type_name(of).unwrap(), name);
        }
        assert!(primitive_element_type_name(ArrayType::of("[Ltest/copy/Shape;")).is_err());
    }
}
