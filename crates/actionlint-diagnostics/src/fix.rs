use std::error::Error;
use std::fmt;

use crate::Location;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
#[serde(rename_all = "kebab-case")]
pub enum FixApplicability {
    Safe,
    NeedsReview,
    /// A user must choose this alternative explicitly, even when batch edits include suggestions.
    RequiresChoice,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    pub location: Location,
    pub replacement: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidFix {
    NoEdits,
    OverlappingEdits { first: Location, second: Location },
}

impl fmt::Display for InvalidFix {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoEdits => formatter.write_str("a fix needs at least one edit"),
            Self::OverlappingEdits { first, second } => write!(
                formatter,
                "edits at bytes {}..{} and {}..{} of source {} overlap",
                first.span.start().to_u32(),
                first.span.end().to_u32(),
                second.span.start().to_u32(),
                second.span.end().to_u32(),
                first.source.index()
            ),
        }
    }
}

impl Error for InvalidFix {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    title: String,
    applicability: FixApplicability,
    edits: Vec<TextEdit>,
}

impl Fix {
    pub fn new(
        title: impl Into<String>,
        applicability: FixApplicability,
        mut edits: Vec<TextEdit>,
    ) -> Result<Self, InvalidFix> {
        if edits.is_empty() {
            return Err(InvalidFix::NoEdits);
        }
        edits.sort_by_key(|edit| edit.location);
        for pair in edits.windows(2) {
            let (first, second) = (pair[0].location, pair[1].location);
            let insertions_at_one_offset = first.span.is_empty() && first.span == second.span;
            if first.source == second.source
                && (first.span.overlaps(second.span) || insertions_at_one_offset)
            {
                return Err(InvalidFix::OverlappingEdits { first, second });
            }
        }
        Ok(Self {
            title: title.into(),
            applicability,
            edits,
        })
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn applicability(&self) -> FixApplicability {
        self.applicability
    }

    pub fn edits(&self) -> &[TextEdit] {
        &self.edits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::edit;
    use crate::test_support::location;

    #[test]
    fn a_fix_sorts_its_edits_and_exposes_its_parts() {
        let fix = Fix::new(
            "Rename",
            FixApplicability::Safe,
            vec![edit(1, 8, 9), edit(1, 0, 2), edit(0, 5, 6)],
        )
        .unwrap();
        similar_asserts::assert_eq!(actual: fix.title(), expected: "Rename");
        similar_asserts::assert_eq!(actual: fix.applicability(), expected: FixApplicability::Safe);
        similar_asserts::assert_eq!(actual: fix.edits(), expected: [edit(0, 5, 6), edit(1, 0, 2), edit(1, 8, 9)]);
    }

    #[test]
    fn a_fix_rejects_no_edits_and_overlapping_edits() {
        similar_asserts::assert_eq!(
            actual: Fix::new("Empty", FixApplicability::Safe, Vec::new()),
            expected: Err(InvalidFix::NoEdits)
        );
        similar_asserts::assert_eq!(
            actual: Fix::new(
                "Overlap",
                FixApplicability::Safe,
                vec![edit(1, 2, 6), edit(1, 5, 7)]
            ),
            expected: Err(InvalidFix::OverlappingEdits {
                first: location(1, 2, 6),
                second: location(1, 5, 7)
            })
        );
        assert!(
            Fix::new(
                "Two insertions at one offset",
                FixApplicability::Safe,
                vec![edit(1, 4, 4), edit(1, 4, 4)]
            )
            .is_err()
        );
    }

    #[test]
    fn a_fix_accepts_adjacent_edits_and_equal_spans_in_different_sources() {
        assert!(
            Fix::new(
                "Adjacent",
                FixApplicability::Safe,
                vec![edit(1, 2, 5), edit(1, 5, 7)]
            )
            .is_ok()
        );
        assert!(
            Fix::new(
                "Two files",
                FixApplicability::Safe,
                vec![edit(1, 2, 5), edit(2, 2, 5)]
            )
            .is_ok()
        );
    }

    #[test]
    fn invalid_fix_messages_name_cause() {
        similar_asserts::assert_eq!(
            actual: InvalidFix::NoEdits.to_string(),
            expected: "a fix needs at least one edit"
        );
        let overlap = InvalidFix::OverlappingEdits {
            first: location(3, 2, 6),
            second: location(3, 5, 7),
        };
        similar_asserts::assert_eq!(
            actual: overlap.to_string(),
            expected: "edits at bytes 2..6 and 5..7 of source 3 overlap"
        );
    }
}
