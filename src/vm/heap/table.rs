//! The table the heap keeps its objects in, each in the slot its reference is the number of.
//!
//! A reference is not looked up, it is counted off: the slot of reference *n* is the *n*th of
//! the table, and what is in the slot is where the object is. Nothing is hashed and nothing is
//! locked on the way from a reference to its object.
//!
//! A slot is one pointer wide, and a value is whatever goes into one pointer and comes back
//! out of it ([`Kept`]): the table knows nothing more of what it keeps.
//!
//! ```text
//!  reference 2 097 155  =  2 × 1 048 576 + 3
//!
//!   chunks            chunk 2
//!  ┌───────┐         ┌───────┬───────┬───────┬───────┬─────
//!  │   0   │────▶    │   0   │   1   │   2   │   3  ─┼───▶ the object
//!  ├───────┤         └───────┴───────┴───────┴───────┴─────
//!  │   1   │────▶
//!  ├───────┤
//!  │   2   │────▶
//!  ├───────┤
//!  │   3   │  not made yet
//! ```
//!
//! The slots are in chunks of a million, which are made as the references get to them and
//! then stay where they are for good: a slot never moves. A chunk is zeroed memory, of which
//! the system gives the pages as slots in them are filled ([`zeroed`]), so the table takes
//! eight bytes for every reference that was ever given out and nothing for the rest.
//!
//! # Who may do what when
//!
//! Any number of threads [`get`](Table::get) objects and [`insert`](Table::insert) them at the
//! same time. An object is where it is from the moment it is inserted until it is removed, and
//! what `get` returns refers to it for as long.
//!
//! Objects are only removed by [`retain`](Table::retain), all those at once that are not kept,
//! and that is the one thing here that is not safe: whoever still had a reference `get`
//! returned to an object that is removed would read memory that was freed. So `retain` is for
//! when no thread but the one that calls it is at the table, and that one has nothing of it in
//! hand.

use super::zeroed;
use parking_lot::Mutex;
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use std::fmt::{Debug, Formatter};
use std::marker::PhantomData;
use std::ptr;
use std::sync::atomic::{AtomicI32, AtomicPtr, AtomicUsize, Ordering};

/// How many of the bits of a reference number its slot in its chunk; the rest number the chunk.
const CHUNK_BITS: u32 = 20;
/// [`CHUNK_BITS`], for the code of the just-in-time compiler
/// ([`Table::chunks_for_compiled_code`]).
pub(crate) const BITS_OF_A_SLOT_IN_ITS_CHUNK: u32 = CHUNK_BITS;
/// How many slots a chunk has.
const CHUNK_SLOTS: usize = 1 << CHUNK_BITS;
/// How many chunks there are at most: enough for every reference there is, of 31 bits.
const CHUNKS: usize = 1 << (31 - CHUNK_BITS);

/// Where an object is, or null where there is none.
type Slot = AtomicPtr<()>;
/// A chunk of slots, or the place of one that was not made yet: where the first slot of the
/// chunk is, and null until the chunk is made.
///
/// It is one pointer and nothing besides, so that the code of the just-in-time compiler gets
/// from a reference to its slot as [`Table::get`] does: by two loads, from an address that it
/// was given once ([`Table::chunks_for_compiled_code`]).
#[repr(transparent)]
struct Chunk(AtomicPtr<Slot>);

impl Chunk {
    /// The slots of the chunk, if it was made.
    #[inline]
    fn get(&self) -> Option<&[Slot]> {
        let first = self.0.load(Ordering::Acquire);
        // SAFETY: a pointer that is not null is that of the `CHUNK_SLOTS` slots which
        // `get_or_make` put here, and they are there until the chunk is dropped.
        (!first.is_null()).then(|| unsafe { std::slice::from_raw_parts(first, CHUNK_SLOTS) })
    }

    /// The slots of the chunk, which is made if it was not made yet. Two threads may make it
    /// at the same time: the chunk of one of them stays, and both get that one.
    fn get_or_make(&self) -> &[Slot] {
        if let Some(slots) = self.get() {
            return slots;
        }
        let made = Box::into_raw(zeroed::slice::<Slot>(CHUNK_SLOTS));
        let ours = made.cast::<Slot>();
        let first = match self.0.compare_exchange(
            ptr::null_mut(),
            ours,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => ours,
            Err(theirs) => {
                // SAFETY: the box that was made above, which nobody else has.
                drop(unsafe { Box::from_raw(made) });
                theirs
            }
        };
        // SAFETY: as in `get`.
        unsafe { std::slice::from_raw_parts(first, CHUNK_SLOTS) }
    }
}

impl Drop for Chunk {
    fn drop(&mut self) {
        let first = *self.0.get_mut();
        if !first.is_null() {
            // SAFETY: the pointer is that of the box of `CHUNK_SLOTS` slots which
            // `get_or_make` made, and nobody has the chunk anymore.
            drop(unsafe { Box::from_raw(ptr::slice_from_raw_parts_mut(first, CHUNK_SLOTS)) });
        }
    }
}

/// What a [`Table`] can keep: a value that goes into the one pointer of a slot, and comes back
/// out of it.
///
/// # Safety
///
/// [`into_raw`](Self::into_raw) returns a pointer that is not null, and that the value can be
/// had back from, on any thread. What [`lend`](Self::lend) returns is good for as long as the
/// value is not had back.
pub(crate) unsafe trait Kept: Sized {
    /// What [`Table::get`] lends of a value: a reference to it, or what stands for one.
    type Lent<'a>
    where
        Self: 'a;

    /// The value as a pointer, which owns it from here on.
    fn into_raw(self) -> *mut ();

    /// The value back from its pointer.
    ///
    /// # Safety
    ///
    /// `raw` is what [`into_raw`](Self::into_raw) returned for a value that was not had back
    /// since, and nothing that was lent of it is in use.
    unsafe fn from_raw(raw: *mut ()) -> Self;

    /// The value of the pointer, lent for `'a`.
    ///
    /// # Safety
    ///
    /// `raw` is what [`into_raw`](Self::into_raw) returned for a value that is not had back
    /// before `'a` ends.
    unsafe fn lend<'a>(raw: *mut ()) -> Self::Lent<'a>;
}

/// The values of the heap by their references: see the module documentation.
pub(crate) struct Table<V: Kept> {
    /// The chunks, each made the first time a reference in it is given out.
    chunks: Box<[Chunk]>,
    /// One past the largest reference given out so far.
    next: AtomicI32,
    /// The references of removed values that are to be given out again ([`reuse`](Self::reuse)),
    /// which they are before a new one is made.
    spare: Mutex<Vec<i32>>,
    /// How many values there are.
    count: AtomicUsize,
    /// The table owns its values, by pointers that say nothing of it to the compiler.
    owns: PhantomData<*mut V>,
}

// SAFETY: the table lends a value to any thread that asks, as the value shared would, and
// drops on one thread what another put in: nothing it does not ask of `V` here.
unsafe impl<V: Kept + Send + Sync> Sync for Table<V> {}
// SAFETY: the table owns its values, and goes where they may go.
unsafe impl<V: Kept + Send> Send for Table<V> {}

impl<V: Kept> Default for Table<V> {
    fn default() -> Self {
        Self::starting_at(1)
    }
}

impl<V: Kept> Table<V> {
    /// A table with nothing in it, whose first reference is `first`: one, but for a test of
    /// what becomes of the last. Zero is no reference: it is null.
    fn starting_at(first: i32) -> Self {
        Self {
            chunks: (0..CHUNKS)
                .map(|_| Chunk(AtomicPtr::new(ptr::null_mut())))
                .collect(),
            next: AtomicI32::new(first),
            spare: Mutex::default(),
            count: AtomicUsize::new(0),
            owns: PhantomData,
        }
    }

    /// Puts `value` in the table and returns its reference: one that is to be given out again
    /// if there is any, and a new one otherwise.
    ///
    /// # Panics
    ///
    /// If there is no reference left: the table has two billion values, or had as many with
    /// none given out again.
    pub(crate) fn insert(&self, value: V) -> i32 {
        let spare = self.spare.lock().pop();
        let reference = spare.unwrap_or_else(|| self.next.fetch_add(1, Ordering::Relaxed));
        let index = usize::try_from(reference)
            .ok()
            .filter(|index| *index != 0)
            .expect("the heap is out of references: it has had two billion objects");
        let chunk = self.chunks[index >> CHUNK_BITS].get_or_make();
        let slot = &chunk[index & (CHUNK_SLOTS - 1)];

        let before = slot.swap(value.into_raw(), Ordering::Release);
        debug_assert!(before.is_null(), "the reference {reference} is taken");
        self.count.fetch_add(1, Ordering::Relaxed);
        reference
    }

    /// The slot of `reference`, if it is one of a chunk that was made.
    fn slot(&self, reference: i32) -> Option<&Slot> {
        let index = usize::try_from(reference).ok()?;
        let chunk = self.chunks.get(index >> CHUNK_BITS)?.get()?;
        Some(&chunk[index & (CHUNK_SLOTS - 1)])
    }

    /// The value `reference` refers to, `None` if there is none: for null, for a reference
    /// that was never given out, and for one whose value was removed.
    #[inline]
    pub(crate) fn get(&self, reference: i32) -> Option<V::Lent<'_>> {
        let value = self.slot(reference)?.load(Ordering::Acquire);
        if value.is_null() {
            return None;
        }
        // SAFETY: a slot holds null or a pointer `insert` made of a value, and the value is
        // there until `retain` removes it, which it does when nobody has what this lent of
        // it, nor gets it meanwhile: that is its contract.
        Some(unsafe { V::lend(value) })
    }

    /// Where the chunks are, for the code of the just-in-time compiler, which goes from a
    /// reference to its slot by itself: one pointer for each chunk, to the first slot of the
    /// chunk, or null for a chunk that was not made yet. They are there for as long as the
    /// table is. [`BITS_OF_A_SLOT_IN_ITS_CHUNK`] of the bits of a reference number its slot in
    /// its chunk, and the bits above them number the chunk.
    ///
    /// The code reads a slot as [`Self::get`] does, and may use what it finds there under
    /// what `get` asks of whoever calls it: for as long as nothing is removed.
    pub(crate) fn chunks_for_compiled_code(&self) -> *const AtomicPtr<()> {
        // a chunk is one pointer, to slots that are one pointer each
        self.chunks.as_ptr().cast()
    }

    /// One past the largest reference given out so far.
    pub(crate) fn next(&self) -> i32 {
        self.next.load(Ordering::Relaxed)
    }

    /// How many values the table has.
    pub(crate) fn len(&self) -> usize {
        self.count.load(Ordering::Relaxed)
    }

    /// The slots that may have a value in them, each with its reference: those of the
    /// references given out so far.
    fn slots(&self) -> impl Iterator<Item = (i32, &Slot)> {
        // past the last reference there is, the count has gone round to below zero
        let given_out = usize::try_from(self.next()).unwrap_or(CHUNKS * CHUNK_SLOTS);
        self.chunks
            .iter()
            .enumerate()
            .take(given_out.div_ceil(CHUNK_SLOTS))
            .filter_map(|(number, chunk)| Some((number << CHUNK_BITS, chunk.get()?)))
            .flat_map(move |(first, chunk)| {
                let slots = chunk.iter().take(given_out - first).enumerate();
                slots.map(move |(place, slot)| ((first + place) as i32, slot))
            })
    }

    /// Removes every value whose reference `keep` does not vouch for, and returns the
    /// references of those removed. None of them is given out again unless it is handed to
    /// [`reuse`](Self::reuse).
    ///
    /// # Safety
    ///
    /// No thread may have a reference [`get`](Self::get) returned to a value that is removed,
    /// and none may get or insert a value while this runs.
    pub(crate) unsafe fn retain(&self, mut keep: impl FnMut(i32) -> bool) -> Vec<i32> {
        let mut removed = Vec::new();
        for (reference, slot) in self.slots() {
            let value = slot.load(Ordering::Relaxed);
            if value.is_null() || keep(reference) {
                continue;
            }
            slot.store(ptr::null_mut(), Ordering::Release);
            // SAFETY: the pointer is one `insert` made of a value, and it is in no slot
            // anymore. Nobody has anything lent of the value, by the contract of this function.
            drop(unsafe { V::from_raw(value) });
            removed.push(reference);
        }
        self.count.fetch_sub(removed.len(), Ordering::Relaxed);
        removed
    }

    /// Has `references` given out again: each goes to one of the next values inserted, before
    /// a new reference is made. They must be references of removed values, each handed in here
    /// once.
    pub(crate) fn reuse(&self, references: Vec<i32>) {
        debug_assert!(references
            .iter()
            .all(|reference| self.get(*reference).is_none()));
        self.spare.lock().extend(references);
    }
}

impl<V: Kept> Drop for Table<V> {
    fn drop(&mut self) {
        for (_, slot) in self.slots() {
            let value = slot.load(Ordering::Relaxed);
            if !value.is_null() {
                // SAFETY: the pointer is one `insert` made of a value, and nobody has anything
                // lent of the value: the table itself is borrowed by nobody anymore.
                drop(unsafe { V::from_raw(value) });
            }
        }
    }
}

/// A table is written out as its values by their references, for the dump of the heap.
impl<V: Kept> Serialize for Table<V>
where
    for<'a> V::Lent<'a>: Serialize,
{
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut values = serializer.serialize_map(None)?;
        for (reference, _) in self.slots() {
            if let Some(value) = self.get(reference) {
                values.serialize_entry(&reference, &value)?;
            }
        }
        values.end()
    }
}

impl<V: Kept> Debug for Table<V> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Table")
            .field("values", &self.len())
            .field("next", &self.next())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;

    /// Has the table keep values of the types of these tests, each in a box of its own.
    macro_rules! kept_in_a_box {
        ($($value:ty),*) => {$(
            // SAFETY: the pointer is that of a box, which is not null, and the value is in
            // the box until it is had back.
            unsafe impl Kept for $value {
                type Lent<'a> = &'a $value;

                fn into_raw(self) -> *mut () {
                    Box::into_raw(Box::new(self)).cast()
                }

                unsafe fn from_raw(raw: *mut ()) -> Self {
                    // SAFETY: `into_raw` made the pointer of a box of this type.
                    *unsafe { Box::from_raw(raw.cast::<$value>()) }
                }

                unsafe fn lend<'a>(raw: *mut ()) -> &'a $value {
                    // SAFETY: `into_raw` made the pointer of a box of this type, which is
                    // there for `'a`.
                    unsafe { &*raw.cast::<$value>() }
                }
            }
        )*};
    }
    kept_in_a_box!(&'static str, i32, (i32, i32), Counted);

    /// A value that counts in `dropped` when it is dropped.
    struct Counted(Arc<AtomicUsize>);

    impl Drop for Counted {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// [`Table::retain`] on a table that is the test's own.
    fn retain<V: Kept>(table: &Table<V>, keep: impl FnMut(i32) -> bool) -> Vec<i32> {
        // SAFETY: no other thread has the table, and this one has nothing of it in hand.
        unsafe { table.retain(keep) }
    }

    #[test]
    fn should_give_each_value_a_reference_of_its_own_from_one_on() {
        let table = Table::default();
        assert_eq!(table.next(), 1);

        assert_eq!(table.insert("first"), 1);
        assert_eq!(table.insert("second"), 2);

        assert_eq!(table.get(1), Some(&"first"));
        assert_eq!(table.get(2), Some(&"second"));
        assert_eq!(table.len(), 2);
        assert_eq!(table.next(), 3);
    }

    #[test]
    fn should_have_no_value_for_what_refers_to_none() {
        let table = Table::default();
        table.insert("value");

        // null, a reference never given out, one of a chunk never made, and no reference at all
        assert_eq!(table.get(0), None);
        assert_eq!(table.get(2), None);
        assert_eq!(table.get(CHUNK_SLOTS as i32 * 5 + 1), None);
        assert_eq!(table.get(i32::MAX), None);
        assert_eq!(table.get(-1), None);
        assert_eq!(table.get(i32::MIN), None);
    }

    #[test]
    fn should_remove_the_values_that_are_not_kept() {
        let dropped = Arc::new(AtomicUsize::new(0));
        let table = Table::default();
        for _ in 0..5 {
            table.insert(Counted(Arc::clone(&dropped)));
        }

        let removed = retain(&table, |reference| reference % 2 == 1);

        assert_eq!(removed, vec![2, 4]);
        assert_eq!(dropped.load(Ordering::Relaxed), 2);
        assert_eq!(table.len(), 3);
        assert!(table.get(1).is_some() && table.get(3).is_some() && table.get(5).is_some());
        assert!(table.get(2).is_none() && table.get(4).is_none());
        // the reference of a removed value is not given out again unless the table is told to
        assert_eq!(table.insert(Counted(Arc::clone(&dropped))), 6);

        // and what is removed once is not removed again
        assert_eq!(retain(&table, |_| false), vec![1, 3, 5, 6]);
        assert_eq!(retain(&table, |_| false), Vec::<i32>::new());
        assert_eq!(dropped.load(Ordering::Relaxed), 6);
        assert_eq!(table.len(), 0);
    }

    #[test]
    fn should_give_out_the_references_to_be_reused_before_new_ones() {
        let table = Table::default();
        let kept = table.insert("kept");
        table.insert("dropped");
        table.insert("dropped as well");

        let removed = retain(&table, |reference| reference == kept);
        table.reuse(removed);

        let new = table.insert("new");
        let newer = table.insert("newer");
        assert!(new != newer && [2, 3].contains(&new) && [2, 3].contains(&newer));
        assert_eq!(table.get(new), Some(&"new"));
        assert_eq!(table.get(newer), Some(&"newer"));
        assert_eq!(table.get(kept), Some(&"kept"));
        // no reference was made for them, and with none left to be reused the next one is new
        assert_eq!(table.next(), 4);
        assert_eq!(table.insert("newest"), 4);
        assert_eq!(table.len(), 4);
    }

    #[test]
    fn should_keep_values_in_chunks_as_references_get_to_them() {
        let table = Table::default();
        let count = CHUNK_SLOTS as i32 + 10;
        for value in 1..=count {
            assert_eq!(table.insert(value), value);
        }

        // on either side of where one chunk ends and the next begins
        for reference in [1, 2, CHUNK_SLOTS as i32 - 1, CHUNK_SLOTS as i32, count] {
            assert_eq!(table.get(reference), Some(&reference));
        }
        assert_eq!(table.get(count + 1), None);
        assert_eq!(table.len(), count as usize);

        // the first chunk is emptied, and the second is as it was
        let removed = retain(&table, |reference| reference >= CHUNK_SLOTS as i32);
        assert_eq!(removed.len(), CHUNK_SLOTS - 1);
        assert_eq!(table.get(CHUNK_SLOTS as i32 - 1), None);
        assert_eq!(table.get(CHUNK_SLOTS as i32), Some(&(CHUNK_SLOTS as i32)));
        assert_eq!(table.get(count), Some(&count));
        assert_eq!(table.len(), 11);
    }

    #[test]
    fn should_take_values_from_any_number_of_threads() {
        const THREADS: i32 = 4;
        const EACH: i32 = 5_000;
        let table = Table::default();
        let references: Vec<Vec<i32>> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..THREADS)
                .map(|thread| {
                    let table = &table;
                    scope.spawn(move || {
                        (0..EACH)
                            .map(|value| {
                                let reference = table.insert((thread, value));
                                // what a thread put in is there for it at once
                                assert_eq!(table.get(reference), Some(&(thread, value)));
                                reference
                            })
                            .collect()
                    })
                })
                .collect();
            threads
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .collect()
        });

        // every value has a reference of its own, and is found by it
        let mut all: Vec<i32> = references.iter().flatten().copied().collect();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), (THREADS * EACH) as usize);
        assert_eq!(table.len(), all.len());
        for (thread, references) in references.iter().enumerate() {
            for (value, reference) in references.iter().enumerate() {
                assert_eq!(table.get(*reference), Some(&(thread as i32, value as i32)));
            }
        }
    }

    #[test]
    fn should_lead_from_a_reference_to_its_value_by_two_loads_of_plain_pointers() {
        // as the code of the just-in-time compiler goes, with nothing but the address of the
        // chunks and the number of bits
        let table = Table::default();
        let references = [table.insert(42), table.insert(43)];
        let chunks = table.chunks_for_compiled_code();
        let value_of = |reference: i32| {
            let index = reference as usize;
            let (chunk, slot) = (
                index >> BITS_OF_A_SLOT_IN_ITS_CHUNK,
                index & ((1 << BITS_OF_A_SLOT_IN_ITS_CHUNK) - 1),
            );
            // SAFETY: a chunk for each of the references there can be, and the slots of
            // a chunk that is made: both pointers, as the table says.
            unsafe {
                let slots = (*chunks.add(chunk)).load(Ordering::Acquire);
                assert!(!slots.is_null(), "the chunk of {reference} is not made");
                let slots = slots.cast::<AtomicPtr<()>>();
                (*slots.add(slot)).load(Ordering::Acquire).cast::<i32>()
            }
        };
        for (reference, value) in references.into_iter().zip([42, 43]) {
            // SAFETY: the pointer of the box that the value is kept in.
            assert_eq!(unsafe { *value_of(reference) }, value);
        }
        // a slot that no value was put in is null, and so is a chunk that was not made
        assert!(value_of(references[1] + 1).is_null());
        // SAFETY: as above.
        let not_made = unsafe { (*chunks.add(CHUNKS - 1)).load(Ordering::Acquire) };
        assert!(not_made.is_null());
    }

    #[test]
    fn should_make_a_chunk_once_when_many_threads_get_to_it_at_the_same_time() {
        for _ in 0..20 {
            let chunk = Chunk(AtomicPtr::new(ptr::null_mut()));
            assert!(chunk.get().is_none());
            let made: Vec<usize> = std::thread::scope(|scope| {
                let threads: Vec<_> = (0..8)
                    .map(|_| scope.spawn(|| chunk.get_or_make().as_ptr() as usize))
                    .collect();
                threads.into_iter().map(|t| t.join().unwrap()).collect()
            });
            // every thread has the one chunk that stayed
            let first = chunk.get().unwrap().as_ptr() as usize;
            assert!(made.iter().all(|slots| *slots == first), "{made:?}");
            assert_eq!(chunk.get().unwrap().len(), CHUNK_SLOTS);
        }
    }

    #[test]
    fn should_drop_its_values_with_itself() {
        let dropped = Arc::new(AtomicUsize::new(0));
        let table = Table::default();
        for _ in 0..3 {
            table.insert(Counted(Arc::clone(&dropped)));
        }
        retain(&table, |reference| reference != 2);
        assert_eq!(dropped.load(Ordering::Relaxed), 1);

        drop(table);

        assert_eq!(dropped.load(Ordering::Relaxed), 3);
    }

    #[test]
    #[should_panic(expected = "the heap is out of references")]
    fn should_give_out_no_reference_past_the_last() {
        let table = Table::starting_at(i32::MAX);
        // the last reference there is, which has a slot like any other
        assert_eq!(table.insert("last"), i32::MAX);
        assert_eq!(table.get(i32::MAX), Some(&"last"));
        assert_eq!(retain(&table, |_| true), Vec::<i32>::new());

        table.insert("one too many");
    }

    #[test]
    fn should_serialize() {
        let table = Table::default();
        table.insert("value1");
        table.insert("value2");
        table.insert("value3");
        retain(&table, |reference| reference != 2);

        assert_eq!(
            serde_json::to_value(&table).unwrap(),
            json!({"1": "value1", "3": "value3"})
        );
    }
}
