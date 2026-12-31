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
//!   the slots, one after the other                    addresses with no memory yet
//!  ┌───────┬───────┬───────┬───────┬─────   ─────┬── ── ── ── ── ── ── ── ── ──
//!  │   0   │   1   │   2   │   3   │               │
//!  └───────┴───────┴───────┴───┬───┴─────   ─────┴── ── ── ── ── ── ── ── ── ──
//!     null                     ▼
//!                          the object of reference 3
//! ```
//!
//! The table has the addresses of a slot for every number of 32 bits there is, in one piece
//! ([`Reserved`]), and memory for a million slots more each time the references get there. A slot
//! never moves. The memory is zeros, of which the system gives the pages as slots in them are
//! filled, so the table takes eight bytes for every reference that was ever given out and nothing
//! for the rest.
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

use super::reserved::Reserved;
use crate::vm::commons::together::together;
use parking_lot::Mutex;
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use std::fmt::{Debug, Formatter};
use std::marker::PhantomData;
use std::ptr;
use std::sync::atomic::{AtomicI32, AtomicPtr, AtomicUsize, Ordering};

/// How many slots get their memory at a time.
const STEP: usize = 1 << 20;
/// How many slots there are addresses for: one for each number of 32 bits. No reference is above
/// half of them. The code of the just-in-time compiler goes by whatever the program has for a
/// reference, and finds nothing for a number that is none.
const SLOTS: usize = 1 << 32;
/// How many slots a thread goes over at a time where some remove values.
const PIECE: usize = 1 << 14;
/// How many references there can be: those of 31 bits.
const REFERENCES: usize = 1 << 31;

/// Where an object is, or null where there is none.
type Slot = AtomicPtr<()>;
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
    /// The addresses of the slots, [`SLOTS`] of them.
    slots: Reserved,
    /// How many of the slots have memory: the first so many.
    made: AtomicUsize,
    /// Taken by whoever makes memory for more slots.
    makes: Mutex<()>,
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
            slots: Reserved::new(SLOTS * size_of::<Slot>()),
            made: AtomicUsize::new(0),
            makes: Mutex::default(),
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
        if index >= self.made.load(Ordering::Acquire) {
            self.make_up_to(index);
        }
        let slot = self.slot(reference).expect("the slot was made");

        let before = slot.swap(value.into_raw(), Ordering::Release);
        debug_assert!(before.is_null(), "the reference {reference} is taken");
        self.count.fetch_add(1, Ordering::Relaxed);
        reference
    }

    /// Makes memory for the slot `index`, and for all before it.
    #[cold]
    fn make_up_to(&self, index: usize) {
        let _makes = self.makes.lock();
        let made = self.made.load(Ordering::Relaxed);
        // a reference is taken by one thread and the one after it by another, which can be first
        let needed = (index + 1).next_multiple_of(STEP);
        if needed > made {
            let bytes = size_of::<Slot>();
            self.slots.make(made * bytes, (needed - made) * bytes);
            self.made.store(needed, Ordering::Release);
        }
    }

    /// The slots that have memory.
    #[inline]
    fn made(&self) -> &[Slot] {
        let made = self.made.load(Ordering::Acquire);
        // SAFETY: so many slots were made, of zeros, which are null. They stay where they are for
        // as long as the table is there.
        unsafe { std::slice::from_raw_parts(self.slots.first().cast::<Slot>(), made) }
    }

    /// The slot of `reference`, if it was made.
    #[inline]
    fn slot(&self, reference: i32) -> Option<&Slot> {
        self.made().get(usize::try_from(reference).ok()?)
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

    /// Where the slots are and how many of them have memory, for the code of the just-in-time
    /// compiler, which goes from a reference to its object by itself: by one load from the slot of
    /// that number, which is null if there is no object. Both are there for as long as the table
    /// is. Where a slot can be read that has no memory ([`Reserved`]), the code need not ask how
    /// many have.
    ///
    /// The code may use what it finds in a slot under what [`Self::get`] asks of whoever calls
    /// it: for as long as nothing is removed.
    pub(crate) fn slots_for_compiled_code(&self) -> (*const AtomicPtr<()>, *const AtomicUsize) {
        (self.slots.first().cast_const().cast(), &raw const self.made)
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
        let given_out = usize::try_from(self.next()).unwrap_or(REFERENCES);
        let slots = self.made().iter().take(given_out).enumerate();
        slots.map(|(reference, slot)| (reference as i32, slot))
    }

    /// Removes every value whose reference `keep` does not vouch for, and returns the
    /// references of those removed, in their order. None of them is given out again unless it is
    /// handed to [`reuse`](Self::reuse). `threads` threads do it, at the most: this one and others
    /// that are started for it.
    ///
    /// # Safety
    ///
    /// No thread may have a reference [`get`](Self::get) returned to a value that is removed,
    /// and none may get or insert a value while this runs.
    pub(crate) unsafe fn retain(
        &self,
        threads: usize,
        keep: impl Fn(i32) -> bool + Sync,
    ) -> Vec<i32>
    where
        V: Send,
    {
        let given_out = usize::try_from(self.next()).unwrap_or(REFERENCES);
        let slots = &self.made()[..given_out.min(self.made().len())];
        // The slots are gone over in pieces, each by the thread that takes it: a piece with many
        // values to drop takes longer than one with few.
        let next = AtomicUsize::new(0);
        let sweeps = || {
            let mut swept = Vec::new();
            loop {
                let piece = next.fetch_add(1, Ordering::Relaxed);
                let Some(slots) = slots.chunks(PIECE).nth(piece) else {
                    return swept;
                };
                // SAFETY: by the contract of this function, and no other thread has this piece.
                let removed = unsafe { Self::retain_of(piece * PIECE, slots, &keep) };
                swept.push((piece, removed));
            }
        };
        let threads = threads.min(slots.len().div_ceil(PIECE));
        let mut swept = together(threads, sweeps).concat();
        swept.sort_unstable_by_key(|(piece, _)| *piece);
        let mut removed = Vec::with_capacity(swept.iter().map(|(_, of)| of.len()).sum());
        for (_, mut of_the_piece) in swept {
            removed.append(&mut of_the_piece);
        }
        self.count.fetch_sub(removed.len(), Ordering::Relaxed);
        removed
    }

    /// [`retain`](Self::retain) for `slots`, the first of which is that of the reference `first`.
    ///
    /// # Safety
    ///
    /// As for [`retain`](Self::retain), and no other thread goes over these slots.
    unsafe fn retain_of(first: usize, slots: &[Slot], keep: impl Fn(i32) -> bool) -> Vec<i32> {
        let mut removed = Vec::new();
        for (place, slot) in slots.iter().enumerate() {
            let reference = (first + place) as i32;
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
    fn retain<V: Kept + Send>(table: &Table<V>, keep: impl Fn(i32) -> bool + Sync) -> Vec<i32> {
        // SAFETY: no other thread has the table, and this one has nothing of it in hand.
        unsafe { table.retain(1, keep) }
    }

    #[test]
    fn should_remove_the_same_values_with_any_number_of_threads() {
        for threads in [1, 2, 8] {
            let dropped = Arc::new(AtomicUsize::new(0));
            let table = Table::default();
            let count = 5 * PIECE as i32 + 3;
            for _ in 0..count {
                table.insert(Counted(Arc::clone(&dropped)));
            }
            let is_kept = |reference: i32| reference % 3 == 0;
            // SAFETY: as in `retain`.
            let removed = unsafe { table.retain(threads, is_kept) };
            let expected: Vec<i32> = (1..=count).filter(|of| !is_kept(*of)).collect();
            assert_eq!(removed, expected, "{threads}");
            assert_eq!(dropped.load(Ordering::Relaxed), removed.len());
            assert_eq!(table.len(), count as usize - removed.len());
            assert!((1..=count).all(|of| table.get(of).is_some() == is_kept(of)));
        }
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

        // null, a reference never given out, one with no memory for its slot, and no reference at all
        assert_eq!(table.get(0), None);
        assert_eq!(table.get(2), None);
        assert_eq!(table.get(STEP as i32 * 5 + 1), None);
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
    fn should_make_memory_as_references_get_to_it() {
        let table = Table::default();
        let count = STEP as i32 + 10;
        for value in 1..=count {
            assert_eq!(table.insert(value), value);
        }

        // on either side of where the memory ends that was made first
        for reference in [1, 2, STEP as i32 - 1, STEP as i32, count] {
            assert_eq!(table.get(reference), Some(&reference));
        }
        assert_eq!(table.get(count + 1), None);
        assert_eq!(table.len(), count as usize);

        // the first million is emptied, and what comes after is as it was
        let removed = retain(&table, |reference| reference >= STEP as i32);
        assert_eq!(removed.len(), STEP - 1);
        assert_eq!(table.get(STEP as i32 - 1), None);
        assert_eq!(table.get(STEP as i32), Some(&(STEP as i32)));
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
    fn should_lead_from_a_reference_to_its_value_by_one_load() {
        // as the code of the just-in-time compiler goes, with nothing but the two addresses
        let table = Table::default();
        let references = [table.insert(42), table.insert(43)];
        let (slots, made) = table.slots_for_compiled_code();
        // SAFETY: the count is there for as long as the table is.
        assert_eq!(unsafe { (*made).load(Ordering::Acquire) }, STEP);
        // SAFETY: a slot that was made.
        let value_of =
            |reference: i32| unsafe { (*slots.add(reference as usize)).load(Ordering::Acquire) };
        for (reference, value) in references.into_iter().zip([42, 43]) {
            // SAFETY: the pointer of the box that the value is kept in.
            assert_eq!(unsafe { *value_of(reference).cast::<i32>() }, value);
        }
        // null for null, and in a slot that no value was put in
        assert!(value_of(0).is_null());
        assert!(value_of(references[1] + 1).is_null());
        // and where every slot can be read, for the largest number there is
        #[cfg(unix)]
        // SAFETY: there are addresses for a slot of each number.
        assert!(unsafe { (*slots.add(u32::MAX as usize)).load(Ordering::Acquire) }.is_null());
    }

    #[test]
    fn should_make_memory_once_when_many_threads_get_there_at_the_same_time() {
        for _ in 0..20 {
            // the last reference with memory after the first step, and those after it
            let table = Table::starting_at(STEP as i32 - 1);
            let references: Vec<i32> = std::thread::scope(|scope| {
                let threads: Vec<_> = (0..8).map(|_| scope.spawn(|| table.insert(7))).collect();
                threads.into_iter().map(|t| t.join().unwrap()).collect()
            });
            assert!(references
                .iter()
                .all(|reference| table.get(*reference) == Some(&7)));
            assert_eq!(table.made.load(Ordering::Relaxed), 2 * STEP);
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
        // the last reference was given out, and the count has gone round
        let table = Table::starting_at(i32::MIN);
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
