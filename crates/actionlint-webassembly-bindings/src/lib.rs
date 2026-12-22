mod browser_language_server;
mod lint_result;
mod project_file_linting;

use tsify::{Ts, Tsify};
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsError, JsValue};

use actionlint::CalendarDate;

pub use crate::browser_language_server::{
    BrowserLanguageServer, BrowserLanguageServerError, RETRIEVE_REMOTE_DATA_METHOD,
};
pub use crate::lint_result::{
    ByteSpan, ColumnUnitName, DiagnosticSeverity, FixSafety, IncompletenessNote, LintDiagnostic,
    LintFix, LintResult, ProjectFile, RemoteRequest, RetrievedCommitOfRevision,
    RetrievedRemoteData, RetrievedTextOfFile, RuleDefectReport, SourceLocation, SourcePosition,
    TextReplacement,
};
pub use crate::project_file_linting::{
    ProjectFileLintError, calendar_date_of_utc_fields, lint_project_files,
};

#[wasm_bindgen(js_name = lintFiles)]
pub fn lint_files(
    files: Vec<Ts<ProjectFile>>,
    configuration: Option<Ts<ProjectFile>>,
    #[wasm_bindgen(js_name = retrievedRemoteData)] retrieved_remote_data: Option<
        Vec<Ts<RetrievedRemoteData>>,
    >,
    #[wasm_bindgen(js_name = assessmentDate)] assessment_date: Option<js_sys::Date>,
) -> Result<Ts<LintResult>, JsValue> {
    let assessment_date = assessment_date.as_ref().map(calendar_date_of).transpose()?;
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
    let result = lint_project_files(
        &files,
        configuration.as_ref(),
        &retrieved_remote_data,
        assessment_date,
    )
    .map_err(|error| error_with_help(&error))?;
    Ok(result.into_ts().map_err(JsError::from)?)
}

#[wasm_bindgen(js_name = LanguageServer)]
pub struct WebAssemblyLanguageServer {
    server: BrowserLanguageServer,
}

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
    pub fn run_scheduled_analysis(
        &mut self,
        #[wasm_bindgen(js_name = assessmentDate)] assessment_date: Option<js_sys::Date>,
    ) -> Result<Vec<String>, JsError> {
        let assessment_date = assessment_date.as_ref().map(calendar_date_of).transpose()?;
        self.server
            .run_scheduled_analysis(assessment_date)
            .map_err(|error| JsError::new(&error.to_string()))
    }
}

fn calendar_date_of(date: &js_sys::Date) -> Result<CalendarDate, JsError> {
    calendar_date_of_utc_fields(
        date.get_utc_full_year(),
        date.get_utc_month(),
        date.get_utc_date(),
    )
    .ok_or_else(|| JsError::new("the assessment date is an invalid Date"))
}

fn error_with_help(error: &ProjectFileLintError) -> JsValue {
    let thrown = js_sys::Error::new(&error.to_string());
    let help = error.help().map_or(JsValue::NULL, JsValue::from);
    match js_sys::Reflect::set(&thrown, &JsValue::from("help"), &help) {
        Ok(_) => thrown.into(),
        Err(failure) => failure,
    }
}
