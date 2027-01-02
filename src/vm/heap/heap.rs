use crate::bail_thrown;
use crate::vm::commons::tables::DashMap;
use crate::vm::error::{Error, Result};
use crate::vm::exception::helpers::throw_null_pointer_exception;
use crate::vm::exception::pending::Throws;
use crate::vm::heap::java_instance::HeapValue::{Arr, Object};
use crate::vm::heap::java_instance::{
    Array, ArrayType, Block, ClassKey, Element, HeapValue, JavaInstance,
};
use crate::vm::heap::table::Table;
use crate::vm::jni::java_thread::JavaThread;
use crate::vm::stack::stack_frame::StackFrames;
use serde::Serialize;
use std::fs::File;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicUsize, Ordering};
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) static HEAP: LazyLock<Heap> = LazyLock::new(Heap::default);

/// The heap: the objects a program made, each known by its reference.
///
/// Everything here that reads or writes an object does so without a lock: the object is found
/// by its reference in a [`Table`], and its fields and elements are atomics. A function of the
/// heap has an object in hand only while it runs, and returns copies of what it read.
#[derive(Debug, Serialize)]
pub(crate) struct Heap {
    /// The objects, each in the slot its reference is the number of.
    objects: Table<Block>,
    ref_by_stringvalue: DashMap<String, i32>,
    /// What the objects on the heap take of it, in bytes ([`HeapValue::size`]).
    used: AtomicU64,
    /// How many bytes the heap may hold before it is collected. The collector sets it after
    /// every collection (`gc`); there is none until the VM sets the first as it starts.
    capacity: AtomicU64,
    /// Whether an allocation has taken the heap past its capacity since it was last collected.
    overfull: AtomicBool,
}

impl Default for Heap {
    fn default() -> Self {
        Self {
            objects: Table::default(),
            ref_by_stringvalue: DashMap::default(),
            used: AtomicU64::new(0),
            capacity: AtomicU64::new(u64::MAX),
            overfull: AtomicBool::new(false),
        }
    }
}

impl Heap {
    /// Puts `value` on the heap and returns its reference. The object is in flight from here
    /// on: whoever made it holds its reference in a local, and it is not to be collected before
    /// that code is done with the instruction it works on
    /// ([`JavaThread::hold_in_flight`]).
    ///
    /// There is always room: nothing is collected here, and nothing is refused. Whoever allocates
    /// for Java makes room first, which may collect and may fail (`gc::make_room`). An object the
    /// VM allocates for itself goes on the heap whatever its capacity; if that takes the heap
    /// past it, the heap is [overfull](Self::is_overfull) until it is collected.
    fn place(&self, object: impl Into<Block>) -> i32 {
        let object = object.into();
        let size = object.value().size();
        let reference = self.objects.insert(object);
        let used = self.used.fetch_add(size, Ordering::Relaxed) + size;
        if used > self.capacity.load(Ordering::Relaxed) {
            self.overfull.store(true, Ordering::Relaxed);
            // this thread looks at it at its next poll, also if it only makes calls
            JavaThread::let_no_code_call();
        }
        JavaThread::hold_in_flight(reference);
        reference
    }

    /// What the objects on the heap take of it, in bytes.
    pub(crate) fn used(&self) -> u64 {
        self.used.load(Ordering::Relaxed)
    }

    /// How many bytes the heap may hold before it is collected.
    pub(crate) fn capacity(&self) -> u64 {
        self.capacity.load(Ordering::Relaxed)
    }

    /// Whether an object of `size` bytes fits on the heap within its capacity.
    pub(crate) fn has_room_for(&self, size: u64) -> bool {
        self.used().saturating_add(size) <= self.capacity()
    }

    /// Where the flag of [`Self::is_overfull`] is: a byte that is zero for as long as the
    /// heap is not overfull. Compiled code reads it there at a branch backward.
    pub(crate) fn overfull_flag(&self) -> *const u8 {
        self.overfull.as_ptr().cast()
    }

    /// Where the slots of the table of the objects are, and how many of them have memory: for the
    /// code of the just-in-time compiler, which goes from a reference to its object as the heap
    /// does (`Table::slots_for_compiled_code`).
    pub(crate) fn slots_for_compiled_code(&self) -> (*const AtomicPtr<()>, *const AtomicUsize) {
        self.objects.slots_for_compiled_code()
    }

    /// Whether an allocation has taken the heap past its capacity since it was last collected.
    pub(crate) fn is_overfull(&self) -> bool {
        self.overfull.load(Ordering::Relaxed)
    }

    /// Sets the capacity of the heap, with the objects on it left as they are.
    pub(crate) fn set_capacity(&self, capacity: u64) {
        self.capacity.store(capacity, Ordering::Relaxed);
    }

    /// Notes what a collection found and decided: the objects it left on the heap take `used`
    /// bytes, and the heap may hold `capacity` bytes before the next one. The heap is not
    /// overfull from here on even if it is still past its capacity: another collection would
    /// find nothing more to take off before something is allocated.
    pub(crate) fn settle(&self, used: u64, capacity: u64) {
        self.used.store(used, Ordering::Relaxed);
        self.capacity.store(capacity, Ordering::Relaxed);
        self.overfull.store(false, Ordering::Relaxed);
    }

    pub fn create_instance(&self, java_instance: Box<JavaInstance>) -> i32 {
        self.place(java_instance)
    }

    pub fn set_object_field_value(
        &self,
        objectref: i32,
        class_name: &str,
        field_name_type: &str,
        value: Vec<i32>,
    ) -> Result<()> {
        if objectref == 0 {
            return Err(Error::new_execution(&format!(
                "error setting field value: {class_name}.{field_name_type} to null-object"
            ))); // throw an appropriate exception here
        }

        self.objects.get(objectref)
            .and_then(|object| {
                match object {
                    Object(instance) => {
                        instance.set_field_value(class_name, field_name_type, value.clone()).ok()?;
                        Some(())
                    },
                    _ => None,
                }
            })
            .ok_or_else(|| Error::new_execution(&format!("error setting field value: objectref={objectref} class_name={class_name}, field_name_type={field_name_type}, value={value:?}")))
    }

    /// What the word `word` of the instance `objectref` refers to holds: a field, for an
    /// instruction that knows which one is there ([`JavaInstance::load`]).
    pub(crate) fn get_object_field_word(&self, objectref: i32, word: usize) -> Result<u64> {
        self.objects
            .get(objectref)
            .and_then(|object| match object {
                Object(instance) => instance.load(word),
                _ => None,
            })
            .ok_or_else(|| {
                Error::new_execution(&format!(
                    "error getting the field in word {word} of the object {objectref}"
                ))
            })
    }

    /// Sets the word `word` of the instance `objectref` refers to, a field, to `value`
    /// ([`JavaInstance::store`]).
    pub(crate) fn set_object_field_word(
        &self,
        objectref: i32,
        word: usize,
        value: u64,
    ) -> Result<()> {
        self.objects
            .get(objectref)
            .and_then(|object| match object {
                Object(instance) => instance.store(word, value),
                _ => None,
            })
            .ok_or_else(|| {
                Error::new_execution(&format!(
                    "error setting the field in word {word} of the object {objectref}"
                ))
            })
    }

    /// Atomically compares an object field's raw value against `expected` and, if they match, stores
    /// `new`. Returns `(old_value, swapped)`. The field is one atomic word, so this is a genuine
    /// compare-and-swap with respect to other threads — unlike a separate get followed by set,
    /// which races. Both `compareAndSet*` (uses `swapped`) and `compareAndExchange*` (uses
    /// `old_value`) are built on this.
    pub fn compare_and_exchange_object_field(
        &self,
        objectref: i32,
        class_name: &str,
        field_name_type: &str,
        expected: &[i32],
        new: &[i32],
    ) -> Result<(Vec<i32>, bool)> {
        if objectref == 0 {
            return Err(Error::new_execution(&format!(
                "error CAS field value: {class_name}.{field_name_type} on null-object"
            )));
        }

        self.objects
            .get(objectref)
            .and_then(|object| match object {
                Object(instance) => instance
                    .compare_and_exchange(class_name, field_name_type, expected, new)
                    .ok(),
                _ => None,
            })
            .ok_or_else(|| {
                Error::new_execution(&format!(
                    "error CAS field value: objectref={objectref} class_name={class_name}, field_name_type={field_name_type}"
                ))
            })
    }

    /// Atomic compare-and-exchange on an array element addressed by raw byte `offset` (width `size`
    /// bytes). Returns `(old_value, swapped)`; see [`Self::compare_and_exchange_object_field`].
    pub(crate) fn compare_and_exchange_array_by_raw_offset(
        &self,
        arrayref: i32,
        offset: usize,
        size: usize,
        expected: &[i32],
        new: &[i32],
    ) -> Result<(Vec<i32>, bool)> {
        self.objects
            .get(arrayref)
            .and_then(|object| match object {
                Arr(arr) => arr
                    .compare_and_exchange_by_raw_offset(offset, size, expected, new)
                    .ok(),
                _ => None,
            })
            .ok_or_else(|| Error::new_execution("error CAS array value by raw offset"))
    }

    pub fn get_object_field_value(
        &self,
        objectref: i32,
        class_name: &str,
        field_name_type: &str,
    ) -> Result<Vec<i32>> {
        if objectref == 0 {
            return Err(Error::new_execution(&format!(
                "error getting field value: {class_name} from null-object"
            ))); // throw an appropriate exception here
        }

        self.objects.get(objectref)
            .and_then(|object| {
                match object {
                    Object(java_instance) => {
                        let ret = java_instance.get_field_value(class_name, field_name_type).ok()?;
                        Some(ret)
                    },
                    _ => None,
                }
            })
            .ok_or_else(|| Error::new_execution(&format!("error getting field value: objectref={objectref} class_name={class_name}, field_name_type={field_name_type}")))
    }

    /// What tells the class of the object at `reference` from every other class, `None` if
    /// there is no object there. Nothing is made for it, where its name is a copy.
    pub(crate) fn class_key(&self, reference: i32) -> Option<ClassKey> {
        self.objects.get(reference).map(HeapValue::class_key)
    }

    /// The id of the class of the instance at `reference`, `None` if there is no instance there.
    pub(crate) fn klass_id(&self, reference: i32) -> Option<usize> {
        match self.objects.get(reference)? {
            Object(instance) => Some(instance.klass_id()),
            Arr(_) => None,
        }
    }

    pub fn get_instance_name(&self, objectref: i32) -> Result<String> {
        if let Some(object) = self.objects.get(objectref) {
            match object {
                Object(java_instance) => java_instance.instance_name(),
                Arr(array) => {
                    let name = array.type_name().to_string();
                    Ok(name)
                }
            }
        } else {
            Err(Error::new_execution(&format!(
                "error getting object from heap by ref {objectref}"
            )))
        }
    }

    pub fn get_mirror_klass_id(&self, clazz_ref: i32) -> Result<usize> {
        self.objects
            .get(clazz_ref)
            .and_then(|object| match object {
                Object(java_instance) => java_instance.mirrored_klass_id(),
                _ => None,
            })
            .ok_or_else(|| {
                Error::new_execution(&format!(
                    "error getting mirror klass id from heap by ref {clazz_ref}"
                ))
            })
    }

    pub(crate) fn create_array(&self, type_name: &str, len: i32) -> i32 {
        self.place(Array::new(type_name, len))
    }

    /// Creates an array of the type `of` with `len` elements: what [`create_array`] does for
    /// who has the type at hand, and need not find it by its name.
    ///
    /// [`create_array`]: Self::create_array
    pub(crate) fn create_array_of(&self, of: &'static ArrayType, len: i32) -> i32 {
        self.place(Array::of_type(of, len))
    }

    /// Makes an array of the type `of` with `dimensions[0]` elements, and the arrays its
    /// elements refer to down to as many levels as there are `dimensions`, each as long as
    /// the length of its level says: what `multianewarray` makes, and
    /// `Array.newInstance(Class, int...)`. Whoever asks has made room for all of them, and has
    /// seen that no length is negative.
    pub(crate) fn create_array_of_arrays(
        &self,
        of: &'static ArrayType,
        dimensions: &[i32],
    ) -> Result<i32> {
        let (&length, below) = dimensions
            .split_first()
            .ok_or_else(|| Error::new_execution("An array of no dimensions"))?;
        let arrayref = self.create_array_of(of, length);

        if !below.is_empty() && length > 0 {
            let of_elements = of.of_elements().ok_or_else(|| {
                Error::new_execution(&format!("The elements of {} are no arrays", of.name()))
            })?;
            for index in 0..length {
                let element = self.create_array_of_arrays(of_elements, below)?;
                self.set_array_element(arrayref, index, element as u32 as u64)?;
            }
        }

        Ok(arrayref)
    }

    pub(crate) fn create_array_with_values(&self, type_name: &str, array: &[i32]) -> i32 {
        self.place(Array::new_with_values(type_name, array))
    }

    /// Creates a `byte[]` holding `bytes`.
    pub(crate) fn create_byte_array(&self, bytes: &[u8]) -> i32 {
        self.place(Array::new_with_bytes("[B", bytes))
    }

    pub(crate) fn get_entire_array(&self, array_ref: i32) -> Result<Box<Array>> {
        if array_ref == 0 {
            return Err(Error::new_execution(
                "NullPointerException: null array reference",
            )); //todo: throw an appropriate exception here
        }
        self.objects
            .get(array_ref)
            .and_then(|object| match object {
                Arr(array) => {
                    let cloned = array.copy();
                    Some(cloned)
                }
                _ => None,
            })
            .ok_or_else(|| Error::new_execution("error getting array"))
    }

    /// Runs `with` on the array `array_ref` refers to.
    fn with_array<R>(&self, array_ref: i32, with: impl FnOnce(&Array) -> Option<R>) -> Result<R> {
        if array_ref == 0 {
            return Err(Error::new_execution(
                "NullPointerException: null array reference",
            )); //todo: throw an appropriate exception here
        }

        self.objects
            .get(array_ref)
            .and_then(|object| match object {
                Arr(array) => Some(with(array)),
                Object(_) => None,
            })
            .ok_or_else(|| {
                Error::new_execution(&format!("instance is not an array: {array_ref}"))
            })?
            .ok_or_else(|| {
                Error::new_execution(&format!("out of the bounds of the array {array_ref}"))
            })
    }

    /// A copy of the `len` bytes from `offset` on of the elements of an array, as they lie in
    /// memory. Whoever asks has them for as long as it takes, to write them to a file, say,
    /// with nothing of the heap held meanwhile.
    pub(crate) fn get_array_bytes(
        &self,
        array_ref: i32,
        offset: usize,
        len: usize,
    ) -> Result<Vec<u8>> {
        self.with_array(array_ref, |array| array.read(offset, len))
    }

    /// A copy of the bytes of all the elements of an array, as they lie in memory.
    pub(crate) fn get_entire_array_bytes(&self, array_ref: i32) -> Result<Vec<u8>> {
        self.with_array(array_ref, |array| array.read(0, array.byte_len()))
    }

    /// Sets the bytes from `offset` on of the elements of an array to `bytes`, as they lie in
    /// memory.
    pub(crate) fn set_array_bytes(
        &self,
        array_ref: i32,
        offset: usize,
        bytes: &[u8],
    ) -> Result<()> {
        self.with_array(array_ref, |array| array.write(offset, bytes))
    }

    /// Copies `length` elements of the array `src`, from the one at `src_pos` on, to the array
    /// `dest`, from the one at `dest_pos` on, by the lot: one after the other, with no memory
    /// taken for them in between. An array is copied onto itself as if by way of another.
    ///
    /// Whoever asks has seen that the arrays have such elements, and that each of them may go
    /// into `dest`: nothing is checked of what is copied.
    pub(crate) fn copy_array_elements(
        &self,
        src: i32,
        src_pos: usize,
        dest: i32,
        dest_pos: usize,
        length: usize,
    ) -> Result<()> {
        match (self.objects.get(src), self.objects.get(dest)) {
            (Some(Arr(from)), Some(Arr(to))) => {
                to.copy_elements_from(dest_pos, from, src_pos, length)
            }
            _ => None,
        }
        .ok_or_else(|| {
            Error::new_execution(&format!(
                "error copying {length} elements from {src_pos} of the array {src} to \
                 {dest_pos} of the array {dest}"
            ))
        })
    }

    /// Copies references of the array `src`, from the one at `src_pos` on, to the array `dest`,
    /// from the one at `dest_pos` on, one after the other and `length` of them at the most,
    /// for as long as the type of `dest` is known to take each: a null, any object for an
    /// array of `Object`, and an object of a class that the type has kept the answer for
    /// ([`ArrayType::takes`]). Returns how many it copied.
    ///
    /// It stops before the first object that the type does not take, and before the first of
    /// a class it has no answer for yet: whoever asks finds that answer out and calls again.
    /// It is for two arrays that are not one.
    pub(crate) fn copy_array_references(
        &self,
        src: i32,
        src_pos: usize,
        dest: i32,
        dest_pos: usize,
        length: usize,
    ) -> Result<usize> {
        match (self.objects.get(src), self.objects.get(dest)) {
            (Some(Arr(from)), Some(Arr(to))) => {
                let of = to.array_type();
                to.copy_references_from(dest_pos, from, src_pos, length, |reference| {
                    reference == 0
                        || of.takes_any_object()
                        || self.class_key(reference).and_then(|class| of.takes(class))
                            == Some(true)
                })
            }
            _ => None,
        }
        .ok_or_else(|| {
            Error::new_execution(&format!(
                "error copying {length} references from {src_pos} of the array {src} to \
                 {dest_pos} of the array {dest}"
            ))
        })
    }

    /// The type of the array `arrayref` and how many elements it has, in one look at it.
    /// `None` if no array is there: there is no object, or the object is an instance.
    pub(crate) fn array_type_and_len(&self, arrayref: i32) -> Option<(&'static ArrayType, i32)> {
        match self.objects.get(arrayref) {
            Some(Arr(array)) => Some((array.array_type(), array.get_length())),
            _ => None,
        }
    }

    /// How many bytes the elements of an array take together.
    pub(crate) fn get_array_byte_len(&self, array_ref: i32) -> Result<usize> {
        self.with_array(array_ref, |array| Some(array.byte_len()))
    }

    pub(crate) fn get_array_value(&self, arrayref: i32, index: i32) -> Result<Vec<i32>> {
        self.objects
            .get(arrayref)
            .and_then(|object| match object {
                Arr(arr) => {
                    let value = arr.get_value(index).ok()?;
                    Some(value)
                }
                _ => None,
            })
            .ok_or_else(|| Error::new_execution("error getting array value from heap"))
    }

    /// The element at `index` of the array `arrayref`, for an instruction that loads one: one
    /// look at the array, and no memory taken for the value. `None` inside if the array has no
    /// such element.
    pub(crate) fn get_array_element(&self, arrayref: i32, index: i32) -> Result<Option<Element>> {
        match self.objects.get(arrayref) {
            Some(Arr(array)) => Ok(array.element(index)),
            _ => Err(Error::new_execution(&format!(
                "error getting an element of an array by ref={arrayref}"
            ))),
        }
    }

    /// Sets the element at `index` of the array `arrayref` to the lowest bytes of `word`, as
    /// many as an element of it takes, for an instruction that stores one. `None` inside if the
    /// array has no such element.
    pub(crate) fn set_array_element(
        &self,
        arrayref: i32,
        index: i32,
        word: u64,
    ) -> Result<Option<()>> {
        match self.objects.get(arrayref) {
            Some(Arr(array)) => Ok(array.set_element(index, word)),
            _ => Err(Error::new_execution(&format!(
                "error setting an element of an array by ref={arrayref}"
            ))),
        }
    }

    /// Stores the reference `value` in the element at `index` of the array `arrayref` if there is
    /// such an element and `takes` says that the type of the array takes it, with one look at the
    /// array. Returns whether it did.
    #[cfg_attr(optimized, inline(always))]
    pub(crate) fn store_a_reference_if(
        &self,
        arrayref: i32,
        index: i32,
        value: i32,
        takes: impl FnOnce(&'static ArrayType) -> bool,
    ) -> bool {
        match self.objects.get(arrayref) {
            Some(Arr(array)) if array.has_element(index) && takes(array.array_type()) => {
                array.set_element(index, u64::from(value as u32)).is_some()
            }
            _ => false,
        }
    }

    pub(crate) fn set_array_value(
        &self,
        arrayref: i32,
        index: i32,
        value: Vec<i32>,
    ) -> Result<()> {
        self.objects
            .get(arrayref)
            .and_then(|object| match object {
                Arr(arr) => {
                    arr.set_value(index, value).ok()?;
                    Some(())
                }
                _ => None,
            })
            .ok_or_else(|| Error::new_execution("error setting array value"))
    }

    /// The type of the array `arrayref`: what all the arrays of its type have in common.
    pub(crate) fn array_type(&self, arrayref: i32) -> Result<&'static ArrayType> {
        match self.objects.get(arrayref) {
            Some(Arr(array)) => Ok(array.array_type()),
            _ => Err(Error::new_execution(&format!(
                "error getting the type of an array by ref={arrayref}"
            ))),
        }
    }

    /// The type of the array `arrayref`, for an instruction that stores a reference at `index`
    /// and has to ask the type first whether it takes the object. `None` inside if the array
    /// has no such element.
    pub(crate) fn array_type_for_element(
        &self,
        arrayref: i32,
        index: i32,
    ) -> Result<Option<&'static ArrayType>> {
        match self.objects.get(arrayref) {
            Some(Arr(array)) => Ok(array.has_element(index).then(|| array.array_type())),
            _ => Err(Error::new_execution(&format!(
                "error getting the type of an array by ref={arrayref}"
            ))),
        }
    }

    pub(crate) fn get_array_len(&self, arrayref: i32) -> Result<i32> {
        self.objects
            .get(arrayref)
            .and_then(|object| match object {
                Arr(arr) => {
                    let len = arr.get_length();
                    Some(len)
                }
                _ => None,
            })
            .ok_or_else(|| {
                Error::new_execution(&format!("error getting array length by ref={arrayref}"))
            })
    }

    pub fn get_array_len_throwing(
        &self,
        arrayref: i32,
        stack_frames: &mut StackFrames,
    ) -> Throws<i32> {
        if arrayref == 0 {
            bail_thrown!(throw_null_pointer_exception(stack_frames));
        }

        let result = self.get_array_len(arrayref)?;
        Ok(Some(result))
    }

    /// Runs `inspect` on the object `reference` refers to, `None` if there is no such object.
    ///
    /// `inspect` has the object for as long as it runs and no longer. It must not get to where
    /// the heap may be collected, by running Java or by blocking: nothing holds the object for
    /// it there but what holds it anyway.
    pub(crate) fn inspect<R>(
        &self,
        reference: i32,
        inspect: impl FnOnce(HeapValue<'_>) -> R,
    ) -> Option<R> {
        self.objects.get(reference).map(inspect)
    }

    /// One past the largest reference given out so far. It is as large as the heap ever had
    /// objects at a time, as long as the references of the dead are [used again](Self::reuse).
    pub(crate) fn next_reference(&self) -> i32 {
        self.objects.next()
    }

    /// How many objects are on the heap.
    pub(crate) fn object_count(&self) -> usize {
        self.objects.len()
    }

    /// Takes every object off the heap that `is_live` does not vouch for, and returns their
    /// references. None of them is given to another object, so whoever still has one finds
    /// nothing rather than a stranger, unless they are handed to [`reuse`](Self::reuse). `threads`
    /// threads do it, at the most.
    ///
    /// # Safety
    ///
    /// No other thread may be at the heap while this runs: the world is stopped. The objects
    /// that are taken off are freed, and nothing looks whether a thread is reading one.
    pub(crate) unsafe fn sweep(
        &self,
        threads: usize,
        is_live: impl Fn(i32) -> bool + Sync,
    ) -> Vec<i32> {
        // SAFETY: no thread but this one is at the table, by the contract of this function, and
        // this one has no object in hand here. Nor has a thread that is stopped: nothing here
        // hands out an object for longer than a function of the heap runs, and none of those
        // gets to where a thread stops.
        unsafe { self.objects.retain(threads, is_live) }
    }

    /// Gives `references`, those of objects a [`sweep`](Self::sweep) took off the heap, to the
    /// objects to come: each goes to one of them, before a reference is made that no object had
    /// yet. Whoever still has one of them finds a stranger from then on, so nothing may know a
    /// dead object by its reference anymore.
    pub(crate) fn reuse(&self, references: Vec<i32>) {
        self.objects.reuse(references);
    }

    /// The interned strings. Each stays for good: nothing tells whether it will be asked for
    /// again, by a class loaded later or by `String.intern`.
    pub(crate) fn interned_strings(&self) -> Vec<i32> {
        self.ref_by_stringvalue
            .iter()
            .map(|entry| *entry.value())
            .collect()
    }

    pub(crate) fn get_const_string_ref(&self, string: &str) -> Option<i32> {
        self.ref_by_stringvalue.get(string).map(|v| *v)
    }

    pub(crate) fn put_const_string_ref(&self, string: &str, reference: i32) -> Option<i32> {
        self.ref_by_stringvalue
            .insert(string.to_string(), reference)
    }

    #[allow(dead_code)]
    pub(crate) fn dump(&self) -> Result<()> {
        let json_string = serde_json::to_string(self)?;
        let ts = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
        File::create_new(format!("heap_dump_{ts}.json")).and_then(|mut file| {
            use std::io::Write;
            file.write_all(json_string.as_bytes())
        })?;

        Ok(())
    }

    pub(crate) fn clone_instance(&self, objectref: i32) -> Result<i32> {
        let copy = {
            self.objects
                .get(objectref)
                .map(HeapValue::copy)
                .ok_or_else(|| {
                    Error::new_execution(&format!(
                        "error getting object by ref {objectref} for cloning"
                    ))
                })
        }?;

        Ok(self.place(copy))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`Heap::sweep`] on a heap that is the test's own.
    fn sweep(heap: &Heap, is_live: impl Fn(i32) -> bool + Sync) -> Vec<i32> {
        // SAFETY: no other thread has the heap.
        unsafe { heap.sweep(1, is_live) }
    }

    /// Compiled code reads the flag of an overfull heap where it is: a byte that is zero for
    /// as long as the heap is not overfull.
    #[test]
    fn should_tell_where_the_flag_of_an_overfull_heap_is() {
        let heap = Heap::default();
        let flag = heap.overfull_flag();
        // SAFETY: the flag is a byte of the heap, which lives to the end of the test.
        assert_eq!(unsafe { flag.read() }, 0);
        heap.overfull.store(true, Ordering::Relaxed);
        assert!(heap.is_overfull());
        // SAFETY: as above.
        assert_eq!(unsafe { flag.read() }, 1);
    }

    #[test]
    fn should_count_what_is_put_on_it() {
        let heap = Heap::default();
        assert_eq!(heap.used(), 0);

        heap.create_array("[B", 100);
        assert_eq!(heap.used(), 120);
        heap.create_array_with_values("[I", &[1, 2, 3, 4]);
        assert_eq!(heap.used(), 120 + 32);
        heap.create_byte_array(&[1, 2, 3]);
        assert_eq!(heap.used(), 120 + 32 + 24);
    }

    #[test]
    fn should_count_a_copy_like_what_it_is_a_copy_of() {
        let heap = Heap::default();
        let array = heap.create_array("[I", 10);
        assert_eq!(heap.used(), 56);

        heap.clone_instance(array).unwrap();
        assert_eq!(heap.used(), 112);
    }

    #[test]
    fn should_have_room_up_to_its_capacity() {
        let heap = Heap::default();
        assert!(heap.has_room_for(u64::MAX), "no capacity is set yet");

        heap.set_capacity(200);
        heap.create_array("[B", 100);
        assert!(heap.has_room_for(80));
        assert!(!heap.has_room_for(81));
        assert!(!heap.has_room_for(u64::MAX));
    }

    #[test]
    fn should_be_overfull_once_an_object_takes_it_past_its_capacity() {
        let heap = Heap::default();
        heap.set_capacity(200);
        heap.create_array("[B", 100);
        assert!(!heap.is_overfull());

        // nothing is refused: the object is on the heap all the same
        let array = heap.create_array("[B", 100);
        assert_eq!(heap.used(), 240);
        assert_eq!(heap.get_array_len(array).unwrap(), 100);
        assert!(heap.is_overfull());
    }

    #[test]
    fn should_take_what_a_collection_leaves_it_with() {
        let heap = Heap::default();
        heap.set_capacity(200);
        let kept = heap.create_array("[B", 100);
        heap.create_array("[B", 100);
        assert!(heap.is_overfull());

        let dead = sweep(&heap, |reference| reference == kept);
        assert_eq!(dead.len(), 1);
        heap.settle(120, 400);
        assert_eq!(heap.used(), 120);
        assert_eq!(heap.capacity(), 400);
        assert!(!heap.is_overfull());

        // past its capacity still, but with nothing more to find until something is allocated
        heap.settle(120, 100);
        assert!(!heap.is_overfull());
        heap.create_array("[B", 0);
        assert!(heap.is_overfull());
    }

    #[test]
    fn should_copy_the_bytes_of_an_array_out_and_in() {
        let heap = Heap::default();
        let array = heap.create_byte_array(&[1, 2, 3, 4, 5]);
        assert_eq!(heap.get_array_len(array).unwrap(), 5);
        assert_eq!(heap.get_array_value(array, 4).unwrap(), vec![5]);

        assert_eq!(
            heap.get_entire_array_bytes(array).unwrap(),
            vec![1, 2, 3, 4, 5]
        );
        assert_eq!(heap.get_array_bytes(array, 1, 3).unwrap(), vec![2, 3, 4]);
        assert_eq!(heap.get_array_byte_len(array).unwrap(), 5);

        heap.set_array_bytes(array, 3, &[9, 8]).unwrap();
        assert_eq!(
            heap.get_entire_array_bytes(array).unwrap(),
            vec![1, 2, 3, 9, 8]
        );

        // of longs, the bytes are eight to an element
        let longs = heap.create_array("[J", 2);
        assert_eq!(heap.get_array_byte_len(longs).unwrap(), 16);
        heap.set_array_bytes(longs, 8, &(-2i64).to_ne_bytes())
            .unwrap();
        assert_eq!(heap.get_array_value(longs, 1).unwrap(), vec![-1, -2]);
    }

    #[test]
    fn should_load_and_store_an_element_of_an_array() {
        use crate::vm::heap::java_instance::Element;
        use crate::vm::heap::layout::testing::layout;
        let heap = Heap::default();
        let longs = heap.create_array("[J", 2);
        assert_eq!(
            heap.set_array_element(longs, 1, -5i64 as u64).unwrap(),
            Some(())
        );
        assert_eq!(
            heap.get_array_element(longs, 1).unwrap(),
            Some(Element::Wide(-5))
        );
        assert_eq!(heap.get_array_value(longs, 1).unwrap(), vec![-1, -5]);
        // no such element: that is no error of the VM, and for an exception of Java to tell
        assert_eq!(heap.get_array_element(longs, 2).unwrap(), None);
        assert_eq!(heap.set_array_element(longs, -1, 1).unwrap(), None);

        // of null, of an object that is no array, of no object
        assert!(heap.get_array_element(0, 0).is_err());
        assert!(heap.set_array_element(0, 0, 1).is_err());
        let instance = heap.create_instance(JavaInstance::new(layout(3, 16, &[])));
        assert!(heap.get_array_element(instance, 0).is_err());
        assert!(heap.set_array_element(instance, 0, 1).is_err());
        assert!(heap.get_array_element(longs + 100, 0).is_err());
    }

    #[test]
    fn should_give_the_type_of_an_array_for_an_element_it_has() {
        use crate::vm::heap::layout::testing::layout;
        let heap = Heap::default();
        let texts = heap.create_array("[Ljava/lang/String;", 2);
        let of_texts = ArrayType::of("[Ljava/lang/String;");

        assert!(std::ptr::eq(heap.array_type(texts).unwrap(), of_texts));
        for index in [0, 1] {
            let of_array = heap.array_type_for_element(texts, index).unwrap();
            assert!(of_array.is_some_and(|of_array| std::ptr::eq(of_array, of_texts)));
        }
        // no such element: that is no error of the VM, and for an exception of Java to tell
        for index in [2, -1, i32::MAX, i32::MIN] {
            assert!(heap.array_type_for_element(texts, index).unwrap().is_none());
        }
        let empty = heap.create_array("[Ljava/lang/String;", 0);
        assert!(heap.array_type_for_element(empty, 0).unwrap().is_none());
        assert!(std::ptr::eq(heap.array_type(empty).unwrap(), of_texts));

        // of null, of an object that is no array, of no object
        let instance = heap.create_instance(JavaInstance::new(layout(3, 16, &[])));
        for reference in [0, instance, texts + 100] {
            assert!(heap.array_type(reference).is_err());
            assert!(heap.array_type_for_element(reference, 0).is_err());
        }
    }

    #[test]
    fn should_copy_the_elements_of_an_array_by_the_lot() {
        let heap = Heap::default();
        let numbered = |type_name: &str, length: i32| {
            let array = heap.create_array(type_name, length);
            for index in 0..length {
                heap.set_array_element(array, index, (index + 1) as u64)
                    .unwrap();
            }
            array
        };
        let elements = |array: i32| -> Vec<i32> {
            (0..heap.get_array_len(array).unwrap())
                .map(|index| *heap.get_array_value(array, index).unwrap().last().unwrap())
                .collect()
        };

        for type_name in ["[B", "[C", "[I", "[J", "[Ljava/lang/Object;"] {
            // to another array
            let (from, to) = (numbered(type_name, 6), heap.create_array(type_name, 8));
            heap.copy_array_elements(from, 1, to, 3, 4).unwrap();
            assert_eq!(elements(to), vec![0, 0, 0, 2, 3, 4, 5, 0], "{type_name}");
            assert_eq!(elements(from), vec![1, 2, 3, 4, 5, 6], "{type_name}");
            // onto itself, towards its end and towards its start: as if by way of another
            let up = numbered(type_name, 6);
            heap.copy_array_elements(up, 0, up, 2, 4).unwrap();
            assert_eq!(elements(up), vec![1, 2, 1, 2, 3, 4], "{type_name}");
            let down = numbered(type_name, 6);
            heap.copy_array_elements(down, 2, down, 0, 4).unwrap();
            assert_eq!(elements(down), vec![3, 4, 5, 6, 5, 6], "{type_name}");
            // none
            heap.copy_array_elements(from, 6, to, 8, 0).unwrap();
            assert_eq!(elements(to), vec![0, 0, 0, 2, 3, 4, 5, 0], "{type_name}");
            // and none past the end of either, with nothing written
            assert!(heap.copy_array_elements(from, 3, to, 0, 4).is_err());
            assert!(heap.copy_array_elements(from, 0, to, 5, 4).is_err());
            assert_eq!(elements(to), vec![0, 0, 0, 2, 3, 4, 5, 0], "{type_name}");
        }
    }

    #[test]
    fn should_copy_no_elements_of_what_is_no_array() {
        use crate::vm::heap::layout::testing::layout;
        let heap = Heap::default();
        let array = heap.create_array_with_values("[I", &[1, 2, 3]);
        let instance = heap.create_instance(JavaInstance::new(layout(3, 16, &[])));

        // an instance, null, and no object at all, on either side
        for no_array in [instance, 0, array + 100] {
            assert!(heap.copy_array_elements(no_array, 0, array, 0, 1).is_err());
            assert!(heap.copy_array_elements(array, 0, no_array, 0, 1).is_err());
            assert!(heap
                .copy_array_elements(no_array, 0, no_array, 0, 0)
                .is_err());
        }
        // and none between arrays whose elements are of two sizes
        let longs = heap.create_array("[J", 3);
        assert!(heap.copy_array_elements(array, 0, longs, 0, 1).is_err());
        assert!(heap.copy_array_elements(longs, 0, array, 0, 1).is_err());
        assert_eq!(heap.get_array_value(array, 0).unwrap(), vec![1]);
    }

    #[test]
    fn should_copy_references_for_as_long_as_the_type_of_the_array_has_the_answer() {
        use crate::vm::heap::layout::testing::layout;
        let heap = Heap::default();
        // classes of their own for this test: the answers are those of the whole process
        let of_a_circle = layout(0x7101, 16, &[]);
        let circle = heap.create_instance(JavaInstance::new(of_a_circle));
        let other_circle = heap.create_instance(JavaInstance::new(of_a_circle));
        let square = heap.create_instance(JavaInstance::new(layout(0x7102, 16, &[])));
        let text = heap.create_instance(JavaInstance::new(layout(0x7103, 16, &[])));
        let elements = |array: i32| -> Vec<i32> {
            (0..heap.get_array_len(array).unwrap())
                .map(|index| heap.get_array_value(array, index).unwrap()[0])
                .collect()
        };
        let from = heap.create_array_with_values(
            "[Ljava/lang/Object;",
            &[circle, 0, other_circle, square, circle, text],
        );

        // an array of objects takes every one of them, with nothing kept
        let objects = heap.create_array("[Ljava/lang/Object;", 6);
        assert_eq!(
            heap.copy_array_references(from, 0, objects, 0, 6).unwrap(),
            6
        );
        assert_eq!(elements(objects), elements(from));

        // another type takes nulls, and nothing it has no answer for
        let of_circles = ArrayType::of("[Ltest/kept/Circle;");
        let circles = heap.create_array("[Ltest/kept/Circle;", 6);
        assert_eq!(
            heap.copy_array_references(from, 0, circles, 0, 6).unwrap(),
            0
        );
        assert_eq!(
            heap.copy_array_references(from, 1, circles, 1, 5).unwrap(),
            1
        );
        assert_eq!(elements(circles), vec![0; 6]);

        // with the answer for a class it goes on to the first object of another class
        of_circles.keep_takes(heap.class_key(circle).unwrap(), true);
        assert_eq!(
            heap.copy_array_references(from, 0, circles, 0, 6).unwrap(),
            3
        );
        assert_eq!(elements(circles), vec![circle, 0, other_circle, 0, 0, 0]);
        // and stops at an object of a class that it does not take, however often it is asked
        of_circles.keep_takes(heap.class_key(square).unwrap(), false);
        assert_eq!(
            heap.copy_array_references(from, 3, circles, 3, 3).unwrap(),
            0
        );
        assert_eq!(
            heap.copy_array_references(from, 4, circles, 4, 2).unwrap(),
            1
        );
        assert_eq!(
            elements(circles),
            vec![circle, 0, other_circle, 0, circle, 0]
        );

        // nothing of what is no array, or no array of references
        let ints = heap.create_array("[I", 6);
        for no_array in [circle, 0, from + 100, ints] {
            assert!(heap
                .copy_array_references(no_array, 0, objects, 0, 1)
                .is_err());
            assert!(heap.copy_array_references(from, 0, no_array, 0, 1).is_err());
        }
        assert!(heap.copy_array_references(from, 4, objects, 0, 3).is_err());
    }

    #[test]
    fn should_make_an_array_and_the_arrays_below_it() {
        let heap = Heap::default();
        let elements = |array: i32| -> Vec<i32> {
            (0..heap.get_array_len(array).unwrap())
                .map(|index| heap.get_array_value(array, index).unwrap()[0])
                .collect()
        };
        let type_of = |array: i32| heap.array_type(array).unwrap().name();

        // two rows of three ints, each row an array of its own
        let grid = heap
            .create_array_of_arrays(ArrayType::of("[[I"), &[2, 3])
            .unwrap();
        assert_eq!(type_of(grid), "[[I");
        let rows = elements(grid);
        assert_eq!(rows.len(), 2);
        assert_ne!(rows[0], rows[1]);
        for row in rows {
            assert_eq!(type_of(row), "[I");
            assert_eq!(elements(row), vec![0, 0, 0]);
        }

        // fewer lengths than the type has dimensions: the innermost arrays are not made
        let open = heap
            .create_array_of_arrays(ArrayType::of("[[[Ljava/lang/String;"), &[2, 2])
            .unwrap();
        for row in elements(open) {
            assert_eq!(type_of(row), "[[Ljava/lang/String;");
            assert_eq!(elements(row), vec![0, 0]);
        }

        // a length of zero leaves the arrays below it unmade
        let before = heap.used();
        let none = heap
            .create_array_of_arrays(ArrayType::of("[[[J"), &[0, 5, 5])
            .unwrap();
        assert_eq!(elements(none), Vec::<i32>::new());
        let empty_rows = heap
            .create_array_of_arrays(ArrayType::of("[[[J"), &[2, 0, 5])
            .unwrap();
        for row in elements(empty_rows) {
            assert_eq!(type_of(row), "[[J");
            assert_eq!(heap.get_array_len(row).unwrap(), 0);
        }
        // four arrays in all, none of them with an element of eight bytes
        assert_eq!(heap.used() - before, 16 + 24 + 16 + 16);

        // one length: the array alone
        let one = heap
            .create_array_of_arrays(ArrayType::of("[B"), &[4])
            .unwrap();
        assert_eq!(elements(one), vec![0; 4]);
    }

    #[test]
    fn should_make_no_arrays_below_an_array_whose_elements_are_no_arrays() {
        let heap = Heap::default();
        assert!(heap
            .create_array_of_arrays(ArrayType::of("[I"), &[2, 2])
            .is_err());
        assert!(heap
            .create_array_of_arrays(ArrayType::of("[[Ljava/lang/Object;"), &[1, 1, 1])
            .is_err());
        assert!(heap
            .create_array_of_arrays(ArrayType::of("[I"), &[])
            .is_err());
    }

    #[test]
    fn should_tell_the_type_and_the_length_of_an_array_in_one_look() {
        use crate::vm::heap::layout::testing::layout;
        let heap = Heap::default();
        for (type_name, length) in [("[B", 0), ("[C", 5), ("[J", 3), ("[Ljava/lang/String;", 7)] {
            let array = heap.create_array(type_name, length);
            let (of, len) = heap.array_type_and_len(array).unwrap();
            assert!(std::ptr::eq(of, ArrayType::of(type_name)), "{type_name}");
            assert_eq!(len, length, "{type_name}");
        }
        // an instance, null, and no object at all
        let instance = heap.create_instance(JavaInstance::new(layout(3, 16, &[])));
        assert!(heap.array_type_and_len(instance).is_none());
        assert!(heap.array_type_and_len(0).is_none());
        assert!(heap.array_type_and_len(instance + 100).is_none());
    }

    #[test]
    fn should_copy_no_bytes_that_are_not_those_of_an_array() {
        use crate::vm::heap::layout::testing::layout;
        let heap = Heap::default();
        let array = heap.create_byte_array(&[1, 2, 3, 4, 5]);

        // past its end
        assert!(heap.get_array_bytes(array, 3, 3).is_err());
        assert!(heap.set_array_bytes(array, 4, &[7, 7]).is_err());
        assert_eq!(
            heap.get_entire_array_bytes(array).unwrap(),
            vec![1, 2, 3, 4, 5]
        );
        // of null, of an object that is no array, of no object
        assert!(heap.get_array_bytes(0, 0, 0).is_err());
        let instance = heap.create_instance(JavaInstance::new(layout(3, 16, &[])));
        assert!(heap.get_entire_array_bytes(instance).is_err());
        assert!(heap.set_array_bytes(instance, 0, &[]).is_err());
        assert!(heap.get_array_byte_len(array + 100).is_err());
    }

    #[test]
    fn should_write_an_element_of_an_array_for_any_number_of_threads() {
        let heap = Heap::default();
        let array = heap.create_array("[I", 4);
        std::thread::scope(|scope| {
            for index in 0..4 {
                let heap = &heap;
                scope.spawn(move || {
                    for round in 0..10_000 {
                        heap.set_array_value(array, index, vec![round]).unwrap();
                    }
                });
            }
            // and compares and swaps one of another array meanwhile
            let counter = heap.create_array("[J", 1);
            for expected in 0..10_000 {
                let (held, swapped) = heap
                    .compare_and_exchange_array_by_raw_offset(
                        counter,
                        0,
                        8,
                        &[0, expected],
                        &[0, expected + 1],
                    )
                    .unwrap();
                assert_eq!((held, swapped), (vec![0, expected], true));
            }
        });
        for index in 0..4 {
            assert_eq!(heap.get_array_value(array, index).unwrap(), vec![9_999]);
        }
    }

    #[test]
    fn should_leave_the_reference_of_a_dead_object_unused() {
        let heap = Heap::default();
        let kept = heap.create_array("[B", 1);
        let dropped = heap.create_array("[B", 2);

        assert_eq!(sweep(&heap, |reference| reference == kept), vec![dropped]);

        let new = heap.create_array("[B", 3);
        assert!(new > dropped);
        assert!(heap.get_array_len(dropped).is_err());
        assert_eq!(heap.next_reference(), new + 1);
    }

    #[test]
    fn should_give_the_references_of_dead_objects_to_the_ones_to_come() {
        let heap = Heap::default();
        let kept = heap.create_array("[B", 1);
        let dropped = [heap.create_array("[B", 2), heap.create_array("[I", 3)];
        let next = heap.next_reference();

        let mut dead = sweep(&heap, |reference| reference == kept);
        dead.sort();
        assert_eq!(dead, dropped);
        heap.reuse(dead);

        // two objects take the references of the two that are gone, and are what they are
        let first = heap.create_array("[J", 4);
        let second = heap.create_array("[Ljava/lang/Object;", 5);
        assert!(dropped.contains(&first) && dropped.contains(&second) && first != second);
        assert_eq!(heap.get_instance_name(first).unwrap(), "[J");
        assert_eq!(heap.get_array_len(second).unwrap(), 5);
        assert_eq!(heap.get_array_len(kept).unwrap(), 1);
        assert_eq!(heap.next_reference(), next);

        // with none left to be used again, a reference is made
        assert_eq!(heap.create_array("[B", 6), next);
        assert_eq!(heap.object_count(), 4);
    }

    #[test]
    fn should_lend_an_object_as_what_it_is_whatever_had_its_reference_before() {
        use crate::vm::heap::layout::testing::layout;
        let is_array = |heap: &Heap, reference: i32| {
            heap.inspect(reference, |object| matches!(object, Arr(_)))
        };
        let heap = Heap::default();
        let of_the_class = layout(3, 16, &[]);
        let instance = heap.create_instance(JavaInstance::new(of_the_class));
        let array = heap.create_array("[I", 3);
        assert_eq!(is_array(&heap, instance), Some(false));
        assert_eq!(is_array(&heap, array), Some(true));
        let of_the_class = ClassKey::of_layout(of_the_class);
        assert_eq!(heap.class_key(instance), Some(of_the_class));
        assert_eq!(heap.klass_id(instance), Some(3));
        assert_eq!(heap.klass_id(array), None);

        // both go, and each of their references goes to an object of the other kind
        let mut dead = sweep(&heap, |_| false);
        dead.sort();
        assert_eq!(dead, [instance, array]);
        assert_eq!(is_array(&heap, instance), None);
        heap.reuse(vec![instance]);
        let array_after_instance = heap.create_array("[J", 2);
        heap.reuse(vec![array]);
        let instance_after_array = heap.create_instance(JavaInstance::new(layout(4, 24, &[])));
        assert_eq!(
            (array_after_instance, instance_after_array),
            (instance, array)
        );
        assert_eq!(is_array(&heap, array_after_instance), Some(true));
        assert_eq!(is_array(&heap, instance_after_array), Some(false));
        assert_eq!(heap.get_array_len(array_after_instance).unwrap(), 2);
        assert!(heap.get_array_len(instance_after_array).is_err());

        // a copy is of the kind of what it copies
        let copy = heap.clone_instance(array_after_instance).unwrap();
        assert_eq!(heap.get_instance_name(copy).unwrap(), "[J");
        let copy = heap.clone_instance(instance_after_array).unwrap();
        assert_eq!(is_array(&heap, copy), Some(false));
    }
}
