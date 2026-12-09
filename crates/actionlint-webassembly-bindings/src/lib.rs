mod lint_result;
mod project_file_linting;

use tsify::{Ts, Tsify};
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsError, JsValue};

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
) -> Result<Ts<LintResult>, JsValue> {
    let files = files
        .iter()
        .map(Ts::to_rust)
        .collect::<Result<Vec<ProjectFile>, _>>()
        .map_err(JsError::from)?;
    let configuration = configuration
        .as_ref()
        .map(Ts::to_rust)
        .transpose()
        .map_err(JsError::from)?;
    let retrieved_remote_data = retrieved_remote_data
        .unwrap_or_default()
        .iter()
        .map(Ts::to_rust)
        .collect::<Result<Vec<RetrievedRemoteData>, _>>()
        .map_err(JsError::from)?;
    let result = lint_project_files(&files, configuration.as_ref(), &retrieved_remote_data)
        .map_err(|error| error_with_help(&error))?;
    Ok(result.into_ts().map_err(JsError::from)?)
}

fn error_with_help(error: &ProjectFileLintError) -> JsValue {
    let thrown = js_sys::Error::new(&error.to_string());
    let help = error.help().map_or(JsValue::NULL, JsValue::from);
    match js_sys::Reflect::set(&thrown, &JsValue::from("help"), &help) {
        Ok(_) => thrown.into(),
        Err(failure) => failure,
    }
}
