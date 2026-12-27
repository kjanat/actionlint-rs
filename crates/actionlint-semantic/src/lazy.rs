use std::sync::OnceLock;

/// A reading of the other fields of its owner, made when something first asks for it.
#[derive(Debug, Clone)]
pub(crate) struct ReadWhenAsked<Reading> {
    reading: OnceLock<Reading>,
}

impl<Reading> Default for ReadWhenAsked<Reading> {
    fn default() -> Self {
        Self {
            reading: OnceLock::new(),
        }
    }
}

/// Owners with equal fields have equal readings, whether something asked for them or not.
impl<Reading> PartialEq for ReadWhenAsked<Reading> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<Reading> ReadWhenAsked<Reading> {
    pub(crate) fn get_or_read(&self, read: impl FnOnce() -> Reading) -> &Reading {
        self.reading.get_or_init(read)
    }

    #[cfg(test)]
    pub(crate) fn already_read(reading: Reading) -> Self {
        Self {
            reading: OnceLock::from(reading),
        }
    }

    #[cfg(test)]
    pub(crate) fn has_reading(&self) -> bool {
        self.reading.get().is_some()
    }
}
