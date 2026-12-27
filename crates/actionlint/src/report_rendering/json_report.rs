use std::io;

use actionlint_diagnostics::IncompletenessNote;
use actionlint_diagnostics::serialized_findings::SerializedBlocking;
use actionlint_diagnostics::serialized_findings::SerializedColumnUnit;
use actionlint_diagnostics::serialized_findings::SerializedDiagnostic;
use actionlint_diagnostics::serialized_findings::SerializedIncompletenessNote;
use actionlint_diagnostics::source_text::ColumnUnit;
use actionlint_linter::defects::RuleDefect;
use actionlint_linter::report::Finding;
use actionlint_semantic::Project;
use serde::Serialize;
use serde::Serializer;

use crate::report_rendering::ProjectAnalysis;
use crate::report_rendering::located_text::REPORT_COLUMN_UNIT;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum JsonRuleDefect {
    UndeclaredCode {
        rule: String,
        code: String,
    },
    InvalidFix {
        rule: String,
        defect: String,
    },
    Panicked {
        rule: String,
        message: Option<String>,
    },
}

impl From<&RuleDefect> for JsonRuleDefect {
    fn from(defect: &RuleDefect) -> Self {
        match defect {
            RuleDefect::UndeclaredCode { rule, code } => Self::UndeclaredCode {
                rule: rule.to_string(),
                code: code.clone(),
            },
            RuleDefect::InvalidFix { rule, defect } => Self::InvalidFix {
                rule: rule.to_string(),
                defect: defect.to_string(),
            },
            RuleDefect::Panicked { rule, payload } => Self::Panicked {
                rule: rule.to_string(),
                message: payload.text().map(str::to_owned),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
pub struct JsonReport<Diagnostics = Vec<SerializedDiagnostic>> {
    pub column_unit: SerializedColumnUnit,
    pub complete: bool,
    pub reasons_for_incompleteness: Vec<SerializedIncompletenessNote>,
    pub diagnostics: Diagnostics,
    pub rule_defects: Vec<JsonRuleDefect>,
    pub checked_files: usize,
    pub hidden_remote_findings: usize,
}

pub(crate) fn checked_file_count(projects: &[ProjectAnalysis<'_>]) -> usize {
    projects
        .iter()
        .map(|checked| checked.project.documents().len())
        .sum()
}

fn json_incompleteness_note(
    project: &Project,
    note: IncompletenessNote<'_>,
    column_unit: ColumnUnit,
) -> SerializedIncompletenessNote {
    SerializedIncompletenessNote::new(note, column_unit, |source| project.source(source))
}

fn json_diagnostic(
    project: &Project,
    diagnostic: &Finding,
    column_unit: ColumnUnit,
) -> SerializedDiagnostic {
    let mut serialized =
        SerializedDiagnostic::new(diagnostic, column_unit, |source| project.source(source));
    if !diagnostic.can_fail_check() {
        serialized.blocking = SerializedBlocking::ReportOnly;
    }
    serialized
}

pub(crate) fn json_diagnostics(
    projects: &[ProjectAnalysis<'_>],
    column_unit: ColumnUnit,
) -> impl Iterator<Item = SerializedDiagnostic> {
    projects.iter().flat_map(move |checked| {
        checked
            .analysis
            .diagnostics
            .iter()
            .map(move |diagnostic| json_diagnostic(checked.project, diagnostic, column_unit))
    })
}

struct LazyDiagnostics<'report>(&'report [ProjectAnalysis<'report>]);

impl Serialize for LazyDiagnostics<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(json_diagnostics(self.0, REPORT_COLUMN_UNIT))
    }
}

pub fn json_report(
    projects: &[ProjectAnalysis<'_>],
    hidden_remote_findings: usize,
    column_unit: ColumnUnit,
) -> JsonReport {
    json_report_around(
        json_diagnostics(projects, column_unit).collect(),
        projects,
        hidden_remote_findings,
        column_unit,
    )
}

pub(crate) fn json_report_around<Diagnostics>(
    diagnostics: Diagnostics,
    projects: &[ProjectAnalysis<'_>],
    hidden_remote_findings: usize,
    column_unit: ColumnUnit,
) -> JsonReport<Diagnostics> {
    let reasons_for_incompleteness: Vec<SerializedIncompletenessNote> = projects
        .iter()
        .flat_map(|checked| {
            checked
                .analysis
                .completeness
                .notes()
                .into_iter()
                .map(|note| json_incompleteness_note(checked.project, note, column_unit))
        })
        .collect();
    JsonReport {
        column_unit: column_unit.into(),
        complete: reasons_for_incompleteness.is_empty(),
        reasons_for_incompleteness,
        diagnostics,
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
        checked_files: checked_file_count(projects),
        hidden_remote_findings,
    }
}

pub(crate) fn write_json_report(
    projects: &[ProjectAnalysis<'_>],
    hidden_remote_findings: usize,
    output: &mut dyn io::Write,
) -> io::Result<()> {
    let report = json_report_around(
        LazyDiagnostics(projects),
        projects,
        hidden_remote_findings,
        REPORT_COLUMN_UNIT,
    );
    serde_json::to_writer(&mut *output, &report)?;
    output.write_all(b"\n")
}
