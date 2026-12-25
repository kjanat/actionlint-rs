use actionlint_diagnostic::serialized_findings::{
    SerializedColumnUnit, SerializedDiagnostic, SerializedIncompletenessNote,
};
use actionlint_diagnostic::{Diagnostic, IncompletenessNote};
use actionlint_project_model::Project;
use actionlint_rule_analysis::rule_defects::RuleDefect;
use serde::Serialize;

use crate::report_rendering::ProjectAnalysis;
use crate::report_rendering::located_text::REPORT_COLUMN_UNIT;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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
pub struct JsonReport {
    pub column_unit: SerializedColumnUnit,
    pub complete: bool,
    pub reasons_for_incompleteness: Vec<SerializedIncompletenessNote>,
    pub diagnostics: Vec<SerializedDiagnostic>,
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
) -> SerializedIncompletenessNote {
    SerializedIncompletenessNote::new(note, REPORT_COLUMN_UNIT, |source| project.source(source))
}

pub(crate) fn json_diagnostic(project: &Project, diagnostic: &Diagnostic) -> SerializedDiagnostic {
    SerializedDiagnostic::new(diagnostic, REPORT_COLUMN_UNIT, |source| {
        project.source(source)
    })
}

pub fn json_report(projects: &[ProjectAnalysis<'_>], hidden_remote_findings: usize) -> JsonReport {
    let reasons_for_incompleteness: Vec<SerializedIncompletenessNote> = projects
        .iter()
        .flat_map(|checked| {
            checked
                .analysis
                .completeness
                .notes()
                .into_iter()
                .map(|note| json_incompleteness_note(checked.project, note))
        })
        .collect();
    JsonReport {
        column_unit: REPORT_COLUMN_UNIT.into(),
        complete: reasons_for_incompleteness.is_empty(),
        reasons_for_incompleteness,
        diagnostics: projects
            .iter()
            .flat_map(|checked| {
                checked
                    .analysis
                    .diagnostics
                    .iter()
                    .map(|diagnostic| json_diagnostic(checked.project, diagnostic))
            })
            .collect(),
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

pub fn render_json_report(
    projects: &[ProjectAnalysis<'_>],
    hidden_remote_findings: usize,
) -> Result<String, serde_json::Error> {
    let mut text = serde_json::to_string(&json_report(projects, hidden_remote_findings))?;
    text.push('\n');
    Ok(text)
}
