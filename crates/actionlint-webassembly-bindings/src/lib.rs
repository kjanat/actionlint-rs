#[cfg(feature = "shellcheck")]
mod browser_language_server;
mod lint_result;
mod project_file_linting;

use tsify::{Ts, Tsify};
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsError, JsValue};

#[cfg(feature = "shellcheck")]
pub use crate::browser_language_server::{
    BrowserLanguageServer, BrowserLanguageServerError, RETRIEVE_REMOTE_DATA_METHOD,
};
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

#[cfg(feature = "shellcheck")]
#[wasm_bindgen(js_name = LanguageServer)]
pub struct WebAssemblyLanguageServer {
    server: BrowserLanguageServer,
}

#[cfg(feature = "shellcheck")]
#[wasm_bindgen(js_class = LanguageServer)]
impl WebAssemblyLanguageServer {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Result<WebAssemblyLanguageServer, JsError> {
        Ok(Self {
            server: BrowserLanguageServer::new()
                .map_err(|error| JsError::new(&error.to_string()))?,
        })
    }

    #[wasm_bindgen(js_name = handleMessage)]
    pub fn handle_message(
        &mut self,
        #[wasm_bindgen(js_name = jsonText)] json_text: &str,
    ) -> Result<Vec<String>, JsError> {
        self.server
            .handle_message(json_text)
            .map_err(|error| JsError::new(&error.to_string()))
    }

    #[wasm_bindgen(js_name = hasScheduledAnalysis)]
    pub fn has_scheduled_analysis(&self) -> bool {
        self.server.has_scheduled_analysis()
    }

    #[wasm_bindgen(js_name = runScheduledAnalysis)]
    pub fn run_scheduled_analysis(&mut self) -> Result<Vec<String>, JsError> {
        self.server
            .run_scheduled_analysis()
            .map_err(|error| JsError::new(&error.to_string()))
    }
}

fn error_with_help(error: &ProjectFileLintError) -> JsValue {
    let thrown = js_sys::Error::new(&error.to_string());
    let help = error.help().map_or(JsValue::NULL, JsValue::from);
    match js_sys::Reflect::set(&thrown, &JsValue::from("help"), &help) {
        Ok(_) => thrown.into(),
        Err(failure) => failure,
    }
}
