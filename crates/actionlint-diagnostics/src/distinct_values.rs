use std::collections::HashSet;
use std::hash::Hash;

/// Values in the order in which they were first added, each of them once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DistinctValues<Value: Eq + Hash> {
    in_order: Vec<Value>,
    known: HashSet<Value>,
}

impl<Value: Eq + Hash> Default for DistinctValues<Value> {
    fn default() -> Self {
        Self {
            in_order: Vec::new(),
            known: HashSet::new(),
        }
    }
}

impl<Value: Clone + Eq + Hash> DistinctValues<Value> {
    /// Returns whether the value is new.
    pub fn add(&mut self, value: Value) -> bool {
        let is_new = self.known.insert(value.clone());
        if is_new {
            self.in_order.push(value);
        }
        is_new
    }

    pub fn retain(&mut self, mut keeps: impl FnMut(&Value) -> bool) {
        let known = &mut self.known;
        self.in_order.retain(|value| {
            let kept = keeps(value);
            if !kept {
                known.remove(value);
            }
            kept
        });
    }

    pub fn contains(&self, value: &Value) -> bool {
        self.known.contains(value)
    }

    pub fn as_slice(&self) -> &[Value] {
        &self.in_order
    }

    pub fn into_vec(self) -> Vec<Value> {
        self.in_order
    }
}

impl<Value: Clone + Eq + Hash> Extend<Value> for DistinctValues<Value> {
    fn extend<Values: IntoIterator<Item = Value>>(&mut self, values: Values) {
        for value in values {
            self.add(value);
        }
    }
}

impl<Value: Clone + Eq + Hash> FromIterator<Value> for DistinctValues<Value> {
    fn from_iter<Values: IntoIterator<Item = Value>>(values: Values) -> Self {
        let mut distinct = Self::default();
        distinct.extend(values);
        distinct
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::hash::Hasher;
    use std::rc::Rc;

    #[test]
    fn each_value_stands_once_at_the_place_where_it_was_first_added() {
        let mut values = DistinctValues::default();
        similar_asserts::assert_eq!(
            actual: ["b", "a", "b", "c", "a"].map(|value| values.add(value)),
            expected: [true, true, false, true, false]
        );
        similar_asserts::assert_eq!(actual: values.as_slice(), expected: ["b", "a", "c"]);
        values.retain(|value| *value != "a");
        similar_asserts::assert_eq!(actual: values.add("a"), expected: true);
        similar_asserts::assert_eq!(actual: values.into_vec(), expected: ["b", "c", "a"]);
    }

    #[derive(Debug, Clone)]
    struct CountedComparisons {
        number: usize,
        comparisons: Rc<Cell<usize>>,
    }

    impl PartialEq for CountedComparisons {
        fn eq(&self, other: &Self) -> bool {
            self.comparisons.set(self.comparisons.get() + 1);
            self.number == other.number
        }
    }

    impl Eq for CountedComparisons {}

    impl Hash for CountedComparisons {
        fn hash<H: Hasher>(&self, state: &mut H) {
            self.number.hash(state);
        }
    }

    #[test]
    fn a_new_value_is_compared_with_few_of_the_known_values() {
        const VALUE_COUNT: usize = 1000;
        let comparisons = Rc::new(Cell::new(0));
        let mut values = DistinctValues::default();
        for number in 0..VALUE_COUNT {
            values.add(CountedComparisons {
                number,
                comparisons: Rc::clone(&comparisons),
            });
        }
        assert!(
            comparisons.get() < 10 * VALUE_COUNT,
            "{} comparisons",
            comparisons.get()
        );
    }
}
