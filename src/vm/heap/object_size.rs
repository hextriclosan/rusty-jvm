//! What an object takes of the heap, in bytes: the unit the heap is measured in, by `-Xmx`, by
//! `Runtime.totalMemory()` and `freeMemory()`, and by the collector when it decides to run.
//!
//! The sizes are those HotSpot gives the same objects with its default settings: a header of 12
//! bytes, or of 16 for an array, which holds its length as well; then the fields or the elements,
//! a reference taking 4 bytes; all of it rounded up to a multiple of 8. HotSpot pads between
//! fields of different sizes too, which is left out here. A program therefore fills the heap
//! about as fast as it does on HotSpot, and a limit that suits it there suits it here.
//!
//! They are *not* what an object takes of the memory of this process. The VM keeps an object in
//! maps and vectors of its own, several times the size, so `-Xmx` bounds the Java heap and not
//! the process.

use jdescriptor::TypeDescriptor;

/// The header of an object that is no array.
const INSTANCE_HEADER: u64 = 12;
/// The header of an array.
const ARRAY_HEADER: u64 = 16;
/// What every size is a multiple of.
const ALIGNMENT: u64 = 8;

/// The longest array there is, on HotSpot as well: the two more elements an `int` could count
/// make way for the header there.
pub(crate) const MAX_ARRAY_LENGTH: i32 = i32::MAX - 2;

/// The size of an instance whose fields take `fields` bytes together.
pub(crate) fn of_instance(fields: u64) -> u64 {
    aligned(INSTANCE_HEADER.saturating_add(fields))
}

/// The size of an array of `length` elements of `element` bytes each.
pub(crate) fn of_array(element: u64, length: u64) -> u64 {
    aligned(ARRAY_HEADER.saturating_add(element.saturating_mul(length)))
}

/// What a field of the type `descriptor` takes of its object.
pub(crate) fn of_field(descriptor: &TypeDescriptor) -> u64 {
    match descriptor {
        TypeDescriptor::Boolean | TypeDescriptor::Byte => 1,
        TypeDescriptor::Char | TypeDescriptor::Short => 2,
        TypeDescriptor::Integer | TypeDescriptor::Float => 4,
        TypeDescriptor::Long | TypeDescriptor::Double => 8,
        TypeDescriptor::Object(_) | TypeDescriptor::Array(_, _) => 4,
        TypeDescriptor::Void => 0,
    }
}

/// `size` rounded up to a multiple of [`ALIGNMENT`], or down from the few sizes past what 64 bits
/// hold: no heap has room for those either way.
fn aligned(size: u64) -> u64 {
    size.checked_next_multiple_of(ALIGNMENT)
        .unwrap_or(u64::MAX - (ALIGNMENT - 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_size_instances_as_hotspot_does() {
        assert_eq!(of_instance(0), 16, "java.lang.Object");
        assert_eq!(of_instance(4), 16, "java.lang.Integer");
        assert_eq!(of_instance(8), 24, "java.lang.Long");
        assert_eq!(of_instance(4 + 4 + 1 + 1), 24, "java.lang.String");
    }

    #[test]
    fn should_size_arrays_as_hotspot_does() {
        assert_eq!(of_array(1, 0), 16);
        assert_eq!(of_array(1, 1), 24);
        assert_eq!(of_array(1, 8), 24);
        assert_eq!(of_array(4, 10), 56);
        assert_eq!(of_array(8, 1 << 20), 16 + (8 << 20));
        assert_eq!(
            of_array(8, MAX_ARRAY_LENGTH as u64),
            8 * (i32::MAX as u64 - 2) + 16
        );
    }

    #[test]
    fn should_size_fields_by_their_types() {
        let size_of = |descriptor: &str| of_field(&descriptor.parse().unwrap());
        assert_eq!(size_of("Z"), 1);
        assert_eq!(size_of("B"), 1);
        assert_eq!(size_of("C"), 2);
        assert_eq!(size_of("S"), 2);
        assert_eq!(size_of("I"), 4);
        assert_eq!(size_of("F"), 4);
        assert_eq!(size_of("J"), 8);
        assert_eq!(size_of("D"), 8);
        assert_eq!(size_of("Ljava/lang/String;"), 4);
        assert_eq!(size_of("[[J"), 4);
    }

    #[test]
    fn should_stay_within_64_bits() {
        assert_eq!(of_instance(u64::MAX), u64::MAX - 7);
        assert_eq!(of_array(8, u64::MAX), u64::MAX - 7);
        assert_eq!(of_array(u64::MAX, 2), u64::MAX - 7);
    }
}
