use actionlint_diagnostic::Severity;

use crate::ProjectAnalysis;

fn counted(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        format!("{count} {singular}")
    } else {
        format!("{count} {plural}")
    }
}

pub fn render_summary_line(projects: &[ProjectAnalysis<'_>]) -> String {
    let files: usize = projects
        .iter()
        .map(|checked| checked.project.documents().len())
        .sum();
    let count_of = |severity: Severity| {
        projects
            .iter()
            .flat_map(|checked| &checked.analysis.diagnostics)
            .filter(|diagnostic| diagnostic.severity() == severity)
            .count()
    };
    format!(
        "Checked {}: {}, {}, {} information\n",
        counted(files, "file", "files"),
        counted(count_of(Severity::Error), "error", "errors"),
        counted(count_of(Severity::Warning), "warning", "warnings"),
        count_of(Severity::Information),
    )
}
