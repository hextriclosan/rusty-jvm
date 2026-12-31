//! The tables of the VM by a key: those of the standard library, of `dashmap` and of `indexmap`,
//! with a hash function that is made for speed.
//!
//! The one that they have by default withstands keys that somebody picks to make a table slow. The
//! keys here are the names and the ids of classes, methods and fields, and references: they come
//! from the program that the VM runs, which can be slow with no such help. This one still starts from
//! a number that is another one at each start of the VM.

pub(crate) type FastHash = foldhash::fast::RandomState;
pub(crate) type HashMap<K, V> = std::collections::HashMap<K, V, FastHash>;
pub(crate) type HashSet<K> = std::collections::HashSet<K, FastHash>;
pub(crate) type DashMap<K, V> = dashmap::DashMap<K, V, FastHash>;
pub(crate) type IndexMap<K, V> = indexmap::IndexMap<K, V, FastHash>;
pub(crate) type IndexSet<K> = indexmap::IndexSet<K, FastHash>;
