use crate::vm::commons::tables::DashMap;
use crate::vm::error::{Error, Result};
use crate::vm::exception::pending_helpers::set_pending_internal_error;
use crate::vm::execution_engine::static_init::StaticInit;
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::{Array, HeapValue, JavaInstance};
use crate::vm::heap::layout::WORD_BYTES;
use crate::vm::helper::{i64_to_vec, klass, vec_to_i64};
use crate::vm::method_area::java_class::InnerState::Initialized;
use crate::vm::method_area::java_class::STATIC_FIELDS_START;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::safepoint;
use crate::vm::system_native::object_offset::offset_utils::{
    declared_field_offset_by_refs, object_field_offset_by_names, static_field_offset_by_names,
    DeclaredField,
};
use crate::vm::system_native::string::get_utf8_string_by_ref;
use crate::vm::threads;
use jdescriptor::TypeDescriptor;
use std::alloc::{alloc, dealloc, Layout};
use std::ptr;
use std::sync::atomic::{fence, AtomicI16, AtomicI32, AtomicI64, AtomicI8, Ordering};
use std::sync::LazyLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Sizes of live off-heap blocks from `Unsafe.allocateMemory0`, keyed by address. `dealloc` needs
/// the original `Layout`, but `freeMemory0` only receives the address, so we remember the size here.
static ALLOCATIONS: LazyLock<DashMap<i64, usize>> = LazyLock::new(DashMap::default);

enum PutValue {
    I64(i64),
    I32(i32),
    I16(i16),
    U16(u16),
    I8(i8),
}

impl PutValue {
    fn size(&self) -> usize {
        match self {
            PutValue::I64(_) => size_of::<i64>(),
            PutValue::I32(_) => size_of::<i32>(),
            PutValue::I16(_) => size_of::<i16>(),
            PutValue::U16(_) => size_of::<u16>(),
            PutValue::I8(_) => size_of::<i8>(),
        }
    }

    fn to_raw_vec(&self) -> Vec<i32> {
        match self {
            PutValue::I64(value) => i64_to_vec(*value),
            PutValue::I32(value) => vec![*value],
            PutValue::I16(value) => vec![*value as i32],
            PutValue::U16(value) => vec![*value as i32],
            PutValue::I8(value) => vec![*value as i32],
        }
    }

    /// The value as its bits in the lowest bytes. A value smaller than an `int` is extended to
    /// one as its type has it, which is how a field holds it; an array takes only as many of
    /// the lowest bytes as its size.
    fn bits(&self) -> u64 {
        match self {
            PutValue::I64(value) => *value as u64,
            PutValue::I32(value) => *value as u32 as u64,
            PutValue::I16(value) => *value as i32 as u32 as u64,
            PutValue::U16(value) => *value as u64,
            PutValue::I8(value) => *value as i32 as u32 as u64,
        }
    }

    fn write_raw(&self, address: i64) {
        match self {
            PutValue::I64(value) => write_raw(address, *value),
            PutValue::I32(value) => write_raw(address, *value),
            PutValue::I16(value) => write_raw(address, *value),
            PutValue::U16(value) => write_raw(address, *value),
            PutValue::I8(value) => write_raw(address, *value),
        }
    }
}

/// `jdk.internal.misc.Unsafe.registerNatives()V`
pub(crate) fn register_natives() -> Result<()> {
    // todo: implement me
    Ok(())
}

/// `jdk.internal.misc.Unsafe.arrayBaseOffset0(Ljava/lang/Class;)I`
pub(crate) fn array_base_offset0(_this: i32, _array_class: i32) -> Result<i32> {
    // our implementation does not have array header so the offset is 0
    Ok(0)
}

/// `jdk.internal.misc.Unsafe.objectFieldOffset0(Ljava/lang/reflect/Field;)J`
pub(crate) fn object_field_offset0(_this: i32, field_ref: i32) -> Result<i64> {
    let class_ref = HEAP.get_object_field_value(field_ref, "java/lang/reflect/Field", "clazz")?[0];
    let field_name_ref =
        HEAP.get_object_field_value(field_ref, "java/lang/reflect/Field", "name")?[0];

    let klass = klass(class_ref)?;
    let field_name = get_utf8_string_by_ref(field_name_ref)?;

    object_field_offset_by_names(klass.this_class_name(), &field_name)
}

/// `jdk.internal.misc.Unsafe.objectFieldOffset1(Ljava/lang/Class;Ljava/lang/String;)J` (JDK 25)
///
/// Like HotSpot, takes any field the class declares under that name, static ones included, and
/// raises an `InternalError` without a message when there is none.
pub(crate) fn object_field_offset1(_this: i32, class_ref: i32, string_ref: i32) -> Result<i64> {
    match declared_field_offset_by_refs(class_ref, string_ref)? {
        DeclaredField::Instance(offset) | DeclaredField::Static(offset) => Ok(offset),
        DeclaredField::NotFound => {
            set_pending_internal_error()?;
            Ok(0)
        }
    }
}

/// `jdk.internal.misc.Unsafe.knownObjectFieldOffset0(Ljava/lang/Class;Ljava/lang/String;)J`
/// (JDK 26+)
///
/// Replacement of `objectFieldOffset1`: reports a missing field as `-1` and a static one as `-2`
/// instead of throwing, leaving the Java side to raise the error.
pub(crate) fn known_object_field_offset0(
    _this: i32,
    class_ref: i32,
    string_ref: i32,
) -> Result<i64> {
    const NOT_FOUND: i64 = -1;
    const STATIC_FIELD: i64 = -2;

    Ok(
        match declared_field_offset_by_refs(class_ref, string_ref)? {
            DeclaredField::Instance(offset) => offset,
            DeclaredField::Static(_) => STATIC_FIELD,
            DeclaredField::NotFound => NOT_FOUND,
        },
    )
}

/// `jdk.internal.misc.Unsafe.staticFieldOffset0(Ljava/lang/reflect/Field;)J`
pub(crate) fn static_field_offset0(_this: i32, field_ref: i32) -> Result<i64> {
    let class_ref = HEAP.get_object_field_value(field_ref, "java/lang/reflect/Field", "clazz")?[0];
    let field_name_ref =
        HEAP.get_object_field_value(field_ref, "java/lang/reflect/Field", "name")?[0];

    let klass = klass(class_ref)?;
    let field_name = get_utf8_string_by_ref(field_name_ref)?;

    static_field_offset_by_names(klass.this_class_name(), &field_name)
}

/// `jdk.internal.misc.Unsafe.staticFieldBase0(Ljava/lang/reflect/Field;)Ljava/lang/Object;`
pub(crate) fn static_field_base0(_this: i32, field_ref: i32) -> Result<i32> {
    let class_ref = HEAP.get_object_field_value(field_ref, "java/lang/reflect/Field", "clazz")?[0];
    Ok(class_ref)
}

/// What an access of `Unsafe` by an object and an offset goes to.
///
/// | The object | The offset | The access is of |
/// |---|---|---|
/// | an array | of a byte, counted from the first element | the bytes of the value, from there on |
/// | a class mirror | that of a static field, [`STATIC_FIELDS_START`] and up | the static field of the class that it mirrors |
/// | any other object | eight times the word of a field | the word of the field |
///
/// The object tells which of the three it is, and the offset of a field is its word
/// ([`find_field_offset`]). So no name is read or looked up for an access: not the name of the
/// class of the object, and not the name of the field.
///
/// [`find_field_offset`]: crate::vm::method_area::java_class::JavaClass::find_field_offset
enum Part<'a> {
    /// The elements of an array, and the offset of the first byte of the value in them.
    Elements(&'a Array, usize),
    /// An instance, and the word of the field in it.
    Word(&'a JavaInstance, usize),
    /// A static field of the class that the object mirrors.
    Static,
}

impl<'a> Part<'a> {
    /// The part of `object` that an access at `offset` goes to. `None` if nothing of the
    /// object is at that offset: it is negative, or it is in the header of an instance.
    fn of(object: HeapValue<'a>, offset: i64) -> Option<Self> {
        match object {
            HeapValue::Arr(array) => Some(Part::Elements(array, usize::try_from(offset).ok()?)),
            HeapValue::Object(mirror)
                if offset >= STATIC_FIELDS_START && mirror.mirrored_klass_id().is_some() =>
            {
                Some(Part::Static)
            }
            // An access of a value smaller than an `int` may come with an offset into the word
            // of its field, or with one that it has aligned (`offset & ~3`): either divides
            // back to the word.
            HeapValue::Object(instance) => {
                let word = usize::try_from(offset / WORD_BYTES).ok();
                Some(Part::Word(instance, word.filter(|word| *word > 0)?))
            }
        }
    }
}

/// The bits of a value of `size` bytes that a word of an instance holds: a value of eight
/// bytes is all of the word, and a smaller one is in its lower half.
fn held_in_a_word(word: u64, size: usize) -> u64 {
    match size {
        8 => word,
        _ => word as u32 as u64,
    }
}

/// The bits of a value that a static field gives as chunks.
fn bits_of(chunks: &[i32]) -> u64 {
    match chunks {
        [] => 0,
        [narrow] => *narrow as u32 as u64,
        wide => vec_to_i64(wide) as u64,
    }
}

/// The chunks that a static field takes a value of `size` bytes as.
fn chunks_of(bits: u64, size: usize) -> Vec<i32> {
    match size {
        8 => i64_to_vec(bits as i64),
        _ => vec![bits as u32 as i32],
    }
}

/// The error of an access of `size` bytes at `offset` of the object `obj_ref` refers to,
/// where the object has no such bytes, or there is no object.
fn nothing_at(obj_ref: i32, offset: i64, size: usize) -> Error {
    Error::new_execution(&format!(
        "Unsafe: no value of {size} bytes at offset {offset} of the object {obj_ref}"
    ))
}

/// The value of `size` bytes at `offset` of the object `obj_ref` refers to, as its bits in the
/// lowest bytes of what is returned. It takes one look at the object.
fn load(obj_ref: i32, offset: i64, size: usize) -> Result<u64> {
    let held = HEAP.inspect(obj_ref, |object| {
        Some(match Part::of(object, offset)? {
            Part::Elements(array, at) => Some(array.load_at(at, size)?),
            Part::Word(instance, word) => Some(held_in_a_word(instance.load(word)?, size)),
            Part::Static => None,
        })
    });
    match held.flatten() {
        Some(Some(bits)) => Ok(bits),
        Some(None) => {
            let field = klass(obj_ref)?.get_static_field_by_offset(offset)?;
            Ok(bits_of(&field.raw_value()?))
        }
        None => Err(nothing_at(obj_ref, offset, size)),
    }
}

/// Sets what is at `offset` of the object `obj_ref` refers to, to `value`.
fn store(obj_ref: i32, offset: i64, value: PutValue) -> Result<()> {
    let (size, bits) = (value.size(), value.bits());
    let stored = HEAP.inspect(obj_ref, |object| {
        Some(match Part::of(object, offset)? {
            Part::Elements(array, at) => Some(array.store_at(at, size, bits)?),
            Part::Word(instance, word) => Some(instance.store(word, bits)?),
            Part::Static => None,
        })
    });
    match stored.flatten() {
        Some(Some(())) => Ok(()),
        Some(None) => {
            let field = klass(obj_ref)?.get_static_field_by_offset(offset)?;
            field.set_raw_value(value.to_raw_vec())
        }
        None => Err(nothing_at(obj_ref, offset, size)),
    }
}

/// Sets the value of `size` bytes at `offset` of the object `obj_ref` refers to, to `new` if
/// it is `expected`, as one step that no other thread gets between. Returns what was there,
/// and whether it was set. The values are bits, as [`load`] gives them.
fn exchange(
    obj_ref: i32,
    offset: i64,
    size: usize,
    expected: u64,
    new: u64,
) -> Result<(u64, bool)> {
    let exchanged = HEAP.inspect(obj_ref, |object| {
        Some(match Part::of(object, offset)? {
            Part::Elements(array, at) => Some(array.exchange_at(at, size, expected, new)?),
            Part::Word(instance, word) => Some(instance.exchange(word, expected, new)?),
            Part::Static => None,
        })
    });
    match exchanged.flatten() {
        Some(Some(done)) => Ok(done),
        // A `Class<T>` with the offset of a static field is a static field of T. It is one
        // compare-and-exchange of the word of the field, and so atomic too (`getAndAddInt` on
        // the counter of `Thread$ThreadNumbering`, from threads that are made at once).
        Some(None) => {
            let field = klass(obj_ref)?.get_static_field_by_offset(offset)?;
            let (held, swapped) =
                field.compare_and_exchange(&chunks_of(expected, size), &chunks_of(new, size))?;
            Ok((bits_of(&held), swapped))
        }
        None => Err(nothing_at(obj_ref, offset, size)),
    }
}

/// `jdk.internal.misc.Unsafe.compareAndSetInt(Ljava/lang/Object;JII)Z`
pub(crate) fn compare_and_set_int(
    this: i32,
    obj_ref: i32,
    offset: i64,
    expected: i32,
    x: i32,
) -> Result<bool> {
    let (swapped, _witness) = compare_and_x_int(this, obj_ref, offset, expected, x)?;
    Ok(swapped)
}

/// `jdk.internal.misc.Unsafe.compareAndExchangeInt(Ljava/lang/Object;JII)I`
///
/// Like `compareAndSetInt` but returns the *witness* value (the value found in the field), which
/// equals `expected` on success. `ForkJoinPool` uses this to advance task/queue status words.
pub(crate) fn compare_and_exchange_int(
    this: i32,
    obj_ref: i32,
    offset: i64,
    expected: i32,
    x: i32,
) -> Result<i32> {
    let (_swapped, witness) = compare_and_x_int(this, obj_ref, offset, expected, x)?;
    Ok(witness)
}

/// Shared compare-and-swap for 32-bit slots (`int` and object references alike). Returns
/// `(swapped, witness)` where `witness` is the value the field held before the attempt.
fn compare_and_x_int(
    _this: i32,
    obj_ref: i32,
    offset: i64,
    expected: i32,
    x: i32,
) -> Result<(bool, i32)> {
    if obj_ref == 0 {
        let atomic: &AtomicI32 = raw_atomic(offset)?;
        return match atomic.compare_exchange(expected, x, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(witness) => Ok((true, witness)),
            Err(witness) => Ok((false, witness)),
        };
    }
    // The witness is what was there before; `compareAndExchange*` returns it, and the loops
    // that go by it (`updateAndGet`, ForkJoin) need it to be right.
    let (held, swapped) = exchange(
        obj_ref,
        offset,
        size_of::<i32>(),
        expected as u32 as u64,
        x as u32 as u64,
    )?;
    Ok((swapped, held as u32 as i32))
}

/// `jdk.internal.misc.Unsafe.compareAndExchangeByte(Ljava/lang/Object;JBB)B`
///
/// Every CAS on a `byte` or a `boolean` comes down to this. The JDK implements it in Java by
/// swapping the whole `int` around the value, but here a field has a slot of its own and an array
/// ends with its last element, so the VM runs it instead and swaps the value alone; see
/// [`is_intrinsic`](crate::vm::system_native::dispatcher::is_intrinsic).
pub(crate) fn compare_and_exchange_byte(
    _this: i32,
    obj_ref: i32,
    offset: i64,
    expected: i8,
    x: i8,
) -> Result<i8> {
    if obj_ref == 0 {
        let atomic: &AtomicI8 = raw_atomic(offset)?;
        return Ok(atomic
            .compare_exchange(expected, x, Ordering::SeqCst, Ordering::SeqCst)
            .unwrap_or_else(|witness| witness));
    }
    Ok(
        compare_and_exchange_narrow(obj_ref, offset, size_of::<i8>(), expected.into(), x.into())?
            as i8,
    )
}

/// `jdk.internal.misc.Unsafe.compareAndExchangeShort(Ljava/lang/Object;JSS)S`
///
/// Like [`compare_and_exchange_byte`], for a `short`, and a `char`, which
/// `compareAndExchangeChar` passes as the `short` of the same bits.
pub(crate) fn compare_and_exchange_short(
    _this: i32,
    obj_ref: i32,
    offset: i64,
    expected: i16,
    x: i16,
) -> Result<i16> {
    if obj_ref == 0 {
        let atomic: &AtomicI16 = raw_atomic(offset)?;
        return Ok(atomic
            .compare_exchange(expected, x, Ordering::SeqCst, Ordering::SeqCst)
            .unwrap_or_else(|witness| witness));
    }
    Ok(
        compare_and_exchange_narrow(obj_ref, offset, size_of::<i16>(), expected.into(), x.into())?
            as i16,
    )
}

/// Swaps the `size`-byte value at `offset` of `obj_ref` for `x` if it is `expected`, and gives the
/// value found, which the caller truncates to `size` bytes.
///
/// `expected` and `x` come sign-extended. A field's slot and an array hold the value extended as
/// their type is, a `char` with zeros, so `expected` is extended that way to compare.
fn compare_and_exchange_narrow(
    obj_ref: i32,
    offset: i64,
    size: usize,
    expected: i32,
    x: i32,
) -> Result<i32> {
    let class_name = HEAP.get_instance_name(obj_ref)?;
    let (old, _swapped) = if class_name.starts_with('[') {
        let expected = if class_name == "[C" {
            expected as u16 as i32
        } else {
            expected
        };
        HEAP.compare_and_exchange_array_by_raw_offset(
            obj_ref,
            offset as usize,
            size,
            &[expected],
            &[x],
        )?
    } else if class_name == "java/lang/Class" && offset >= STATIC_FIELDS_START {
        let t_jc = klass(obj_ref)?;
        let field_type = t_jc.get_static_field_descriptor_by_offset(offset)?;
        t_jc.get_static_field_by_offset(offset)?
            .compare_and_exchange(
                &[extend_as(field_type, expected)?],
                &[extend_as(field_type, x)?],
            )?
    } else {
        let klass = CLASSES.get(class_name.as_str())?;
        let (declaring_class, field_name) = klass.get_field_name_by_offset(offset)?;
        let declaring_class_jc = CLASSES.get(&declaring_class)?;
        let field_type = declaring_class_jc
            .instance_field_descriptor(&field_name)
            .ok_or_else(|| {
                Error::new_execution(&format!(
                    "No instance field {declaring_class}.{field_name} at offset {offset}"
                ))
            })?;
        HEAP.compare_and_exchange_object_field(
            obj_ref,
            &declaring_class,
            &field_name,
            &[extend_as(field_type, expected)?],
            &[extend_as(field_type, x)?],
        )?
    };

    old.first().copied().ok_or_else(|| {
        Error::new_execution(&format!(
            "compare-and-exchange returned no prior value for offset {offset} on {class_name}"
        ))
    })
}

/// `value`, of a type narrower than an `int`, extended as a field of `field_type` holds it.
fn extend_as(field_type: &TypeDescriptor, value: i32) -> Result<i32> {
    match field_type {
        TypeDescriptor::Boolean | TypeDescriptor::Byte => Ok(value as i8 as i32),
        TypeDescriptor::Short => Ok(value as i16 as i32),
        TypeDescriptor::Char => Ok(value as u16 as i32),
        _ => Err(Error::new_execution(&format!(
            "sub-word compare-and-exchange on a field of type {field_type}"
        ))),
    }
}

/// `jdk.internal.misc.Unsafe.compareAndSetReference(Ljava/lang/Object;JLjava/lang/Object;Ljava/lang/Object;)Z`
pub(crate) fn compare_and_set_reference(
    this: i32,
    obj_ref: i32,
    offset: i64,
    expected: i32,
    x: i32,
) -> Result<bool> {
    compare_and_set_int(this, obj_ref, offset, expected, x)
}

/// `jdk.internal.misc.Unsafe.compareAndExchangeReference(Ljava/lang/Object;JLjava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;`
///
/// Reference-typed sibling of [`compare_and_exchange_int`]; returns the witness reference. Used by
/// `ForkJoinPool`'s work-queue slot updates.
pub(crate) fn compare_and_exchange_reference(
    this: i32,
    obj_ref: i32,
    offset: i64,
    expected: i32,
    x: i32,
) -> Result<i32> {
    compare_and_exchange_int(this, obj_ref, offset, expected, x)
}

/// `jdk.internal.misc.Unsafe.getReference(Ljava/lang/Object;J)Ljava/lang/Object;`
pub(crate) fn get_reference(_this: i32, obj_ref: i32, offset: i64) -> Result<i32> {
    Ok(load(obj_ref, offset, size_of::<i32>())? as u32 as i32)
}

// todo: thread-safety - not volatile
/// `jdk.internal.misc.Unsafe.getReferenceVolatile(Ljava/lang/Object;J)Ljava/lang/Object;`
pub(crate) fn get_reference_volatile(this: i32, obj_ref: i32, offset: i64) -> Result<i32> {
    get_reference(this, obj_ref, offset)
}

/// `jdk.internal.misc.Unsafe.getByte(Ljava/lang/Object;J)B`
pub(crate) fn get_byte(_this: i32, obj_ref: i32, offset: i64) -> Result<i8> {
    if obj_ref == 0 {
        return Ok(read_raw(offset));
    }
    Ok(load(obj_ref, offset, size_of::<i8>())? as u8 as i8)
}

/// `jdk.internal.misc.Unsafe.getShort(Ljava/lang/Object;J)S`
pub(crate) fn get_short(_this: i32, obj_ref: i32, offset: i64) -> Result<i16> {
    if obj_ref == 0 {
        return Ok(read_raw(offset));
    }
    Ok(load(obj_ref, offset, size_of::<i16>())? as u16 as i16)
}

/// `jdk.internal.misc.Unsafe.getChar(Ljava/lang/Object;J)C`
pub(crate) fn get_char(_this: i32, obj_ref: i32, offset: i64) -> Result<u16> {
    if obj_ref == 0 {
        return Ok(read_raw(offset));
    }
    Ok(load(obj_ref, offset, size_of::<u16>())? as u16)
}

/// `jdk.internal.misc.Unsafe.getInt(Ljava/lang/Object;J)I`
pub(crate) fn get_int(_this: i32, obj_ref: i32, offset: i64) -> Result<i32> {
    if obj_ref == 0 {
        return Ok(read_raw(offset));
    }
    Ok(load(obj_ref, offset, size_of::<i32>())? as u32 as i32)
}

// todo: thread-safety - not volatile
/// `jdk.internal.misc.Unsafe.getIntVolatile(Ljava/lang/Object;J)I`
pub(crate) fn get_int_volatile(this: i32, obj_ref: i32, offset: i64) -> Result<i32> {
    get_int(this, obj_ref, offset)
}

/// `jdk.internal.misc.Unsafe.getBoolean(Ljava/lang/Object;J)Z`
pub(crate) fn get_boolean(this: i32, obj_ref: i32, offset: i64) -> Result<bool> {
    Ok(get_byte(this, obj_ref, offset)? != 0)
}

// todo: thread-safety - not volatile
/// `jdk.internal.misc.Unsafe.getBooleanVolatile(Ljava/lang/Object;J)Z`
pub(crate) fn get_boolean_volatile(this: i32, obj_ref: i32, offset: i64) -> Result<bool> {
    get_boolean(this, obj_ref, offset)
}

// todo: thread-safety - not volatile
/// `jdk.internal.misc.Unsafe.getByteVolatile(Ljava/lang/Object;J)B`
pub(crate) fn get_byte_volatile(this: i32, obj_ref: i32, offset: i64) -> Result<i8> {
    get_byte(this, obj_ref, offset)
}

// todo: thread-safety - not volatile
/// `jdk.internal.misc.Unsafe.getShortVolatile(Ljava/lang/Object;J)S`
pub(crate) fn get_short_volatile(this: i32, obj_ref: i32, offset: i64) -> Result<i16> {
    get_short(this, obj_ref, offset)
}

// todo: thread-safety - not volatile
/// `jdk.internal.misc.Unsafe.getCharVolatile(Ljava/lang/Object;J)C`
pub(crate) fn get_char_volatile(this: i32, obj_ref: i32, offset: i64) -> Result<u16> {
    get_char(this, obj_ref, offset)
}

/// `jdk.internal.misc.Unsafe.getFloat(Ljava/lang/Object;J)F`
///
/// A `float` is held as its bits, in the slot or the four bytes an `int` would take.
pub(crate) fn get_float(this: i32, obj_ref: i32, offset: i64) -> Result<f32> {
    Ok(f32::from_bits(get_int(this, obj_ref, offset)? as u32))
}

// todo: thread-safety - not volatile
/// `jdk.internal.misc.Unsafe.getFloatVolatile(Ljava/lang/Object;J)F`
pub(crate) fn get_float_volatile(this: i32, obj_ref: i32, offset: i64) -> Result<f32> {
    get_float(this, obj_ref, offset)
}

/// `jdk.internal.misc.Unsafe.getDouble(Ljava/lang/Object;J)D`
///
/// A `double` is held as its bits, in the slots or the eight bytes a `long` would take.
pub(crate) fn get_double(this: i32, obj_ref: i32, offset: i64) -> Result<f64> {
    Ok(f64::from_bits(get_long(this, obj_ref, offset)? as u64))
}

// todo: thread-safety - not volatile
/// `jdk.internal.misc.Unsafe.getDoubleVolatile(Ljava/lang/Object;J)D`
pub(crate) fn get_double_volatile(this: i32, obj_ref: i32, offset: i64) -> Result<f64> {
    get_double(this, obj_ref, offset)
}

/// `jdk.internal.misc.Unsafe.getLong(Ljava/lang/Object;J)J`
pub(crate) fn get_long(_this: i32, obj_ref: i32, offset: i64) -> Result<i64> {
    if obj_ref == 0 {
        return Ok(read_raw(offset));
    }
    Ok(load(obj_ref, offset, size_of::<i64>())? as i64)
}

// todo: thread-safety - not volatile
/// `jdk.internal.misc.Unsafe.getLongVolatile(Ljava/lang/Object;J)J`
pub(crate) fn get_long_volatile(this: i32, obj_ref: i32, offset: i64) -> Result<i64> {
    get_long(this, obj_ref, offset)
}

/// `jdk.internal.misc.Unsafe.compareAndSetLong(Ljava/lang/Object;JJJ)Z`
pub(crate) fn compare_and_set_long(
    this: i32,
    obj_ref: i32,
    offset: i64,
    expected: i64,
    x: i64,
) -> Result<bool> {
    let (updated, _old_value) = compare_and_x_long(this, obj_ref, offset, expected, x)?;
    Ok(updated)
}

/// `jdk.internal.misc.Unsafe.compareAndExchangeLong(Ljava/lang/Object;JJJ)J`
pub(crate) fn compare_and_exchange_long(
    this: i32,
    obj_ref: i32,
    offset: i64,
    expected: i64,
    x: i64,
) -> Result<i64> {
    let (_updated, old_value) = compare_and_x_long(this, obj_ref, offset, expected, x)?;
    Ok(old_value)
}

fn compare_and_x_long(
    _this: i32,
    obj_ref: i32,
    offset: i64,
    expected: i64,
    x: i64,
) -> Result<(bool, i64)> {
    if obj_ref == 0 {
        let atomic: &AtomicI64 = raw_atomic(offset)?;
        return match atomic.compare_exchange(expected, x, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(witness) => Ok((true, witness)),
            Err(witness) => Ok((false, witness)),
        };
    }

    let (held, swapped) = exchange(obj_ref, offset, size_of::<i64>(), expected as u64, x as u64)?;
    Ok((swapped, held as i64))
}

/// `jdk.internal.misc.Unsafe.putReference(Ljava/lang/Object;JLjava/lang/Object;)V`
pub(crate) fn put_reference(_this: i32, obj_ref: i32, offset: i64, ref_value: i32) -> Result<()> {
    store(obj_ref, offset, PutValue::I32(ref_value))
}

// todo: thread-safety - not volatile
/// `jdk.internal.misc.Unsafe.putReferenceVolatile(Ljava/lang/Object;JLjava/lang/Object;)V`
pub(crate) fn put_reference_volatile(
    this: i32,
    obj_ref: i32,
    offset: i64,
    ref_value: i32,
) -> Result<()> {
    put_reference(this, obj_ref, offset, ref_value)
}

/// `jdk.internal.misc.Unsafe.putChar(Ljava/lang/Object;JC)V`
pub(crate) fn put_char(_this: i32, obj_ref: i32, offset: i64, x: u16) -> Result<()> {
    put_value(obj_ref, offset, PutValue::U16(x))
}

/// `jdk.internal.misc.Unsafe.putByte(Ljava/lang/Object;JB)V`
pub(crate) fn put_byte(_this: i32, obj_ref: i32, offset: i64, x: i8) -> Result<()> {
    put_value(obj_ref, offset, PutValue::I8(x))
}

/// `jdk.internal.misc.Unsafe.putShort(Ljava/lang/Object;JS)V`
pub(crate) fn put_short(_this: i32, obj_ref: i32, offset: i64, x: i16) -> Result<()> {
    put_value(obj_ref, offset, PutValue::I16(x))
}

/// `jdk.internal.misc.Unsafe.putInt(Ljava/lang/Object;JI)V`
pub(crate) fn put_int(_this: i32, obj_ref: i32, offset: i64, x: i32) -> Result<()> {
    put_value(obj_ref, offset, PutValue::I32(x))
}

// todo: thread-safety - not volatile
/// `jdk.internal.misc.Unsafe.putIntVolatile(Ljava/lang/Object;JI)V`
pub(crate) fn put_int_volatile(_this: i32, obj_ref: i32, offset: i64, x: i32) -> Result<()> {
    put_int(_this, obj_ref, offset, x)
}

/// `jdk.internal.misc.Unsafe.putLong(Ljava/lang/Object;JJ)V`
pub(crate) fn put_long(_this: i32, obj_ref: i32, offset: i64, x: i64) -> Result<()> {
    put_value(obj_ref, offset, PutValue::I64(x))
}

// todo: thread-safety - not volatile
/// `jdk.internal.misc.Unsafe.putLongVolatile(Ljava/lang/Object;JJ)V`
pub(crate) fn put_long_volatile(this: i32, obj_ref: i32, offset: i64, x: i64) -> Result<()> {
    put_long(this, obj_ref, offset, x)
}

/// `jdk.internal.misc.Unsafe.putBoolean(Ljava/lang/Object;JZ)V`
pub(crate) fn put_boolean(this: i32, obj_ref: i32, offset: i64, x: bool) -> Result<()> {
    put_byte(this, obj_ref, offset, x as i8)
}

// todo: thread-safety - not volatile
/// `jdk.internal.misc.Unsafe.putBooleanVolatile(Ljava/lang/Object;JZ)V`
pub(crate) fn put_boolean_volatile(this: i32, obj_ref: i32, offset: i64, x: bool) -> Result<()> {
    put_boolean(this, obj_ref, offset, x)
}

// todo: thread-safety - not volatile
/// `jdk.internal.misc.Unsafe.putByteVolatile(Ljava/lang/Object;JB)V`
pub(crate) fn put_byte_volatile(this: i32, obj_ref: i32, offset: i64, x: i8) -> Result<()> {
    put_byte(this, obj_ref, offset, x)
}

// todo: thread-safety - not volatile
/// `jdk.internal.misc.Unsafe.putShortVolatile(Ljava/lang/Object;JS)V`
pub(crate) fn put_short_volatile(this: i32, obj_ref: i32, offset: i64, x: i16) -> Result<()> {
    put_short(this, obj_ref, offset, x)
}

// todo: thread-safety - not volatile
/// `jdk.internal.misc.Unsafe.putCharVolatile(Ljava/lang/Object;JC)V`
pub(crate) fn put_char_volatile(this: i32, obj_ref: i32, offset: i64, x: u16) -> Result<()> {
    put_char(this, obj_ref, offset, x)
}

/// `jdk.internal.misc.Unsafe.putFloat(Ljava/lang/Object;JF)V`
pub(crate) fn put_float(this: i32, obj_ref: i32, offset: i64, x: f32) -> Result<()> {
    put_int(this, obj_ref, offset, x.to_bits() as i32)
}

// todo: thread-safety - not volatile
/// `jdk.internal.misc.Unsafe.putFloatVolatile(Ljava/lang/Object;JF)V`
pub(crate) fn put_float_volatile(this: i32, obj_ref: i32, offset: i64, x: f32) -> Result<()> {
    put_float(this, obj_ref, offset, x)
}

/// `jdk.internal.misc.Unsafe.putDouble(Ljava/lang/Object;JD)V`
pub(crate) fn put_double(this: i32, obj_ref: i32, offset: i64, x: f64) -> Result<()> {
    put_long(this, obj_ref, offset, x.to_bits() as i64)
}

// todo: thread-safety - not volatile
/// `jdk.internal.misc.Unsafe.putDoubleVolatile(Ljava/lang/Object;JD)V`
pub(crate) fn put_double_volatile(this: i32, obj_ref: i32, offset: i64, x: f64) -> Result<()> {
    put_double(this, obj_ref, offset, x)
}

fn put_value(obj_ref: i32, offset: i64, value: PutValue) -> Result<()> {
    if obj_ref == 0 {
        value.write_raw(offset);
        Ok(())
    } else {
        store(obj_ref, offset, value)
    }
}

/// The atomic at the absolute `address`. Unsafe requires CAS addresses to be aligned to the value's
/// size, and an atomic access to a misaligned address is undefined behaviour in Rust, so a
/// misaligned address is an error.
fn raw_atomic<'a, A>(address: i64) -> Result<&'a A> {
    let ptr = address as usize as *const A;
    if !ptr.is_aligned() {
        return Err(Error::new_execution(&format!(
            "misaligned address {address:#x} for an atomic access of {} bytes",
            size_of::<A>()
        )));
    }
    Ok(unsafe { &*ptr })
}

fn write_raw<T: Copy>(address: i64, value: T) {
    let ptr = address as usize as *mut u8;
    let src = &value as *const T as *const u8;
    unsafe { ptr::copy(src, ptr, size_of::<T>()) };
}

fn read_raw<T: Copy>(address: i64) -> T {
    let ptr = address as usize as *const T;
    unsafe {
        let ptr = ptr.add(0);
        ptr.read_unaligned()
    }
}

/// `jdk.internal.misc.Unsafe.arrayIndexScale0(Ljava/lang/Class;)I`
pub(crate) fn array_index_scale0(_this: i32, class_ref: i32) -> Result<i32> {
    let klass = klass(class_ref)?;
    Ok(match klass.this_class_name().as_str() {
        "[B" => 1,
        "[C" => 2,
        "[D" => 8,
        "[F" => 4,
        "[I" => 4,
        "[J" => 8,
        "[S" => 2,
        "[Z" => 1,
        _ => 4,
    })
}

/// `jdk.internal.misc.Unsafe.fullFence()V`
pub(crate) fn full_fence(_this: i32) -> Result<()> {
    fence(Ordering::SeqCst);
    Ok(())
}

/// `jdk.internal.misc.Unsafe.ensureClassInitialized0(Ljava/lang/Class;)V`
pub(crate) fn ensure_class_initialized0(_this: i32, class_ref: i32) -> Result<()> {
    let klass = klass(class_ref)?;
    StaticInit::initialize(klass.this_class_name())
}

/// `jdk.internal.misc.Unsafe.shouldBeInitialized0(Ljava/lang/Class;)Z`
pub(crate) fn should_be_initialized0(_this: i32, class_ref: i32) -> Result<bool> {
    let klass = klass(class_ref)?;
    let guard = safepoint::lock(klass.static_fields_init_state());
    Ok(guard.get_inner_state() != Initialized)
}

/// `jdk.internal.misc.Unsafe.allocateMemory0(J)J`
pub(crate) fn allocate_memory0(_this: i32, bytes: i64) -> Result<i64> {
    if bytes == 0 {
        return Ok(0);
    }
    let size = bytes as usize;
    let layout = allocation_layout(size)?;
    let ptr = unsafe { alloc(layout) };
    if ptr.is_null() {
        return Err(Error::new_native("Failed to allocate memory"));
    }

    let address = ptr as usize as i64;
    ALLOCATIONS.insert(address, size);
    Ok(address)
}

/// `jdk.internal.misc.Unsafe.freeMemory0(J)V`
///
/// Frees a block previously returned by [`allocate_memory0`]. Now reachable because `Reference`
/// semantics work (a `Cleaner` freeing native memory, e.g. a mapped buffer, calls this). `free(0)`
/// is a no-op; an untracked address (never allocated here, or already freed) is ignored rather than
/// risking a bad `dealloc`.
pub(crate) fn free_memory0(_this: i32, address: i64) -> Result<()> {
    if address == 0 {
        return Ok(());
    }
    if let Some((_, size)) = ALLOCATIONS.remove(&address) {
        unsafe { dealloc(address as usize as *mut u8, allocation_layout(size)?) };
    }
    Ok(())
}

/// The layout of an `allocateMemory0` block of `size` bytes. Unsafe promises a block aligned for
/// all value types; like HotSpot's `malloc`, we align to 16.
fn allocation_layout(size: usize) -> Result<Layout> {
    Layout::from_size_align(size, 16).map_err(|_| Error::new_native("Invalid memory allocation"))
}

// Todo: for all *_ref/offset pairs:
//  *_ref is 0 means that corresponding offset represents absolute address, otherwise it is relative within the object
/// `jdk.internal.misc.Unsafe.copyMemory0(Ljava/lang/Object;JLjava/lang/Object;JJ)V`
pub(crate) fn copy_memory0(
    _this: i32,
    src_base_ref: i32,
    src_offset: i64,
    dest_base_ref: i32,
    dest_offset: i64,
    bytes: i64,
) -> Result<()> {
    // Unsafe.copyMemory has already checked that both bases are null or primitive arrays and that
    // the offsets and size are not negative
    let bytes = bytes as usize;
    if src_base_ref != 0 {
        // The source is copied out before any of it is written to the destination, which gives
        // memmove semantics when the two are ranges of one array that overlap
        let to_copy = HEAP.get_array_bytes(src_base_ref, src_offset as usize, bytes)?;

        if dest_base_ref == 0 {
            // dest_offset is absolute address
            unsafe {
                let src = to_copy.as_ptr();
                let dst = dest_offset as usize as *mut u8;
                let len = to_copy.len();
                ptr::copy(src, dst, len);
            }
        } else {
            HEAP.set_array_bytes(dest_base_ref, dest_offset as usize, &to_copy)?;
        }
    } else {
        if dest_base_ref == 0 {
            // both are absolute addresses; ptr::copy handles overlapping ranges like memmove
            unsafe {
                ptr::copy(
                    src_offset as usize as *const u8,
                    dest_offset as usize as *mut u8,
                    bytes,
                );
            }
        } else {
            let to_copy =
                unsafe { std::slice::from_raw_parts(src_offset as usize as *const u8, bytes) };
            HEAP.set_array_bytes(dest_base_ref, dest_offset as usize, to_copy)?;
        }
    }

    Ok(())
}

/// `jdk.internal.misc.Unsafe.copySwapMemory0(Ljava/lang/Object;JLjava/lang/Object;JJJ)V`
pub(crate) fn copy_swap_memory0(
    _this: i32,
    src_base_ref: i32,
    src_offset: i64,
    dest_base_ref: i32,
    dest_offset: i64,
    bytes: i64,
    elem_size: i64,
) -> Result<()> {
    // Unsafe.copySwapMemory has already checked that both bases are null or primitive arrays, that
    // the offsets and size are not negative, and that the size is a multiple of an element size
    // of 2, 4 or 8
    let total_bytes = bytes as usize;
    let elem_size = elem_size as usize;

    // Copying the source out first gives memmove semantics for overlapping ranges
    let src_data = if src_base_ref == 0 {
        unsafe {
            std::slice::from_raw_parts(src_offset as usize as *const u8, total_bytes).to_vec()
        }
    } else {
        HEAP.get_array_bytes(src_base_ref, src_offset as usize, total_bytes)?
    };

    let swapped = src_data
        .chunks_exact(elem_size)
        .flat_map(|chunk| chunk.iter().rev().copied())
        .collect::<Vec<_>>();
    if dest_base_ref == 0 {
        unsafe {
            ptr::copy(
                swapped.as_ptr(),
                dest_offset as usize as *mut u8,
                swapped.len(),
            );
        }
    } else {
        HEAP.set_array_bytes(dest_base_ref, dest_offset as usize, &swapped)?;
    }

    Ok(())
}

/// `jdk.internal.misc.Unsafe.park(ZJ)V`
///
/// Blocks the calling thread until it is unparked, interrupted, or the (optional) timeout elapses —
/// the primitive behind `LockSupport.park`. `time == 0 && !is_absolute` means "no timeout"; a
/// relative `time` is in nanoseconds; an absolute `time` is a deadline in milliseconds since the
/// epoch. The thread parks by a permit of its own ([`threads::Parker`]): a prior `unpark` makes
/// the next park return immediately. Spurious wakeups are allowed by the contract.
pub(crate) fn park(_this: i32, is_absolute: bool, time: i64) -> Result<()> {
    if !is_absolute {
        if time == 0 {
            threads::park(None);
        } else {
            threads::park(Some(Duration::from_nanos(time as u64)));
        }
    } else {
        let now_millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let deadline_millis = time.max(0) as u128;
        if deadline_millis > now_millis {
            let timeout = Duration::from_millis((deadline_millis - now_millis) as u64);
            threads::park(Some(timeout));
        }
    }
    Ok(())
}

/// `jdk.internal.misc.Unsafe.unpark(Ljava/lang/Object;)V`
///
/// Grants a parking permit to `thread_ref`, waking it if it is parked — the primitive behind
/// `LockSupport.unpark`. A null or unregistered target is ignored, per `LockSupport` semantics.
pub(crate) fn unpark(_this: i32, thread_ref: i32) -> Result<()> {
    if thread_ref != 0 {
        threads::unpark(thread_ref);
    }
    Ok(())
}

/// `jdk.internal.misc.Unsafe.setMemory0(Ljava/lang/Object;JJB)V`
pub(crate) fn set_memory0(
    _this: i32,
    obj_ref: i32,
    offset: i64,
    bytes: i64,
    value: i8,
) -> Result<()> {
    if obj_ref != 0 {
        // Unsafe.setMemory has already checked that the object is a primitive array and that
        // offset and bytes are not negative. HotSpot doesn't check the range; we can't write
        // outside the array, so that is an error
        let filled = vec![value as u8; bytes as usize];
        return HEAP
            .set_array_bytes(obj_ref, offset as usize, &filled)
            .map_err(|_| {
                Error::new_execution(&format!(
                    "setMemory of {bytes} bytes at offset {offset} is out of bounds of the array"
                ))
            });
    }

    let dst_ptr = offset as *mut u8;
    unsafe {
        ptr::write_bytes(dst_ptr, value as u8, bytes as usize);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::heap::layout::testing::layout;

    /// What [`Part::of`] says of an object and an offset, in words.
    fn part(object: HeapValue<'_>, offset: i64) -> String {
        match Part::of(object, offset) {
            Some(Part::Elements(_, at)) => format!("the elements from byte {at}"),
            Some(Part::Word(_, word)) => format!("word {word}"),
            Some(Part::Static) => "a static field".to_string(),
            None => "nothing".to_string(),
        }
    }

    fn of_a_point() -> &'static crate::vm::heap::layout::Layout {
        layout(
            7,
            32,
            &[
                ("java/lang/Object", &[]),
                ("Point", &[("x", "I"), ("y", "J")]),
            ],
        )
    }

    #[test]
    fn should_go_to_the_word_of_a_field_by_its_offset() {
        let point = JavaInstance::new(of_a_point());
        let object = || HeapValue::Object(&point);

        // the offset of a field is eight times its word
        assert_eq!(part(object(), 8), "word 1");
        assert_eq!(part(object(), 16), "word 2");
        // an offset into the word, and one aligned to four bytes, are of the same field
        assert_eq!(part(object(), 11), "word 1");
        assert_eq!(part(object(), 12), "word 1");
        assert_eq!(part(object(), 23), "word 2");

        // the header is no field, and no offset is below zero
        assert_eq!(part(object(), 0), "nothing");
        assert_eq!(part(object(), 7), "nothing");
        assert_eq!(part(object(), -8), "nothing");
        // an object that mirrors no class has no static fields: the offset is one of a word,
        // which the instance then does not have
        assert_eq!(
            part(object(), STATIC_FIELDS_START),
            format!("word {}", STATIC_FIELDS_START / WORD_BYTES)
        );
    }

    #[test]
    fn should_go_to_a_static_field_by_a_class_mirror_and_its_offset() {
        let mirror = JavaInstance::new_mirror(of_a_point(), 41);
        let object = || HeapValue::Object(&mirror);

        assert_eq!(part(object(), STATIC_FIELDS_START), "a static field");
        assert_eq!(part(object(), STATIC_FIELDS_START + 3), "a static field");
        // a mirror has fields of its own too
        assert_eq!(part(object(), 8), "word 1");
        assert_eq!(part(object(), 0), "nothing");
    }

    #[test]
    fn should_go_to_the_bytes_of_an_array_by_its_offset() {
        let longs = Array::new("[J", 2);
        let object = || HeapValue::Arr(&longs);

        assert_eq!(part(object(), 0), "the elements from byte 0");
        assert_eq!(part(object(), 5), "the elements from byte 5");
        // an array has no static fields: a large offset is one of a byte
        assert_eq!(
            part(object(), STATIC_FIELDS_START),
            format!("the elements from byte {STATIC_FIELDS_START}")
        );
        assert_eq!(part(object(), -1), "nothing");
    }

    #[test]
    fn should_have_a_value_as_its_bits() {
        // a value smaller than an int is extended as its type has it
        assert_eq!(PutValue::I8(-1).bits(), 0xFFFF_FFFF);
        assert_eq!(PutValue::I16(-2).bits(), 0xFFFF_FFFE);
        assert_eq!(PutValue::U16(0xFFFE).bits(), 0xFFFE);
        assert_eq!(PutValue::I32(-3).bits(), 0xFFFF_FFFD);
        assert_eq!(PutValue::I64(-4).bits(), 0xFFFF_FFFF_FFFF_FFFC);

        // a word holds a value of eight bytes whole, and a smaller one in its lower half
        assert_eq!(
            held_in_a_word(0xFFFF_FFFF_FFFF_FFFC, 8),
            0xFFFF_FFFF_FFFF_FFFC
        );
        assert_eq!(held_in_a_word(0x0000_0001_FFFF_FFFD, 4), 0xFFFF_FFFD);
        assert_eq!(held_in_a_word(0x0000_0001_FFFF_FFFD, 1), 0xFFFF_FFFD);

        // the chunks of a static field, there and back
        assert_eq!(bits_of(&[-3]), 0xFFFF_FFFD);
        assert_eq!(bits_of(&i64_to_vec(-4)), 0xFFFF_FFFF_FFFF_FFFC);
        assert_eq!(bits_of(&[]), 0);
        assert_eq!(chunks_of(0xFFFF_FFFD, 4), vec![-3]);
        assert_eq!(chunks_of(0xFFFF_FFFF_FFFF_FFFC, 8), i64_to_vec(-4));
        assert_eq!(chunks_of(0x1_0000_0005, 4), vec![5]);
    }

    #[test]
    fn should_extend_narrow_values_as_their_field_holds_them() {
        assert_eq!(extend_as(&TypeDescriptor::Byte, -1).unwrap(), -1);
        assert_eq!(extend_as(&TypeDescriptor::Boolean, 1).unwrap(), 1);
        assert_eq!(extend_as(&TypeDescriptor::Short, -2).unwrap(), -2);
        assert_eq!(
            extend_as(&TypeDescriptor::Short, 0x1_8000).unwrap(),
            i16::MIN as i32
        );
        // `compareAndExchangeChar` passes a `char` as the `short` of the same bits.
        assert_eq!(extend_as(&TypeDescriptor::Char, -1).unwrap(), 0xFFFF);
        assert!(extend_as(&TypeDescriptor::Integer, 1).is_err());
    }

    #[test]
    fn should_compare_and_exchange_narrow_values_in_memory() {
        let mut memory = [0x11_i8, -1, 0x33, 0x44];
        let address = memory.as_mut_ptr() as i64;

        assert_eq!(
            compare_and_exchange_byte(0, 0, address + 1, 0, 5).unwrap(),
            -1
        );
        assert_eq!(memory, [0x11, -1, 0x33, 0x44]);
        assert_eq!(
            compare_and_exchange_byte(0, 0, address + 1, -1, 5).unwrap(),
            -1
        );
        assert_eq!(memory, [0x11, 5, 0x33, 0x44]);

        let mut memory = [-2_i16, 7];
        let address = memory.as_mut_ptr() as i64;
        assert_eq!(
            compare_and_exchange_short(0, 0, address, -2, 300).unwrap(),
            -2
        );
        assert_eq!(memory, [300, 7]);
    }
}
