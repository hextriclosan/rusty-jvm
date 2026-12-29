//! What is found by a number that was given out in order: the classes, by their ids.
//!
//! A class is asked for by its id all the time: the class of an object is the id that the
//! layout of the object has, and the class that a mirror stands for is an id in the mirror.
//! The ids are given out one after the other from zero, and no class is ever unloaded. So a
//! class is at the place of its id in a table that only grows: a look is an index, with no
//! hash and no lock.
//!
//! The table is made of buckets, each twice as large as the one before it. A bucket is made
//! when the first of its places is filled, and is never moved after, so a reference into it
//! holds for as long as the table is there.

use once_cell::race::OnceBox;
use std::fmt::{Debug, Formatter};
use std::sync::OnceLock;

/// The first bucket has two to the power of this many places.
const FIRST_BITS: u32 = 10;
/// How many places the first bucket has.
const FIRST: usize = 1 << FIRST_BITS;
/// How many buckets there can be: enough for every number there is.
const BUCKETS: usize = (usize::BITS - FIRST_BITS) as usize;

/// A table of values, each at the place of its number. A value is put in once and stays.
pub(crate) struct ById<T> {
    buckets: [OnceBox<Box<[OnceLock<T>]>>; BUCKETS],
}

impl<T> ById<T> {
    pub(crate) const fn new() -> Self {
        Self {
            buckets: [const { OnceBox::new() }; BUCKETS],
        }
    }

    /// Which bucket the place of `id` is in, and where in the bucket. `None` for an id past
    /// the last place that the buckets have.
    fn place(id: usize) -> Option<(usize, usize)> {
        // the buckets together, up to the one of this id, have a power of two of places, less
        // those of a bucket that would come before the first
        let at = id.checked_add(FIRST)?;
        let bucket = (at.ilog2() - FIRST_BITS) as usize;
        Some((bucket, at - (FIRST << bucket)))
    }

    /// What is at `id`, if something was put there.
    #[cfg_attr(optimized, inline(always))]
    pub(crate) fn get(&self, id: usize) -> Option<&T> {
        let (bucket, index) = Self::place(id)?;
        self.buckets.get(bucket)?.get()?.get(index)?.get()
    }

    /// Puts `value` at `id` unless something is there, and gives what is there after that.
    /// `None` for an id that has no place.
    pub(crate) fn put(&self, id: usize, value: T) -> Option<&T> {
        let (bucket, index) = Self::place(id)?;
        let places = self.buckets.get(bucket)?.get_or_init(|| {
            let places = (0..FIRST << bucket).map(|_| OnceLock::new());
            Box::new(places.collect())
        });
        Some(places.get(index)?.get_or_init(|| value))
    }
}

impl<T> Default for ById<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// Shows how many buckets were made, not what is in them.
impl<T> Debug for ById<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let made = self.buckets.iter().filter(|b| b.get().is_some()).count();
        f.debug_struct("ById").field("buckets", &made).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_give_each_id_a_place_of_its_own() {
        // the first bucket has the first 1,024 ids, the next one twice as many, and so on
        assert_eq!(ById::<u8>::place(0), Some((0, 0)));
        assert_eq!(ById::<u8>::place(1023), Some((0, 1023)));
        assert_eq!(ById::<u8>::place(1024), Some((1, 0)));
        assert_eq!(ById::<u8>::place(3071), Some((1, 2047)));
        assert_eq!(ById::<u8>::place(3072), Some((2, 0)));
        assert_eq!(ById::<u8>::place(7167), Some((2, 4095)));
        assert_eq!(ById::<u8>::place(7168), Some((3, 0)));

        // no two ids have one place, and each place is one of its bucket
        let mut last = (0, 0);
        for id in 1..100_000 {
            let (bucket, index) = ById::<u8>::place(id).unwrap();
            assert!(index < FIRST << bucket, "id {id}");
            assert!(
                (bucket, index) == (last.0, last.1 + 1) || (bucket, index) == (last.0 + 1, 0),
                "id {id}"
            );
            last = (bucket, index);
        }

        // the largest ids there are: the last has no place, the one before it is in the last
        // bucket
        assert_eq!(ById::<u8>::place(usize::MAX), None);
        assert_eq!(ById::<u8>::place(usize::MAX - FIRST + 1), None);
        let (bucket, _) = ById::<u8>::place(usize::MAX - FIRST).unwrap();
        assert_eq!(bucket, BUCKETS - 1);
    }

    #[test]
    fn should_find_what_was_put_at_an_id() {
        let table = ById::new();
        assert_eq!(table.get(0), None);
        assert_eq!(table.get(5000), None);

        for id in [0, 1, 1023, 1024, 5000, 70_000] {
            assert_eq!(table.put(id, id * 2), Some(&(id * 2)));
        }
        for id in [0, 1, 1023, 1024, 5000, 70_000] {
            assert_eq!(table.get(id), Some(&(id * 2)), "id {id}");
        }
        // nothing at an id next to one that was filled, in a bucket that is there or not
        for id in [2, 1022, 1025, 4999, 5001, 69_999, 1_000_000, usize::MAX] {
            assert_eq!(table.get(id), None, "id {id}");
        }
        assert_eq!(table.put(usize::MAX, 1), None);
    }

    #[test]
    fn should_keep_what_was_put_first() {
        let table = ById::new();
        assert_eq!(table.put(7, "first"), Some(&"first"));
        assert_eq!(table.put(7, "second"), Some(&"first"));
        assert_eq!(table.get(7), Some(&"first"));
    }

    #[test]
    fn should_not_move_what_it_has_when_it_grows() {
        let table = ById::new();
        let first = table.put(0, String::from("zero")).unwrap();
        // many buckets later, the first value is where it was
        for id in 1..20_000 {
            table.put(id, id.to_string());
        }
        assert!(std::ptr::eq(first, table.get(0).unwrap()));
        assert_eq!(first, "zero");
        assert_eq!(table.get(19_999).map(String::as_str), Some("19999"));
    }

    #[test]
    fn should_take_values_from_threads_at_once() {
        let table = ById::new();
        std::thread::scope(|scope| {
            for thread in 0..8 {
                let table = &table;
                scope.spawn(move || {
                    for id in 0..5000 {
                        // each id is filled by every thread: the first one wins, for all
                        let there = *table.put(id, (id, thread)).unwrap();
                        assert_eq!(there.0, id);
                        assert_eq!(table.get(id), Some(&there));
                    }
                });
            }
        });
        for id in 0..5000 {
            assert_eq!(table.get(id).map(|there| there.0), Some(id));
        }
    }
}
