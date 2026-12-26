use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;

/// The values of each key, in the order in which they were added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValuesByKey<Key: Eq + Hash, Value> {
    by_key: HashMap<Key, Vec<Value>>,
}

impl<Key: Eq + Hash, Value> Default for ValuesByKey<Key, Value> {
    fn default() -> Self {
        Self {
            by_key: HashMap::new(),
        }
    }
}

impl<Key: Eq + Hash, Value> ValuesByKey<Key, Value> {
    pub fn add(&mut self, key: Key, value: Value) {
        self.by_key.entry(key).or_default().push(value);
    }

    pub fn all<Wanted>(&self, key: &Wanted) -> &[Value]
    where
        Key: Borrow<Wanted>,
        Wanted: Eq + Hash + ?Sized,
    {
        self.by_key.get(key).map_or(&[], Vec::as_slice)
    }

    pub fn first<Wanted>(&self, key: &Wanted) -> Option<&Value>
    where
        Key: Borrow<Wanted>,
        Wanted: Eq + Hash + ?Sized,
    {
        self.all(key).first()
    }

    pub fn holds<Wanted>(&self, key: &Wanted) -> bool
    where
        Key: Borrow<Wanted>,
        Wanted: Eq + Hash + ?Sized,
    {
        self.by_key.contains_key(key)
    }

    pub fn keys(&self) -> impl Iterator<Item = &Key> {
        self.by_key.keys()
    }
}

impl<Key: Eq + Hash, Value> FromIterator<(Key, Value)> for ValuesByKey<Key, Value> {
    fn from_iter<Entries: IntoIterator<Item = (Key, Value)>>(entries: Entries) -> Self {
        let mut values = Self::default();
        for (key, value) in entries {
            values.add(key, value);
        }
        values
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::hash::Hasher;

    #[test]
    fn each_key_gives_its_own_values_in_the_order_in_which_they_were_added() {
        let values: ValuesByKey<String, u32> = [("b", 1), ("a", 2), ("b", 3)]
            .map(|(key, value)| (key.to_owned(), value))
            .into_iter()
            .collect();
        similar_asserts::assert_eq!(
            actual: ["a", "b", "c"].map(|key| (values.first(key), values.all(key), values.holds(key))),
            expected: [
                (Some(&2), &[2][..], true),
                (Some(&1), &[1, 3][..], true),
                (None, &[][..], false),
            ]
        );
    }

    struct CountedKey<'count> {
        number: usize,
        comparisons: &'count Cell<usize>,
    }

    impl PartialEq for CountedKey<'_> {
        fn eq(&self, other: &Self) -> bool {
            self.comparisons.set(self.comparisons.get() + 1);
            self.number == other.number
        }
    }

    impl Eq for CountedKey<'_> {}

    impl Hash for CountedKey<'_> {
        fn hash<H: Hasher>(&self, state: &mut H) {
            self.number.hash(state);
        }
    }

    #[test]
    fn a_key_is_compared_with_few_of_the_known_keys() {
        const KEY_COUNT: usize = 1000;
        let comparisons = Cell::new(0);
        let key = |number| CountedKey {
            number,
            comparisons: &comparisons,
        };
        let values: ValuesByKey<CountedKey<'_>, usize> =
            (0..KEY_COUNT).map(|number| (key(number), number)).collect();
        let found = (0..2 * KEY_COUNT)
            .filter(|number| values.holds(&key(*number)))
            .count();
        similar_asserts::assert_eq!(actual: found, expected: KEY_COUNT);
        assert!(
            comparisons.get() < 10 * KEY_COUNT,
            "{} comparisons",
            comparisons.get()
        );
    }
}
