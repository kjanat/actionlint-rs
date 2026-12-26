mod tree_of_shared_nodes;

use std::sync::Arc;

use crate::shared_sorted_map::tree_of_shared_nodes::EntriesOfATree;
use crate::shared_sorted_map::tree_of_shared_nodes::TreeOfSharedNodes;

/// The largest payload objects of GitHub events have about a hundred properties.
const MOST_ENTRIES_IN_A_LIST: usize = 128;

pub(crate) type SharedEntry<Value> = Arc<(String, Value)>;

/// A map in the order of its keys. A copy shares its entries with the original.
///
/// A map with many entries is a tree, in which a new entry in a copy copies only the few nodes that
/// lead to it. No entry is ever removed, so two maps with the same entries are both a list or both
/// a tree.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SharedSortedMap<Value> {
    List(Arc<Vec<SharedEntry<Value>>>),
    Tree(TreeOfSharedNodes<Value>),
}

impl<Value> Default for SharedSortedMap<Value> {
    fn default() -> Self {
        Self::List(Arc::default())
    }
}

fn position_in<Value>(list: &[SharedEntry<Value>], key: &str) -> Result<usize, usize> {
    list.binary_search_by(|entry| entry.0.as_str().cmp(key))
}

impl<Value> SharedSortedMap<Value> {
    /// Adds an entry or replaces the one with the same key.
    pub(crate) fn insert(&mut self, key: String, value: Value) {
        let entry = Arc::new((key, value));
        match self {
            Self::Tree(tree) => {
                tree.insert(entry);
            }
            Self::List(list) => match position_in(list, &entry.0) {
                Ok(position) => Arc::make_mut(list)[position] = entry,
                Err(position) if list.len() < MOST_ENTRIES_IN_A_LIST => {
                    Arc::make_mut(list).insert(position, entry);
                }
                Err(_) => {
                    let mut tree: TreeOfSharedNodes<Value> = list.iter().map(Arc::clone).collect();
                    tree.insert(entry);
                    *self = Self::Tree(tree);
                }
            },
        }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Self::List(list) => position_in(list, key)
                .ok()
                .map(|position| &list[position].1),
            Self::Tree(tree) => tree.get(key),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        match self {
            Self::List(list) => list.is_empty(),
            Self::Tree(tree) => tree.is_empty(),
        }
    }

    /// Whether one of the maps is a copy of the other and neither has changed since, without a look
    /// at their entries.
    pub(crate) fn is_an_unchanged_copy_of(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::List(list), Self::List(other)) => Arc::ptr_eq(list, other),
            (Self::Tree(tree), Self::Tree(other)) => tree.is_an_unchanged_copy_of(other),
            (Self::List(_), Self::Tree(_)) | (Self::Tree(_), Self::List(_)) => false,
        }
    }

    pub(crate) fn iter(&self) -> Entries<'_, Value> {
        match self {
            Self::List(list) => Entries::OfAList {
                last_key: "",
                unread: list,
            },
            Self::Tree(tree) => Entries::OfATree(tree.iter()),
        }
    }
}

/// The entries of a map in the order of their keys.
pub(crate) enum Entries<'map, Value> {
    OfAList {
        last_key: &'map str,
        unread: &'map [SharedEntry<Value>],
    },
    OfATree(EntriesOfATree<'map, Value>),
}

impl<'map, Value> Iterator for Entries<'map, Value> {
    type Item = (&'map str, &'map Value);

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::OfAList { last_key, unread } => {
                let (entry, later) = unread.split_first()?;
                *unread = later;
                *last_key = &entry.0;
                Some((last_key, &entry.1))
            }
            Self::OfATree(entries) => entries.next(),
        }
    }

    fn fold<Folded, Add>(self, start: Folded, mut add: Add) -> Folded
    where
        Add: FnMut(Folded, Self::Item) -> Folded,
    {
        match self {
            Self::OfAList { unread, .. } => unread.iter().fold(start, |folded, entry| {
                add(folded, (entry.0.as_str(), &entry.1))
            }),
            Self::OfATree(entries) => entries.fold(start, add),
        }
    }
}

/// The part of the key that its first characters make up.
fn start_of(key: &str, character_count: usize) -> &str {
    key.char_indices()
        .nth(character_count)
        .map_or(key, |(end, _)| &key[..end])
}

impl<Value> Entries<'_, Value> {
    /// Skips the entries that come next and whose key has the same first characters as the last
    /// one, without a look at each of them.
    pub(crate) fn skip_keys_with_the_same_first_characters(&mut self, character_count: usize) {
        match self {
            Self::OfAList { last_key, unread } => {
                let start = start_of(last_key, character_count);
                let skipped = unread.partition_point(|entry| entry.0.starts_with(start));
                *unread = &unread[skipped..];
            }
            Self::OfATree(entries) => {
                entries.skip_keys_with_the_same_first_characters(character_count);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    const ENTRY_COUNTS_OF_A_LIST_AND_A_TREE: [usize; 2] = [60, 3 * MOST_ENTRIES_IN_A_LIST];

    fn key(number: usize) -> String {
        format!("step{number}")
    }

    fn map_of(numbers: impl IntoIterator<Item = usize>) -> SharedSortedMap<usize> {
        let mut map = SharedSortedMap::default();
        for number in numbers {
            map.insert(key(number), number);
        }
        map
    }

    fn is_a_tree<Value>(map: &SharedSortedMap<Value>) -> bool {
        match map {
            SharedSortedMap::List(_) => false,
            SharedSortedMap::Tree(_) => true,
        }
    }

    #[test]
    fn a_map_becomes_a_tree_when_a_new_entry_does_not_fit_in_the_list() {
        let mut map = map_of(0..MOST_ENTRIES_IN_A_LIST);
        map.insert(key(0), 1000);
        similar_asserts::assert_eq!(actual: is_a_tree(&map), expected: false);
        map.insert(key(MOST_ENTRIES_IN_A_LIST), 1);
        similar_asserts::assert_eq!(actual: is_a_tree(&map), expected: true);
        similar_asserts::assert_eq!(actual: map.get(&key(0)), expected: Some(&1000));
    }

    #[test]
    fn a_map_gives_its_entries_in_the_order_of_their_keys_and_the_last_value_of_each() {
        for count in ENTRY_COUNTS_OF_A_LIST_AND_A_TREE {
            let mut map = SharedSortedMap::default();
            let mut expected = BTreeMap::new();
            for value in 0..3 * count {
                let number = value * 7 % count;
                map.insert(key(number), value);
                expected.insert(key(number), value);
            }
            similar_asserts::assert_eq!(
                actual: map.iter().map(|(key, value)| (key.to_owned(), *value)).collect::<Vec<_>>(),
                expected: expected.clone().into_iter().collect::<Vec<_>>()
            );
            similar_asserts::assert_eq!(
                actual: (0..=count).map(|number| map.get(&key(number)).copied()).collect::<Vec<_>>(),
                expected: (0..=count)
                    .map(|number| expected.get(&key(number)).copied())
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn a_new_entry_in_a_copy_leaves_the_original_as_it_was() {
        for count in ENTRY_COUNTS_OF_A_LIST_AND_A_TREE {
            let original = map_of(0..count);
            let mut copy = original.clone();
            similar_asserts::assert_eq!(actual: copy.is_an_unchanged_copy_of(&original), expected: true);
            for number in count / 2..count + 10 {
                copy.insert(key(number), 1000);
            }
            similar_asserts::assert_eq!(actual: copy.is_an_unchanged_copy_of(&original), expected: false);
            similar_asserts::assert_eq!(actual: original == map_of(0..count), expected: true);
            similar_asserts::assert_eq!(actual: copy.iter().count(), expected: count + 10);
        }
    }

    #[test]
    fn maps_with_the_same_entries_are_equal_in_whatever_order_they_were_added() {
        for count in ENTRY_COUNTS_OF_A_LIST_AND_A_TREE {
            let ascending = map_of(0..count);
            let mut descending = map_of((0..count).rev());
            similar_asserts::assert_eq!(actual: ascending == descending, expected: true);
            descending.insert(key(0), 1);
            similar_asserts::assert_eq!(actual: ascending == descending, expected: false);
        }
    }

    #[test]
    fn the_entries_after_a_skip_are_those_whose_key_starts_with_other_characters() {
        for count in ENTRY_COUNTS_OF_A_LIST_AND_A_TREE {
            let mut map = map_of(0..count);
            map.insert("a".to_owned(), 0);
            map.insert("z".to_owned(), 0);
            let sorted: Vec<&str> = map.iter().map(|(key, _)| key).collect();
            for (last, key) in sorted.iter().enumerate() {
                for character_count in 0..=key.len() {
                    let mut entries = map.iter();
                    similar_asserts::assert_eq!(
                        actual: entries.nth(last).map(|(key, _)| key),
                        expected: Some(*key)
                    );
                    entries.skip_keys_with_the_same_first_characters(character_count);
                    similar_asserts::assert_eq!(
                        actual: entries.map(|(key, _)| key).collect::<Vec<_>>(),
                        expected: sorted[last + 1..]
                            .iter()
                            .copied()
                            .skip_while(|later| later.starts_with(&key[..character_count]))
                            .collect::<Vec<_>>(),
                        "{character_count} characters of {key}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_fold_reads_the_entries_that_one_after_the_other_would_give() {
        for count in ENTRY_COUNTS_OF_A_LIST_AND_A_TREE {
            let map = map_of(0..count);
            for already_read in 0..=count {
                let rest = || {
                    let mut entries = map.iter();
                    entries.by_ref().take(already_read).for_each(drop);
                    entries
                };
                let mut one_after_the_other = Vec::new();
                for (_, number) in rest() {
                    one_after_the_other.push(*number);
                }
                let folded = rest().fold(Vec::new(), |mut numbers, (_, number)| {
                    numbers.push(*number);
                    numbers
                });
                similar_asserts::assert_eq!(actual: folded, expected: one_after_the_other);
            }
        }
    }
}
