use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

/// What was read for each key, for everything that needs it again.
#[derive(Debug)]
pub struct ReadingsByKey<Key, Reading> {
    by_key: RefCell<HashMap<Key, Rc<Reading>>>,
}

impl<Key, Reading> Default for ReadingsByKey<Key, Reading> {
    fn default() -> Self {
        Self {
            by_key: RefCell::default(),
        }
    }
}

impl<Key: Eq + Hash, Reading> ReadingsByKey<Key, Reading> {
    /// `read` may ask for the reading of another key.
    pub fn get_or_read(&self, key: Key, read: impl FnOnce() -> Reading) -> Rc<Reading> {
        if let Some(known) = self.by_key.borrow().get(&key) {
            return Rc::clone(known);
        }
        let reading = Rc::new(read());
        self.by_key.borrow_mut().insert(key, Rc::clone(&reading));
        reading
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn each_key_is_read_once() {
        let readings = ReadingsByKey::default();
        let read_count = Cell::new(0);
        let length_of = |text: &'static str| {
            *readings.get_or_read(text, || {
                read_count.set(read_count.get() + 1);
                text.len()
            })
        };
        similar_asserts::assert_eq!(
            actual: ["steps", "id", "steps", "steps", "id"].map(length_of),
            expected: [5, 2, 5, 5, 2]
        );
        similar_asserts::assert_eq!(actual: read_count.get(), expected: 2);
    }

    #[test]
    fn a_reading_may_ask_for_the_reading_of_another_key() {
        let readings = ReadingsByKey::default();
        let outer = readings.get_or_read(1, || *readings.get_or_read(2, || 20) + 1);
        similar_asserts::assert_eq!(actual: *outer, expected: 21);
    }
}
