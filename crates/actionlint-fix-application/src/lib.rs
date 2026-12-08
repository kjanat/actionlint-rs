mod text_edit_application;
mod unified_diff;

use std::collections::BTreeMap;

use actionlint_diagnostic::{Diagnostic, Fix, FixApplicability, TextEdit};
use actionlint_source_text::SourceId;

pub use crate::text_edit_application::{TextEditFailure, apply_text_edits};
pub use crate::unified_diff::unified_diff;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FixSelection {
    SafeFixes,
    SafeFixesAndFixesThatNeedReview,
}

impl FixSelection {
    fn includes(self, applicability: FixApplicability) -> bool {
        match (self, applicability) {
            (_, FixApplicability::Safe) | (Self::SafeFixesAndFixesThatNeedReview, _) => true,
            (Self::SafeFixes, FixApplicability::NeedsReview) => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceEditability {
    Editable,
    NotEditable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SkippedFixReason {
    NeedsReview,
    EditsASourceThatIsNotEditable,
    OverlapsAnEarlierFix,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChosenFix<'report> {
    pub diagnostic: &'report Diagnostic,
    pub fix: &'report Fix,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkippedFix<'report> {
    pub diagnostic: &'report Diagnostic,
    pub fix: &'report Fix,
    pub reason: SkippedFixReason,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FixPlan<'report> {
    pub chosen: Vec<ChosenFix<'report>>,
    pub skipped: Vec<SkippedFix<'report>>,
    edits: BTreeMap<SourceId, Vec<TextEdit>>,
}

impl FixPlan<'_> {
    pub fn edited_sources(&self) -> impl Iterator<Item = (SourceId, &[TextEdit])> {
        self.edits
            .iter()
            .map(|(source, edits)| (*source, edits.as_slice()))
    }

    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }
}

fn overlaps(earlier: &TextEdit, later: &TextEdit) -> bool {
    let (left, right) = (earlier.location.span, later.location.span);
    earlier.location.source == later.location.source
        && (left.overlaps(right) || left.is_empty() && left == right)
}

pub fn plan_fixes<'report>(
    diagnostics: impl IntoIterator<Item = &'report Diagnostic>,
    selection: FixSelection,
    editability: impl Fn(SourceId) -> SourceEditability,
) -> FixPlan<'report> {
    let mut plan = FixPlan::default();
    for diagnostic in diagnostics {
        for fix in diagnostic.fixes() {
            let skip = |reason| SkippedFix {
                diagnostic,
                fix,
                reason,
            };
            if !selection.includes(fix.applicability()) {
                plan.skipped.push(skip(SkippedFixReason::NeedsReview));
                continue;
            }
            if fix
                .edits()
                .iter()
                .any(|edit| editability(edit.location.source) == SourceEditability::NotEditable)
            {
                plan.skipped
                    .push(skip(SkippedFixReason::EditsASourceThatIsNotEditable));
                continue;
            }
            let conflicts = fix.edits().iter().any(|edit| {
                plan.edits
                    .get(&edit.location.source)
                    .is_some_and(|accepted| accepted.iter().any(|earlier| overlaps(earlier, edit)))
            });
            if conflicts {
                plan.skipped
                    .push(skip(SkippedFixReason::OverlapsAnEarlierFix));
                continue;
            }
            for edit in fix.edits() {
                let edits = plan.edits.entry(edit.location.source).or_default();
                edits.push(edit.clone());
                edits.sort_by_key(|edit| edit.location.span);
            }
            plan.chosen.push(ChosenFix { diagnostic, fix });
        }
    }
    plan
}
