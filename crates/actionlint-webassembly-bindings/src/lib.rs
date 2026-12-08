mod lint_result;
mod project_file_linting;

use tsify::{Ts, Tsify};
use wasm_bindgen::JsError;
use wasm_bindgen::prelude::wasm_bindgen;

pub use crate::lint_result::{
    ByteSpan, ColumnUnitName, DiagnosticSeverity, FixSafety, IncompletenessNote, LintDiagnostic,
    LintFix, LintResult, ProjectFile, RuleDefectReport, RuleUnavailabilityReason, SourceLocation,
    SourcePosition, TextReplacement,
};
pub use crate::project_file_linting::{ProjectFileLintError, lint_project_files};

#[wasm_bindgen(js_name = lintFiles)]
pub fn lint_files(
    files: Vec<Ts<ProjectFile>>,
    configuration: Option<Ts<ProjectFile>>,
) -> Result<Ts<LintResult>, JsError> {
    let files = files
        .iter()
        .map(Ts::to_rust)
        .collect::<Result<Vec<ProjectFile>, _>>()?;
    let configuration = configuration.as_ref().map(Ts::to_rust).transpose()?;
    let result = lint_project_files(&files, configuration.as_ref())?;
    Ok(result.into_ts()?)
}
