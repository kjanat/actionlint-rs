use actionlint_diagnostic::{Blocking, Severity};

use crate::ProjectAnalysis;
use crate::line_report::NON_BLOCKING_MARK;

fn counted(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        format!("{count} {singular}")
    } else {
        format!("{count} {plural}")
    }
}

struct SeverityCounts {
    errors: usize,
    warnings: usize,
    information: usize,
}

impl SeverityCounts {
    fn of(projects: &[ProjectAnalysis<'_>], blocking: Blocking) -> Self {
        let count_of = |severity: Severity| {
            projects
                .iter()
                .flat_map(|checked| &checked.analysis.diagnostics)
                .filter(|diagnostic| {
                    diagnostic.blocking() == blocking && diagnostic.severity() == severity
                })
                .count()
        };
        Self {
            errors: count_of(Severity::Error),
            warnings: count_of(Severity::Warning),
            information: count_of(Severity::Information),
        }
    }

    fn total(&self) -> usize {
        self.errors + self.warnings + self.information
    }

    fn text(&self) -> String {
        format!(
            "{}, {}, {} information",
            counted(self.errors, "error", "errors"),
            counted(self.warnings, "warning", "warnings"),
            self.information,
        )
    }
}

pub fn render_summary_line(
    projects: &[ProjectAnalysis<'_>],
    hidden_remote_findings: usize,
) -> String {
    let files: usize = projects
        .iter()
        .map(|checked| checked.project.documents().len())
        .sum();
    let blocking = SeverityCounts::of(projects, Blocking::BlocksTheCheck);
    let non_blocking = SeverityCounts::of(projects, Blocking::ReportedWithoutBlocking);
    let mut line = format!(
        "Checked {}: {}",
        counted(files, "file", "files"),
        blocking.text()
    );
    if non_blocking.total() > 0 {
        line.push_str(&format!("; {NON_BLOCKING_MARK}: {}", non_blocking.text()));
    }
    if hidden_remote_findings > 0 {
        line.push_str(&format!(
            "; {} in remote files hidden; show them with --remote-findings all",
            counted(hidden_remote_findings, "finding", "findings")
        ));
    }
    line.push('\n');
    line
}
