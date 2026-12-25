use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

/// A map in the order of its keys. A copy shares its entries with the original, and a new entry in
/// one of them copies only the few nodes that lead to it.
///
/// It is a treap: a binary search tree by key in which each node has a higher priority than the
/// nodes below it. The priority is a hash of the key, so two maps with the same keys have the same
/// nodes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SharedSortedMap<Value> {
    root: Option<Arc<Node<Value>>>,
}

#[derive(Debug, PartialEq)]
struct Node<Value> {
    entry: Arc<(String, Value)>,
    priority: u64,
    left: Option<Arc<Self>>,
    right: Option<Arc<Self>>,
}

impl<Value> Clone for Node<Value> {
    fn clone(&self) -> Self {
        Self {
            entry: Arc::clone(&self.entry),
            priority: self.priority,
            left: self.left.clone(),
            right: self.right.clone(),
        }
    }
}

impl<Value> Default for SharedSortedMap<Value> {
    fn default() -> Self {
        Self { root: None }
    }
}

fn priority_of(key: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}

fn make_the_left_child_the_root<Value>(root: &mut Arc<Node<Value>>) {
    let node = Arc::make_mut(root);
    let Some(mut left) = node.left.take() else {
        return;
    };
    node.left = Arc::make_mut(&mut left).right.take();
    std::mem::swap(root, &mut left);
    Arc::make_mut(root).right = Some(left);
}

fn make_the_right_child_the_root<Value>(root: &mut Arc<Node<Value>>) {
    let node = Arc::make_mut(root);
    let Some(mut right) = node.right.take() else {
        return;
    };
    node.right = Arc::make_mut(&mut right).left.take();
    std::mem::swap(root, &mut right);
    Arc::make_mut(root).left = Some(right);
}

/// Gives the number of nodes on the way to the entry.
fn insert_below<Value>(place: &mut Option<Arc<Node<Value>>>, entry: Arc<(String, Value)>) -> usize {
    let Some(root) = place else {
        *place = Some(Arc::new(Node {
            priority: priority_of(&entry.0),
            entry,
            left: None,
            right: None,
        }));
        return 1;
    };
    let node = Arc::make_mut(root);
    let higher_than_this_node = |child: &Option<Arc<Node<Value>>>| {
        child
            .as_ref()
            .is_some_and(|child| child.priority > node.priority)
    };
    match entry.0.cmp(&node.entry.0) {
        std::cmp::Ordering::Less => {
            let mut left = node.left.take();
            let nodes = insert_below(&mut left, entry);
            let rotate = higher_than_this_node(&left);
            node.left = left;
            if rotate {
                make_the_left_child_the_root(root);
            }
            nodes + 1
        }
        std::cmp::Ordering::Greater => {
            let mut right = node.right.take();
            let nodes = insert_below(&mut right, entry);
            let rotate = higher_than_this_node(&right);
            node.right = right;
            if rotate {
                make_the_right_child_the_root(root);
            }
            nodes + 1
        }
        std::cmp::Ordering::Equal => {
            node.entry = entry;
            1
        }
    }
}

impl<Value> SharedSortedMap<Value> {
    /// Adds an entry or replaces the one with the same key. The result is the number of nodes that
    /// it read, and no more than those are copied.
    pub(crate) fn insert(&mut self, key: String, value: Value) -> usize {
        insert_below(&mut self.root, Arc::new((key, value)))
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Value> {
        let mut place = self.root.as_deref();
        while let Some(node) = place {
            place = match key.cmp(&node.entry.0) {
                std::cmp::Ordering::Less => node.left.as_deref(),
                std::cmp::Ordering::Greater => node.right.as_deref(),
                std::cmp::Ordering::Equal => return Some(&node.entry.1),
            };
        }
        None
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.root.is_none()
    }

    pub(crate) fn iter(&self) -> Entries<'_, Value> {
        Entries {
            last_key: "",
            unread_parents: Vec::new(),
            unread_below: self.root.as_deref(),
        }
    }
}

/// The entries of a map in the order of their keys.
pub(crate) struct Entries<'map, Value> {
    last_key: &'map str,
    /// The nodes whose left side is read, each after the ones that it stands below.
    unread_parents: Vec<&'map Node<Value>>,
    /// The nodes between the last entry and the last of the unread parents.
    unread_below: Option<&'map Node<Value>>,
}

impl<'map, Value> Iterator for Entries<'map, Value> {
    type Item = (&'map str, &'map Value);

    fn next(&mut self) -> Option<Self::Item> {
        while let Some(node) = self.unread_below {
            self.unread_parents.push(node);
            self.unread_below = node.left.as_deref();
        }
        let node = self.unread_parents.pop()?;
        self.unread_below = node.right.as_deref();
        self.last_key = &node.entry.0;
        Some((self.last_key, &node.entry.1))
    }

    /// Reads the rest of the entries without a list of the nodes above each of them.
    fn fold<Folded, Add>(self, start: Folded, mut add: Add) -> Folded
    where
        Add: FnMut(Folded, Self::Item) -> Folded,
    {
        let between_the_last_entry_and_the_parents = fold_below(self.unread_below, start, &mut add);
        self.unread_parents.into_iter().rev().fold(
            between_the_last_entry_and_the_parents,
            |folded, parent| {
                let folded = add(folded, (parent.entry.0.as_str(), &parent.entry.1));
                fold_below(parent.right.as_deref(), folded, &mut add)
            },
        )
    }
}

fn fold_below<'map, Value, Folded>(
    place: Option<&'map Node<Value>>,
    start: Folded,
    add: &mut impl FnMut(Folded, (&'map str, &'map Value)) -> Folded,
) -> Folded {
    let Some(node) = place else {
        return start;
    };
    let folded = fold_below(node.left.as_deref(), start, add);
    let folded = add(folded, (node.entry.0.as_str(), &node.entry.1));
    fold_below(node.right.as_deref(), folded, add)
}

impl<Value> Entries<'_, Value> {
    /// Skips the entries that come next and whose key has the same first characters as the last
    /// one. The result is the number of nodes that it read.
    pub(crate) fn skip_keys_with_the_same_first_characters(
        &mut self,
        character_count: usize,
    ) -> usize {
        let start = self
            .last_key
            .char_indices()
            .nth(character_count)
            .map_or(self.last_key, |(end, _)| &self.last_key[..end]);
        let mut nodes = 0;
        let mut is_skipped = |node: &Node<Value>| {
            nodes += 1;
            node.entry.0.starts_with(start)
        };
        while let Some(parent) = self.unread_parents.pop_if(|parent| is_skipped(parent)) {
            self.unread_below = parent.right.as_deref();
        }
        while let Some(node) = self.unread_below {
            self.unread_below = if is_skipped(node) {
                node.right.as_deref()
            } else {
                self.unread_parents.push(node);
                node.left.as_deref()
            };
        }
        nodes
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn key(number: usize) -> String {
        format!("step{number}")
    }

    #[test]
    fn a_map_gives_its_entries_in_the_order_of_their_keys_and_the_last_value_of_each() {
        let mut map = SharedSortedMap::default();
        let mut expected = BTreeMap::new();
        for number in [5, 3, 9, 3, 1, 12, 5, 0, 7, 10] {
            for (index, number) in [number, number * 7 % 13].into_iter().enumerate() {
                let value = number * 100 + index;
                map.insert(key(number), value);
                expected.insert(key(number), value);
            }
        }
        similar_asserts::assert_eq!(
            actual: map.iter().map(|(key, value)| (key.to_owned(), *value)).collect::<Vec<_>>(),
            expected: expected.clone().into_iter().collect::<Vec<_>>()
        );
        similar_asserts::assert_eq!(
            actual: (0..15).map(|number| map.get(&key(number)).copied()).collect::<Vec<_>>(),
            expected: (0..15)
                .map(|number| expected.get(&key(number)).copied())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_new_entry_in_a_copy_leaves_the_original_as_it_was() {
        let mut original = SharedSortedMap::default();
        for number in 0..50 {
            original.insert(key(number), number);
        }
        let mut copy = original.clone();
        for number in 25..75 {
            copy.insert(key(number), 1000);
        }
        similar_asserts::assert_eq!(actual: original.iter().count(), expected: 50);
        similar_asserts::assert_eq!(actual: original.iter().map(|(_, value)| value).sum::<usize>(), expected: 1225);
        similar_asserts::assert_eq!(actual: copy.iter().count(), expected: 75);
    }

    #[test]
    fn maps_with_the_same_entries_are_equal_in_whatever_order_they_were_added() {
        let mut ascending = SharedSortedMap::default();
        let mut descending = SharedSortedMap::default();
        for number in 0..40 {
            ascending.insert(key(number), number);
            descending.insert(key(39 - number), 39 - number);
        }
        similar_asserts::assert_eq!(actual: ascending == descending, expected: true);
        descending.insert(key(0), 1);
        similar_asserts::assert_eq!(actual: ascending == descending, expected: false);
    }

    #[test]
    fn the_entries_after_a_skip_are_those_whose_key_starts_with_other_characters() {
        let keys: Vec<String> = (0..300).map(key).chain(["a".into(), "z".into()]).collect();
        let mut map = SharedSortedMap::default();
        for key in &keys {
            map.insert(key.clone(), ());
        }
        let sorted: Vec<&str> = map.iter().map(|(key, ())| key).collect();
        for (last, key) in sorted.iter().enumerate() {
            for character_count in 0..=key.len() {
                let mut entries = map.iter();
                similar_asserts::assert_eq!(actual: entries.nth(last), expected: Some((*key, &())));
                entries.skip_keys_with_the_same_first_characters(character_count);
                similar_asserts::assert_eq!(
                    actual: entries.map(|(key, ())| key).collect::<Vec<_>>(),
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

    #[test]
    fn a_fold_reads_the_entries_that_one_after_the_other_would_give() {
        let mut map = SharedSortedMap::default();
        for number in 0..60 {
            map.insert(key(number), number);
        }
        for already_read in 0..=60 {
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

    #[test]
    fn a_skip_over_ten_thousand_entries_reads_few_nodes() {
        let mut map = SharedSortedMap::default();
        for number in 0..10_000 {
            map.insert(key(number), number);
        }
        map.insert("z".to_owned(), 0);
        let mut entries = map.iter();
        entries.next();
        let nodes = entries.skip_keys_with_the_same_first_characters("step".len());
        similar_asserts::assert_eq!(actual: entries.next(), expected: Some(("z", &0)));
        assert!(nodes < 50, "{nodes}");
    }

    #[test]
    fn an_entry_after_ten_thousand_others_reads_few_nodes() {
        let mut map = SharedSortedMap::default();
        let most_nodes_read = (0..10_000)
            .map(|number| {
                let copy = map.clone();
                let nodes = map.insert(key(number), number);
                drop(copy);
                nodes
            })
            .max()
            .unwrap();
        assert!(most_nodes_read < 50, "{most_nodes_read}");
    }
}
