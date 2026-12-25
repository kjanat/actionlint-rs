use actionlint_diagnostic::{Blocking, Diagnostic, Severity};

use crate::report_rendering::ProjectAnalysis;
use crate::report_rendering::findings_grouped_by_wording::findings_grouped_by_wording;
use crate::report_rendering::json_report::checked_file_count;
use crate::report_rendering::line_report::NON_BLOCKING_MARK;
use crate::report_rendering::report_format::ReportFormat;

fn counted(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        format!("{count} {singular}")
    } else {
        format!("{count} {plural}")
    }
}

#[derive(Default)]
struct SeverityCounts {
    errors: usize,
    warnings: usize,
    information: usize,
}

impl SeverityCounts {
    fn add(&mut self, severity: Severity) {
        match severity {
            Severity::Error => self.errors += 1,
            Severity::Warning => self.warnings += 1,
            Severity::Information => self.information += 1,
        }
    }

    fn total(&self) -> usize {
        self.errors + self.warnings + self.information
    }

    fn text(&self) -> String {
        let errors_and_warnings = format!(
            "{}, {}",
            counted(self.errors, "error", "errors"),
            counted(self.warnings, "warning", "warnings"),
        );
        match self.information {
            0 => errors_and_warnings,
            information => format!("{errors_and_warnings}, {information} information"),
        }
    }
}

fn findings_a_report_prints<'report>(
    checked: &ProjectAnalysis<'report>,
    format: ReportFormat,
) -> Vec<&'report Diagnostic> {
    if format.prints_findings_with_the_same_wording_once() {
        findings_grouped_by_wording(checked)
            .iter()
            .map(|group| group.first)
            .collect()
    } else {
        checked.analysis.diagnostics.iter().collect()
    }
}

/// Counts the findings as a report in `format` on the same analyses prints them.
pub fn render_check_summary(projects: &[ProjectAnalysis<'_>], format: ReportFormat) -> String {
    let files = checked_file_count(projects);
    let mut blocking = SeverityCounts::default();
    let mut non_blocking = SeverityCounts::default();
    for finding in projects
        .iter()
        .flat_map(|checked| findings_a_report_prints(checked, format))
    {
        let counts = match finding.blocking() {
            Blocking::BlocksTheCheck => &mut blocking,
            Blocking::ReportedWithoutBlocking => &mut non_blocking,
        };
        counts.add(finding.severity());
    }
    let mut lines = vec![format!(
        "Checked {}: {}",
        counted(files, "file", "files"),
        blocking.text()
    )];
    if non_blocking.total() > 0 {
        lines.push(format!("{NON_BLOCKING_MARK}: {}", non_blocking.text()));
    }
    lines
        .into_iter()
        .map(|mut line| {
            line.push('\n');
            line
        })
        .collect()
}
