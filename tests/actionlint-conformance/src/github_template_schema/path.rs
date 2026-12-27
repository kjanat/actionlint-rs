use super::names::PropertyName;

const SEGMENT_SEPARATOR: char = '.';
const WILDCARD_SEGMENT: &str = "*";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaPathSegment {
    Key(PropertyName),
    Wildcard,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaPathError {
    EmptySegment { position: usize },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SchemaPath {
    segments: Vec<SchemaPathSegment>,
}

impl SchemaPath {
    pub fn parse(text: &str) -> Result<Self, SchemaPathError> {
        if text.is_empty() {
            return Ok(Self::default());
        }
        let mut segments = Vec::new();
        for (position, segment_text) in text.split(SEGMENT_SEPARATOR).enumerate() {
            if segment_text.is_empty() {
                return Err(SchemaPathError::EmptySegment { position });
            }
            segments.push(if segment_text == WILDCARD_SEGMENT {
                SchemaPathSegment::Wildcard
            } else {
                SchemaPathSegment::Key(PropertyName::new(segment_text))
            });
        }
        Ok(Self { segments })
    }

    pub fn segments(&self) -> &[SchemaPathSegment] {
        &self.segments
    }
}
