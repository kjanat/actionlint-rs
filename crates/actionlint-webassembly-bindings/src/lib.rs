mod lint_result;
mod project_file_linting;

use tsify::{Ts, Tsify};
use wasm_bindgen::JsError;
use wasm_bindgen::prelude::wasm_bindgen;

pub use crate::lint_result::{
    ByteSpan, ColumnUnitName, DiagnosticSeverity, FixSafety, IncompletenessNote, LintDiagnostic,
    LintFix, LintResult, ProjectFile, RemoteRequest, RetrievedCommitOfRevision,
    RetrievedRemoteData, RetrievedTextOfFile, RuleDefectReport, RuleUnavailabilityReason,
    SourceLocation, SourcePosition, TextReplacement,
};
pub use crate::project_file_linting::{ProjectFileLintError, lint_project_files};

#[wasm_bindgen(js_name = lintFiles)]
pub fn lint_files(
    files: Vec<Ts<ProjectFile>>,
    configuration: Option<Ts<ProjectFile>>,
    #[wasm_bindgen(js_name = retrievedRemoteData)] retrieved_remote_data: Option<
        Vec<Ts<RetrievedRemoteData>>,
    >,
) -> Result<Ts<LintResult>, JsError> {
    let files = files
        .iter()
        .map(Ts::to_rust)
        .collect::<Result<Vec<ProjectFile>, _>>()?;
    let configuration = configuration.as_ref().map(Ts::to_rust).transpose()?;
    let retrieved_remote_data = retrieved_remote_data
        .unwrap_or_default()
        .iter()
        .map(Ts::to_rust)
        .collect::<Result<Vec<RetrievedRemoteData>, _>>()?;
    let result = lint_project_files(&files, configuration.as_ref(), &retrieved_remote_data)?;
    Ok(result.into_ts()?)
}
