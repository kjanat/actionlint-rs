use actionlint_diagnostic::{Blocking, Severity};

use crate::report_rendering::ProjectAnalysis;
use crate::report_rendering::findings_grouped_by_wording::findings_grouped_by_wording;
use crate::report_rendering::json_report::checked_file_count;
use crate::report_rendering::line_report::NON_BLOCKING_MARK;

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
                .flat_map(findings_grouped_by_wording)
                .filter(|group| {
                    group.first.blocking() == blocking && group.first.severity() == severity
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

pub fn render_check_summary(projects: &[ProjectAnalysis<'_>]) -> String {
    let files = checked_file_count(projects);
    let blocking = SeverityCounts::of(projects, Blocking::BlocksTheCheck);
    let non_blocking = SeverityCounts::of(projects, Blocking::ReportedWithoutBlocking);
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
