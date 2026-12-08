mod first_slice_text_linting;
mod project_analysis;

pub use crate::first_slice_text_linting::{Coverage, Diagnostic, LintResult, lint_text};
pub use crate::project_analysis::{AnalysisReport, analyze, sort_diagnostics};
