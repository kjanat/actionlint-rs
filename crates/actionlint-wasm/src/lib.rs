mod document_snapshot;
#[cfg(test)]
mod document_snapshot_tests;
#[cfg(test)]
mod lint_project_files_tests;
mod lint_result;

use tsify::Ts;
use tsify::Tsify;
use wasm_bindgen::JsError;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

use actionlint::in_memory_check::CheckWithRemoteDataRetrievedByTheCaller;
use actionlint::in_memory_check::InMemoryCheckError;
use actionlint::in_memory_check::InMemoryFile;
use actionlint::in_memory_check::check_in_memory_files_with_remote_data_retrieved_by_the_caller;
use actionlint_lsp::CallerDrivenLanguageServer;
use actionlint_project_model::runner_inventory_and_support_lifecycle::CalendarDate;

pub use crate::document_snapshot::RenameEdits;
pub use crate::document_snapshot::RenamedSymbolName;
pub use crate::document_snapshot::WebAssemblyDocumentSnapshot;
pub use crate::lint_result::ByteSpan;
pub use crate::lint_result::ColumnUnitName;
pub use crate::lint_result::DiagnosticSeverity;
pub use crate::lint_result::FixSafety;
pub use crate::lint_result::IncompletenessNote;
pub use crate::lint_result::LintDiagnostic;
pub use crate::lint_result::LintFix;
pub use crate::lint_result::LintResult;
pub use crate::lint_result::ProjectFile;
pub use crate::lint_result::RemoteRequest;
pub use crate::lint_result::RetrievedCommitOfRevision;
pub use crate::lint_result::RetrievedRemoteData;
pub use crate::lint_result::RetrievedTextOfFile;
pub use crate::lint_result::RuleDefectReport;
pub use crate::lint_result::SourceLocation;
pub use crate::lint_result::SourcePosition;
pub use crate::lint_result::TextReplacement;
use crate::lint_result::incompleteness_note;
use crate::lint_result::lint_diagnostic;
use crate::lint_result::rule_defect_report;

const NOT_RETRIEVED_BY_THE_CALLER_OF_LINT_FILES: &str =
    "the caller of lintFiles has not retrieved it";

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

fn lint_project_files(
    files: &[ProjectFile],
    configuration: Option<&ProjectFile>,
    retrieved: &[RetrievedRemoteData],
    assessment_date: Option<CalendarDate>,
) -> Result<LintResult, InMemoryCheckError> {
    let files: Vec<InMemoryFile> = files.iter().map(in_memory_file).collect();
    let configuration = configuration.map(in_memory_file);
    check_in_memory_files_with_remote_data_retrieved_by_the_caller(
        &files,
        configuration.as_ref(),
        retrieved.iter().cloned().map(Into::into),
        NOT_RETRIEVED_BY_THE_CALLER_OF_LINT_FILES,
        assessment_date,
    )
    .map(lint_result)
}

fn in_memory_file(file: &ProjectFile) -> InMemoryFile {
    InMemoryFile {
        path: file.path.clone(),
        text: file.text.clone(),
    }
}

fn lint_result(
    CheckWithRemoteDataRetrievedByTheCaller {
        checked_projects,
        unanswered_remote_requests,
    }: CheckWithRemoteDataRetrievedByTheCaller,
) -> LintResult {
    let mut incompleteness: Vec<IncompletenessNote> = checked_projects
        .iter()
        .flat_map(|checked| {
            checked
                .analysis
                .completeness
                .notes()
                .into_iter()
                .map(|note| incompleteness_note(&checked.project, note))
                .collect::<Vec<_>>()
        })
        .collect();
    incompleteness.extend(
        checked_projects
            .iter()
            .flat_map(|project| &project.unavailable_plugins)
            .map(|plugin| IncompletenessNote::PluginNotAvailableHere {
                plugin: plugin.to_string(),
            }),
    );
    LintResult {
        column_unit: ColumnUnitName::Utf16CodeUnits,
        complete: incompleteness.is_empty(),
        incompleteness,
        diagnostics: checked_projects
            .iter()
            .flat_map(|project| {
                project
                    .analysis
                    .diagnostics
                    .iter()
                    .map(|diagnostic| lint_diagnostic(&project.project, diagnostic))
            })
            .collect(),
        rule_defects: checked_projects
            .iter()
            .flat_map(|project| project.analysis.rule_defects.iter().map(rule_defect_report))
            .collect(),
        unanswered_remote_requests: unanswered_remote_requests
            .into_iter()
            .map(Into::into)
            .collect(),
    }
}

#[wasm_bindgen(js_name = LanguageServer)]
pub struct WebAssemblyLanguageServer {
    server: CallerDrivenLanguageServer,
}

#[wasm_bindgen(js_class = LanguageServer)]
impl WebAssemblyLanguageServer {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Result<WebAssemblyLanguageServer, JsError> {
        Ok(Self {
            server: CallerDrivenLanguageServer::new()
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

/// A JavaScript `Date` gives its UTC year, its month from 0 and its day of the month, and an
/// invalid `Date` gives `NaN`, which reaches Rust as 0.
fn calendar_date_of_utc_fields(year: u32, month_from_zero: u32, day: u32) -> Option<CalendarDate> {
    let month = month_from_zero.checked_add(1)?;
    CalendarDate::parse(&format!("{year:04}-{month:02}-{day:02}"))
}

fn calendar_date_of(date: &js_sys::Date) -> Result<CalendarDate, JsError> {
    calendar_date_of_utc_fields(
        date.get_utc_full_year(),
        date.get_utc_month(),
        date.get_utc_date(),
    )
    .ok_or_else(|| JsError::new("the assessment date is an invalid Date"))
}

fn error_with_help(error: &InMemoryCheckError) -> JsValue {
    javascript_error(&error.to_string(), error.help())
}

pub(crate) fn javascript_error(message: &str, help: Option<&str>) -> JsValue {
    let thrown = js_sys::Error::new(message);
    let help = help.map_or(JsValue::NULL, JsValue::from);
    match js_sys::Reflect::set(&thrown, &JsValue::from("help"), &help) {
        Ok(_) => thrown.into(),
        Err(failure) => failure,
    }
}
