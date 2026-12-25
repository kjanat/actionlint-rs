use actionlint_diagnostic::{
    Blocking, Diagnostic, Fix, FixApplicability, IncompletenessNote, LifecyclePolicyEnforcement,
    LifecycleReport, Location, Severity,
};
use actionlint_project_model::Project;
use actionlint_rule_analysis::rule_defects::RuleDefect;
use actionlint_source_text::LineColumn;
use serde::Serialize;

use crate::report_rendering::ProjectAnalysis;
use crate::report_rendering::located_text::locate;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum JsonColumnUnit {
    UnicodeScalarValues,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum JsonBlocking {
    BlocksTheCheck,
    ReportedWithoutBlocking,
}

impl JsonBlocking {
    fn blocks_the_check(&self) -> bool {
        *self == Self::BlocksTheCheck
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JsonSeverity {
    Information,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct JsonByteSpan {
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct JsonPosition {
    pub line: u32,
    pub column: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JsonLocation {
    pub file: Option<String>,
    pub byte_span: JsonByteSpan,
    pub start: Option<JsonPosition>,
    pub end: Option<JsonPosition>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum JsonFixApplicability {
    Safe,
    NeedsReview,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JsonTextEdit {
    pub location: JsonLocation,
    pub replacement: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JsonFix {
    pub title: String,
    pub applicability: JsonFixApplicability,
    pub edits: Vec<JsonTextEdit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JsonDiagnostic {
    pub rule: String,
    pub code: String,
    pub severity: JsonSeverity,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    pub location: JsonLocation,
    pub reported_through: Vec<JsonLocation>,
    pub fixes: Vec<JsonFix>,
    #[serde(skip_serializing_if = "JsonBlocking::blocks_the_check")]
    pub blocking: JsonBlocking,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lifecycle: Option<Box<JsonLifecycle>>,
}

/// The keys follow the `lifecycle` object of a Go report.
///
/// - [`diagnostic.go`, lines 40 to 58][go-report]
///
/// [go-report]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/results/diagnostic.go#L40-L58
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JsonLifecycle {
    pub subject: String,
    pub name: String,
    pub event: String,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub announced_on: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effective_on: Option<String>,
    pub as_of: String,
    pub policies: Vec<JsonLifecyclePolicy>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JsonLifecyclePolicy {
    pub id: String,
    pub description: String,
    pub origin: String,
    pub severity: JsonSeverity,
    pub starts_on: String,
    pub enforced: bool,
}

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum JsonIncompletenessNote {
    Reason {
        reason: String,
        locations: Vec<JsonLocation>,
    },
    Unevaluated {
        rules: Vec<String>,
        reason: String,
        locations: Vec<JsonLocation>,
    },
}

pub(crate) fn json_incompleteness_note(
    project: &Project,
    note: IncompletenessNote<'_>,
) -> JsonIncompletenessNote {
    match note {
        IncompletenessNote::Reason { reason, locations } => JsonIncompletenessNote::Reason {
            reason: reason.to_owned(),
            locations: locations
                .iter()
                .map(|location| json_location(project, *location))
                .collect(),
        },
        IncompletenessNote::Unevaluated {
            rules,
            reason,
            locations,
        } => JsonIncompletenessNote::Unevaluated {
            rules: rules.iter().map(ToString::to_string).collect(),
            reason: reason.to_string(),
            locations: locations
                .iter()
                .map(|location| json_location(project, *location))
                .collect(),
        },
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JsonReport {
    pub column_unit: JsonColumnUnit,
    pub complete: bool,
    pub reasons_for_incompleteness: Vec<JsonIncompletenessNote>,
    pub diagnostics: Vec<JsonDiagnostic>,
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

fn json_position(position: LineColumn) -> JsonPosition {
    JsonPosition {
        line: position.one_based_line,
        column: position.one_based_column,
    }
}

pub(crate) fn json_location(project: &Project, location: Location) -> JsonLocation {
    let located = locate(project, location);
    JsonLocation {
        file: located.source.map(|source| source.name().to_owned()),
        byte_span: JsonByteSpan {
            start: location.span.start().to_u32(),
            end: location.span.end().to_u32(),
        },
        start: located.start.map(json_position),
        end: located.end.map(json_position),
    }
}

fn json_severity(severity: Severity) -> JsonSeverity {
    match severity {
        Severity::Information => JsonSeverity::Information,
        Severity::Warning => JsonSeverity::Warning,
        Severity::Error => JsonSeverity::Error,
    }
}

fn json_fix(project: &Project, fix: &Fix) -> JsonFix {
    JsonFix {
        title: fix.title().to_owned(),
        applicability: match fix.applicability() {
            FixApplicability::Safe => JsonFixApplicability::Safe,
            FixApplicability::NeedsReview => JsonFixApplicability::NeedsReview,
        },
        edits: fix
            .edits()
            .iter()
            .map(|edit| JsonTextEdit {
                location: json_location(project, edit.location),
                replacement: edit.replacement.clone(),
            })
            .collect(),
    }
}

pub(crate) fn json_lifecycle(lifecycle: &LifecycleReport) -> JsonLifecycle {
    JsonLifecycle {
        subject: lifecycle.subject.clone(),
        name: lifecycle.name.clone(),
        event: lifecycle.event.clone(),
        source: lifecycle.source.clone(),
        announced_on: lifecycle.announced_on.clone(),
        effective_on: lifecycle.effective_on.clone(),
        as_of: lifecycle.as_of.clone(),
        policies: lifecycle
            .policies
            .iter()
            .map(|policy| JsonLifecyclePolicy {
                id: policy.id.clone(),
                description: policy.description.clone(),
                origin: policy.origin.clone(),
                severity: json_severity(policy.severity),
                starts_on: policy.starts_on.clone(),
                enforced: policy.enforcement == LifecyclePolicyEnforcement::Required,
            })
            .collect(),
    }
}

pub(crate) fn json_diagnostic(project: &Project, diagnostic: &Diagnostic) -> JsonDiagnostic {
    JsonDiagnostic {
        rule: diagnostic.rule().to_string(),
        code: diagnostic.code().to_string(),
        severity: json_severity(diagnostic.severity()),
        message: diagnostic.message().to_owned(),
        help: diagnostic.help().map(str::to_owned),
        location: json_location(project, diagnostic.origin()),
        reported_through: diagnostic
            .reported_through()
            .iter()
            .map(|location| json_location(project, *location))
            .collect(),
        fixes: diagnostic
            .fixes()
            .iter()
            .map(|fix| json_fix(project, fix))
            .collect(),
        blocking: match diagnostic.blocking() {
            Blocking::BlocksTheCheck => JsonBlocking::BlocksTheCheck,
            Blocking::ReportedWithoutBlocking => JsonBlocking::ReportedWithoutBlocking,
        },
        lifecycle: diagnostic
            .lifecycle()
            .map(|lifecycle| Box::new(json_lifecycle(lifecycle))),
    }
}

pub(crate) fn json_rule_defect(defect: &RuleDefect) -> JsonRuleDefect {
    match defect {
        RuleDefect::UndeclaredCode { rule, code } => JsonRuleDefect::UndeclaredCode {
            rule: rule.to_string(),
            code: code.clone(),
        },
        RuleDefect::InvalidFix { rule, defect } => JsonRuleDefect::InvalidFix {
            rule: rule.to_string(),
            defect: defect.to_string(),
        },
        RuleDefect::Panicked { rule, payload } => JsonRuleDefect::Panicked {
            rule: rule.to_string(),
            message: payload.text().map(str::to_owned),
        },
    }
}

pub fn json_report(projects: &[ProjectAnalysis<'_>], hidden_remote_findings: usize) -> JsonReport {
    let reasons_for_incompleteness: Vec<JsonIncompletenessNote> = projects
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
        column_unit: JsonColumnUnit::UnicodeScalarValues,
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
            .flat_map(|checked| checked.analysis.rule_defects.iter().map(json_rule_defect))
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
