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
pub use crate::report_rendering::json_report::JsonReport;
pub use crate::report_rendering::json_report::JsonRuleDefect;
pub use crate::report_rendering::json_report::json_report;
pub use crate::report_rendering::located_text::REPORT_COLUMN_UNIT;
pub use crate::report_rendering::pretty_report::TerminalColors;
pub use crate::report_rendering::pretty_report::render_incompleteness_note_lines;
pub use crate::report_rendering::pretty_report::render_pretty_report;
pub use crate::report_rendering::pretty_report::render_rule_defect_lines;
pub use crate::report_rendering::report_format::REPORT_FORMATS;
pub use crate::report_rendering::report_format::ReportFormat;
pub use crate::report_rendering::report_format::ReportOptions;
pub use crate::report_rendering::report_format::UnknownReportFormat;
pub use crate::report_rendering::report_format::render_report;
pub use crate::report_rendering::report_format::write_report;

#[derive(Debug, Clone, Copy)]
pub struct ProjectAnalysis<'report> {
    pub project: &'report Project,
    pub analysis: &'report AnalysisReport,
}
