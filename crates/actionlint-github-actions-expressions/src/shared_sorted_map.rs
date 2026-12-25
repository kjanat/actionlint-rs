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

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        let mut unread = Vec::new();
        let mut below = self.root.as_deref();
        std::iter::from_fn(move || {
            while let Some(node) = below {
                unread.push(node);
                below = node.left.as_deref();
            }
            let node: &Node<Value> = unread.pop()?;
            below = node.right.as_deref();
            Some((node.entry.0.as_str(), &node.entry.1))
        })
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
