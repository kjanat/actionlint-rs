use std::collections::HashMap;
use std::collections::HashSet;

use actionlint_diagnostics::DiagnosticCode;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::LifecycleReport;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_linter::report::Finding;
use actionlint_semantic::Project;

use crate::report_rendering::ProjectAnalysis;
use crate::report_rendering::located_text::locate;

/// The findings of one rule code with the same words in the same file, which a report for a
/// person prints once.
pub(crate) struct SameWordingFindings<'report> {
    pub(crate) first: &'report Finding,
    other_lines: Vec<u32>,
}

impl SameWordingFindings<'_> {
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

#[derive(PartialEq, Eq, Hash)]
struct WhatFindingsOfOneGroupShare<'report> {
    source: SourceId,
    rule: &'report RuleId,
    code: &'report DiagnosticCode,
    severity: Severity,
    can_fail_check: bool,
    wording: &'report DiagnosticWording,
    found_inside: &'report [Location],
    reported_through: &'report [Location],
    lifecycle: Option<&'report LifecycleReport>,
}

impl<'report> WhatFindingsOfOneGroupShare<'report> {
    fn of(diagnostic: &'report Finding) -> Self {
        Self {
            source: diagnostic.origin().source,
            rule: diagnostic.rule(),
            code: diagnostic.code(),
            severity: diagnostic.severity(),
            can_fail_check: diagnostic.can_fail_check(),
            wording: diagnostic.wording(),
            found_inside: diagnostic.found_inside(),
            reported_through: diagnostic.reported_through(),
            lifecycle: diagnostic.lifecycle(),
        }
    }
}

fn line_of(project: &Project, diagnostic: &Finding) -> Option<u32> {
    locate(project, diagnostic.origin())
        .start
        .map(|start| start.one_based_line)
}

pub(crate) fn group_findings_by_wording<'report>(
    checked: &ProjectAnalysis<'report>,
) -> Vec<SameWordingFindings<'report>> {
    let mut groups: Vec<SameWordingFindings<'report>> = Vec::new();
    let mut first_group_of: HashMap<WhatFindingsOfOneGroupShare<'report>, usize> =
        HashMap::with_capacity(checked.analysis.diagnostics.len());
    let mut lines_of_groups: HashSet<(usize, u32)> = HashSet::new();
    for diagnostic in &checked.analysis.diagnostics {
        let line = line_of(checked.project, diagnostic);
        let new_group = groups.len();
        let first_group = *first_group_of
            .entry(WhatFindingsOfOneGroupShare::of(diagnostic))
            .or_insert(new_group);
        let group = if line.is_some() {
            first_group
        } else {
            new_group
        };
        let is_a_new_line = line.is_some_and(|line| lines_of_groups.insert((group, line)));
        match groups.get_mut(group) {
            Some(group) => group.other_lines.extend(line.filter(|_| is_a_new_line)),
            None => groups.push(SameWordingFindings {
                first: diagnostic,
                other_lines: Vec::new(),
            }),
        }
    }
    groups
}
