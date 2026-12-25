use crate::vm::commons::auto_dash_map::auto_dash_map::AutoDashMap;
use dashmap::mapref::one::{Ref, RefMut};
use dashmap::DashMap;
use parking_lot::Mutex;
use serde::ser::SerializeMap;
use serde::Serialize;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;

#[derive(Debug)]
pub struct AutoDashMapI32<V> {
    map: DashMap<i32, V>,
    counter: Arc<AtomicI32>,
    /// The keys of removed values that are to be given out again ([`reuse`](Self::reuse)), which
    /// they are before the counter makes a new one.
    spare: Mutex<Vec<i32>>,
}

impl<V> Default for AutoDashMapI32<V> {
    fn default() -> Self {
        Self {
            map: DashMap::default(),
            counter: Arc::new(AtomicI32::default()),
            spare: Mutex::default(),
        }
    }
}

impl<V> Serialize for AutoDashMapI32<V>
where
    V: Serialize,
{
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let map = self.map.iter().collect::<Vec<_>>(); // snapshot
        let mut ser_map = serializer.serialize_map(Some(map.len()))?;
        for entry in map {
            ser_map.serialize_entry(entry.key(), entry.value())?;
        }
        ser_map.end()
    }
}

impl<V> AutoDashMapI32<V> {
    /// One past the largest key given out so far: the key the next value gets, unless there is
    /// a key to be given out again.
    pub fn next_key(&self) -> i32 {
        self.counter.load(Ordering::Relaxed)
    }

    /// How many values the map holds.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Removes every value whose key `keep` does not vouch for, and returns the keys of those
    /// removed.
    pub fn retain(&self, mut keep: impl FnMut(i32) -> bool) -> Vec<i32> {
        let mut removed = Vec::new();
        self.map.retain(|key, _| {
            let kept = keep(*key);
            if !kept {
                removed.push(*key);
            }
            kept
        });
        removed
    }

    /// Has `keys` given out again: each goes to one of the next values inserted, before a new
    /// key is made. They must be keys of removed values, each handed in here once.
    pub fn reuse(&self, keys: Vec<i32>) {
        debug_assert!(keys.iter().all(|key| !self.map.contains_key(key)));
        self.spare.lock().extend(keys);
    }
}

impl<V> AutoDashMap<V> for AutoDashMapI32<V> {
    type Key = i32;

    fn new(start_from: Self::Key) -> Self {
        Self {
            map: DashMap::new(),
            counter: Arc::new(AtomicI32::new(start_from)),
            spare: Mutex::default(),
        }
    }

    fn insert_auto(&self, value: V) -> Self::Key {
        let spare = self.spare.lock().pop();
        // relaxed is sufficient here
        let key = spare.unwrap_or_else(|| self.counter.fetch_add(1, Ordering::Relaxed));
        self.map.insert(key, value);
        key
    }

    fn get(&self, key: Self::Key) -> Option<Ref<'_, Self::Key, V>> {
        self.map.get(&key)
    }

    fn get_mut(&self, key: Self::Key) -> Option<RefMut<'_, Self::Key, V>> {
        self.map.get_mut(&key)
    }

    fn remove(&self, key: Self::Key) -> Option<V> {
        self.map.remove(&key).map(|entry| entry.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{self, json};

    #[test]
    fn should_create_default_map() {
        let map = AutoDashMapI32::default();
        let key1 = map.insert_auto("value0");
        let key2 = map.insert_auto("value1");
        assert_eq!(key1, 0);
        assert_eq!(key2, 1);
    }

    #[test]
    fn should_insert_entry() {
        let map = AutoDashMapI32::new(1000);
        let key1 = map.insert_auto("value1000");
        let key2 = map.insert_auto("value1001");
        assert_eq!(key1, 1000);
        assert_eq!(key2, 1001);
    }

    #[test]
    fn should_return_const_value() {
        let map = AutoDashMapI32::new(1000);
        let key = map.insert_auto("value1000");
        let value = map.get(key).unwrap();
        assert_eq!(*value, "value1000");
    }

    #[test]
    fn should_mutate_value() {
        let map = AutoDashMapI32::new(1);
        let key = map.insert_auto("value");
        {
            let mut value = map.get_mut(key).unwrap();
            assert_eq!(*value, "value");
            *value = "new_value";
        }
        let modified_value = map.get(key).unwrap();
        assert_eq!(*modified_value, "new_value");
    }

    #[test]
    fn should_remove_entry() {
        let map = AutoDashMapI32::new(1);
        let key = map.insert_auto("value");
        let removed_value = map.remove(key).unwrap();
        assert_eq!(removed_value, "value");
        assert!(map.get(key).is_none());
    }

    #[test]
    fn should_retain_the_entries_vouched_for() {
        let map = AutoDashMapI32::new(1);
        let kept = map.insert_auto("kept");
        let dropped = map.insert_auto("dropped");
        assert_eq!(map.next_key(), 3);

        let removed = map.retain(|key| key == kept);

        assert_eq!(removed, vec![dropped]);
        assert_eq!(map.len(), 1);
        assert!(map.get(kept).is_some());
        assert!(map.get(dropped).is_none());
        // the key of a removed value is not given out again unless the map is told to
        assert_eq!(map.insert_auto("new"), 3);
    }

    #[test]
    fn should_give_out_the_keys_to_be_reused_before_new_ones() {
        let map = AutoDashMapI32::new(1);
        let kept = map.insert_auto("kept");
        map.insert_auto("dropped");
        map.insert_auto("dropped as well");

        let removed = map.retain(|key| key == kept);
        map.reuse(removed);

        let new = map.insert_auto("new");
        let newer = map.insert_auto("newer");
        assert!(new != newer && [2, 3].contains(&new) && [2, 3].contains(&newer));
        assert_eq!(*map.get(new).unwrap(), "new");
        assert_eq!(*map.get(newer).unwrap(), "newer");
        // no key was made for them, and with none left to be reused the next one is new
        assert_eq!(map.next_key(), 4);
        assert_eq!(map.insert_auto("newest"), 4);
        assert_eq!(map.len(), 4);
    }

    #[test]
    fn should_serialize() {
        let map = AutoDashMapI32::new(1);
        map.insert_auto("value1");
        map.insert_auto("value2");
        let actual = serde_json::to_value(&map).unwrap();
        let expected = json!({
            "1": "value1",
            "2": "value2",
        });

        assert_eq!(actual, expected);
    }

    #[test]
    fn should_return_none_on_getting_none_existing_entry() {
        let map = AutoDashMapI32::new(1);
        map.insert_auto("value");
        assert!(map.get(999).is_none());
    }

    #[test]
    fn should_return_none_on_removing_none_existing_entry() {
        let map = AutoDashMapI32::new(1);
        map.insert_auto("value");
        assert!(map.remove(999).is_none());
    }
}
