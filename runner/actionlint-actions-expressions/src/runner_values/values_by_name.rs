use actionlint_diagnostics::source_text::ValuesByKey;

use crate::runner_values::ordinal_ignore_case_key;

/// Values by a name that the runner compares without case, such as the name of an input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValuesByName<Value> {
    by_key: ValuesByKey<String, Value>,
}

impl<Value> Default for ValuesByName<Value> {
    fn default() -> Self {
        Self {
            by_key: ValuesByKey::default(),
        }
    }
}

impl<Value> ValuesByName<Value> {
    pub fn add(&mut self, name: &str, value: Value) {
        self.by_key.add(ordinal_ignore_case_key(name), value);
    }

    pub fn all(&self, name: &str) -> &[Value] {
        self.by_key.all(&ordinal_ignore_case_key(name))
    }

    pub fn first(&self, name: &str) -> Option<&Value> {
        self.by_key.first(&ordinal_ignore_case_key(name))
    }

    pub fn holds(&self, name: &str) -> bool {
        self.by_key.holds(&ordinal_ignore_case_key(name))
    }
}

impl<'name, Value> FromIterator<(&'name str, Value)> for ValuesByName<Value> {
    fn from_iter<Entries: IntoIterator<Item = (&'name str, Value)>>(entries: Entries) -> Self {
        let mut values = Self::default();
        for (name, value) in entries {
            values.add(name, value);
        }
        values
    }
}

impl<'name> FromIterator<&'name str> for ValuesByName<()> {
    fn from_iter<Names: IntoIterator<Item = &'name str>>(names: Names) -> Self {
        names.into_iter().map(|name| (name, ())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_finds_its_values_in_whatever_case_it_is_written() {
        let values: ValuesByName<u32> = [("Token", 1), ("path", 2), ("TOKEN", 3)]
            .into_iter()
            .collect();
        similar_asserts::assert_eq!(
            actual: ["token", "Path", "tokens"].map(|name| (values.first(name), values.all(name), values.holds(name))),
            expected: [
                (Some(&1), &[1, 3][..], true),
                (Some(&2), &[2][..], true),
                (None, &[][..], false),
            ]
        );
    }
}
