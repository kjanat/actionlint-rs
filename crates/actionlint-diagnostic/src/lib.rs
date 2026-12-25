mod close_spelling;
mod completeness;
mod diagnostic;
mod distinct_values;
mod fix;
mod fix_planning;
mod identifiers;
mod lifecycle_report;
#[cfg(test)]
mod locations_and_edits_for_tests;
pub mod serialized_findings;
mod text_edit_application;

pub use crate::close_spelling::{
    CloseSpelling, MOST_EDITS_TO_A_CLOSE_SPELLING, NamesGroupedByStart, SpellingCandidates,
    SpellingDifference, closest_spelling_counting_every_edit, single_close_spelling,
    single_close_spelling_of_grouped_names,
};
pub use crate::completeness::{
    Completeness, IncompleteRuleAnalysis, IncompletenessNote, UnevaluatedPlace, UnevaluatedReason,
};
pub use crate::diagnostic::{
    Blocking, Diagnostic, DiagnosticWording, GithubRejection, Location, MergedDiagnostic,
    ReportedText, Severity,
};
pub use crate::distinct_values::DistinctValues;
pub use crate::fix::{Fix, FixApplicability, InvalidFix, TextEdit};
pub use crate::fix_planning::{
    ChosenFix, FixPlan, FixSelection, SkippedFix, SkippedFixReason, SourceEditability, plan_fixes,
};
pub use crate::identifiers::{DiagnosticCode, InvalidIdentifier, RuleId, RuleNamespace};
pub use crate::lifecycle_report::{
    LifecyclePolicyEnforcement, LifecyclePolicyReport, LifecycleReport,
};
pub use crate::text_edit_application::{TextEditFailure, apply_text_edits};
