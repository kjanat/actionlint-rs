use std::io;

use actionlint_diagnostics::serialized_findings::SerializedColumnUnit;
use actionlint_diagnostics::serialized_findings::SerializedDiagnostic;
use actionlint_diagnostics::serialized_findings::SerializedIncompletenessNote;
use serde::Serialize;

use crate::report_rendering::ProjectAnalysis;
use crate::report_rendering::json_report::JsonRuleDefect;
use crate::report_rendering::json_report::json_diagnostics;
use crate::report_rendering::json_report::json_report_around;
use crate::report_rendering::located_text::REPORT_COLUMN_UNIT;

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

pub(crate) fn write_json_lines_report(
    projects: &[ProjectAnalysis<'_>],
    hidden_remote_findings: usize,
    output: &mut dyn io::Write,
) -> io::Result<()> {
    for diagnostic in json_diagnostics(projects, REPORT_COLUMN_UNIT) {
        serde_json::to_writer(&mut *output, &JsonLinesRecord::Diagnostic(diagnostic))?;
        output.write_all(b"\n")?;
    }
    let report = json_report_around((), projects, hidden_remote_findings, REPORT_COLUMN_UNIT);
    let summary = JsonLinesRecord::Summary {
        column_unit: report.column_unit,
        complete: report.complete,
        reasons_for_incompleteness: report.reasons_for_incompleteness,
        rule_defects: report.rule_defects,
        checked_files: report.checked_files,
        hidden_remote_findings: report.hidden_remote_findings,
    };
    serde_json::to_writer(&mut *output, &summary)?;
    output.write_all(b"\n")
}
