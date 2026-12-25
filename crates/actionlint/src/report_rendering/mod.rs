mod check_summary;
mod findings_grouped_by_wording;
mod github_annotations_report;
mod json_lines_report;
mod json_report;
mod line_report;
mod located_text;
mod pretty_report;
mod report_format;
mod sarif_report;

use actionlint_project_model::Project;
use actionlint_rule_analysis::analysis_report::AnalysisReport;

pub use crate::report_rendering::check_summary::render_check_summary;
pub use crate::report_rendering::json_report::{
    JsonBlocking, JsonByteSpan, JsonColumnUnit, JsonDiagnostic, JsonFix, JsonFixApplicability,
    JsonIncompletenessNote, JsonLifecycle, JsonLifecyclePolicy, JsonLocation, JsonPosition,
    JsonReport, JsonRuleDefect, JsonSeverity, JsonTextEdit, json_report, render_json_report,
};
pub use crate::report_rendering::located_text::REPORT_COLUMN_UNIT;
pub use crate::report_rendering::pretty_report::{
    TerminalColors, render_incompleteness_note_lines, render_pretty_report,
    render_rule_defect_lines,
};
pub use crate::report_rendering::report_format::{
    REPORT_FORMATS, ReportFormat, ReportOptions, UnknownReportFormat, render_report,
};

#[derive(Debug, Clone, Copy)]
pub struct ProjectAnalysis<'report> {
    pub project: &'report Project,
    pub analysis: &'report AnalysisReport,
}
