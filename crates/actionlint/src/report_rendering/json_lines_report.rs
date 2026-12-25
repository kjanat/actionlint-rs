use actionlint_diagnostic::serialized_findings::{
    SerializedColumnUnit, SerializedDiagnostic, SerializedIncompletenessNote,
};
use serde::Serialize;

use crate::report_rendering::ProjectAnalysis;
use crate::report_rendering::json_report::{JsonRuleDefect, json_diagnostic, json_report};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum JsonLinesRecord {
    Diagnostic(SerializedDiagnostic),
    Summary {
        column_unit: SerializedColumnUnit,
        complete: bool,
        reasons_for_incompleteness: Vec<SerializedIncompletenessNote>,
        rule_defects: Vec<JsonRuleDefect>,
        checked_files: usize,
        hidden_remote_findings: usize,
    },
}

pub(crate) fn render_json_lines_report(
    projects: &[ProjectAnalysis<'_>],
    hidden_remote_findings: usize,
) -> Result<String, serde_json::Error> {
    let report = json_report(projects, hidden_remote_findings);
    let mut text = String::new();
    let diagnostics = projects.iter().flat_map(|checked| {
        checked
            .analysis
            .diagnostics
            .iter()
            .map(|diagnostic| json_diagnostic(checked.project, diagnostic))
    });
    for diagnostic in diagnostics {
        text.push_str(&serde_json::to_string(&JsonLinesRecord::Diagnostic(
            diagnostic,
        ))?);
        text.push('\n');
    }
    let summary = JsonLinesRecord::Summary {
        column_unit: report.column_unit,
        complete: report.complete,
        reasons_for_incompleteness: report.reasons_for_incompleteness,
        rule_defects: projects
            .iter()
            .flat_map(|checked| {
                checked
                    .analysis
                    .rule_defects
                    .iter()
                    .map(JsonRuleDefect::from)
            })
            .collect(),
        checked_files: report.checked_files,
        hidden_remote_findings: report.hidden_remote_findings,
    };
    text.push_str(&serde_json::to_string(&summary)?);
    text.push('\n');
    Ok(text)
}
