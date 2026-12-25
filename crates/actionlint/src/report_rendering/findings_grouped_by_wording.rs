use actionlint_diagnostic::Diagnostic;
use actionlint_project_model::Project;

use crate::report_rendering::ProjectAnalysis;
use crate::report_rendering::located_text::locate;

/// The findings of one rule code with the same words in the same file, which a report for a
/// person prints once.
pub(crate) struct FindingsWithTheSameWording<'report> {
    pub(crate) first: &'report Diagnostic,
    first_line: Option<u32>,
    other_lines: Vec<u32>,
}

impl FindingsWithTheSameWording<'_> {
    pub(crate) fn other_lines_suffix(&self) -> String {
        let label = match self.other_lines.len() {
            0 => return String::new(),
            1 => "line",
            _ => "lines",
        };
        let lines: Vec<String> = self.other_lines.iter().map(u32::to_string).collect();
        format!(" (also {label} {})", lines.join(", "))
    }
}

fn have_the_same_wording(one: &Diagnostic, other: &Diagnostic) -> bool {
    one.origin().source == other.origin().source
        && one.rule() == other.rule()
        && one.code() == other.code()
        && one.severity() == other.severity()
        && one.blocking() == other.blocking()
        && one.wording() == other.wording()
        && one.reported_through() == other.reported_through()
        && one.lifecycle() == other.lifecycle()
}

fn line_of(project: &Project, diagnostic: &Diagnostic) -> Option<u32> {
    locate(project, diagnostic.origin())
        .start
        .map(|start| start.one_based_line)
}

pub(crate) fn findings_grouped_by_wording<'report>(
    checked: &ProjectAnalysis<'report>,
) -> Vec<FindingsWithTheSameWording<'report>> {
    let mut groups: Vec<FindingsWithTheSameWording<'report>> = Vec::new();
    for diagnostic in &checked.analysis.diagnostics {
        let line = line_of(checked.project, diagnostic);
        let group = groups
            .iter_mut()
            .find(|group| have_the_same_wording(group.first, diagnostic));
        match (group, line) {
            (Some(group), Some(line)) => {
                if group.first_line != Some(line) && !group.other_lines.contains(&line) {
                    group.other_lines.push(line);
                }
            }
            (None, _) | (_, None) => groups.push(FindingsWithTheSameWording {
                first: diagnostic,
                first_line: line,
                other_lines: Vec::new(),
            }),
        }
    }
    groups
}
