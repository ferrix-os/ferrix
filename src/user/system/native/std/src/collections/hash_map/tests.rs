use super::*;
use crate::{collections::HashSet, string::String};

#[test]
fn deletion_skips_a_key_in_its_home_slot_and_moves_the_next_one() {
    for home in 0..8 {
        let mut table = Table::new();
        let hole = table.insert_new(home, 1, 100);
        let _ = table.insert_new(home + 1, 2, 200);
        let _ = table.insert_new(home, 3, 300);
        assert_eq!(table.remove_at(hole).unwrap().key, 1);
        assert!(table.find(home + 1, &2).is_some());
        assert_eq!(table.find(home, &3), Some(hole));
    }
}

#[test]
fn inserts_deletes_and_resizes_match_the_host_map() {
    let mut ours = HashMap::new();
    let mut reference = host::collections::HashMap::new();
    let mut state = 101_u32;
    for value in 0..20_000 {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let key = (state >> 8) % 161;
        match state % 4 {
            0 | 1 => assert_eq!(ours.insert(key, value), reference.insert(key, value)),
            2 => assert_eq!(ours.remove(&key), reference.remove(&key)),
            _ => {
                *ours.entry(key).or_default() += 1;
                *reference.entry(key).or_default() += 1;
            }
        }
        assert_eq!(ours.len(), reference.len());
        if value % 67 == 0 {
            ours.shrink_to_fit();
            assert!(reference.iter().all(|(k, v)| ours.get(k) == Some(v)));
        }
    }
    ours.retain(|key, _| *key % 3 == 0);
    reference.retain(|key, _| *key % 3 == 0);
    assert_eq!(
        ours.drain().collect::<host::collections::HashMap<_, _>>(),
        reference
    );
    assert!(ours.is_empty());
}

#[test]
fn borrowed_key_lookup_and_occupied_entry() {
    let mut map = HashMap::from([(String::from("key"), 1)]);
    assert_eq!(map.get("key"), Some(&1));
    let entry = map.entry(String::from("key")).and_modify(|v| *v += 1);
    assert_eq!(*entry.or_insert(30), 2);
    assert_eq!(map.remove("key"), Some(2));
    assert!(map.try_reserve(usize::MAX).is_err());
    assert!(map.is_empty());
}

#[test]
fn hash_set_keeps_one_of_each() {
    let mut set = HashSet::from(["one", "one", "two"]);
    assert_eq!(set.len(), 2);
    assert!(!set.insert("one"));
    assert!(set.remove("one"));
    assert!(set.contains("two"));
    assert_eq!(set.into_iter().next(), Some("two"));
}
