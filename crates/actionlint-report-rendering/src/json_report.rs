use actionlint_diagnostic::{Diagnostic, Location, Severity};
use actionlint_project_model::Project;
use actionlint_rule_api::RuleDefect;
use actionlint_source_text::LineColumn;
use serde::Serialize;

use crate::ProjectAnalysis;
use crate::located_text::locate;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum JsonColumnUnit {
    UnicodeScalarValues,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JsonDiagnostic {
    pub rule: String,
    pub code: String,
    pub severity: JsonSeverity,
    pub message: String,
    pub location: JsonLocation,
    pub reported_through: Vec<JsonLocation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum JsonRuleDefect {
    UndeclaredCode { rule: String, code: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JsonReport {
    pub column_unit: JsonColumnUnit,
    pub complete: bool,
    pub reasons_for_incompleteness: Vec<String>,
    pub diagnostics: Vec<JsonDiagnostic>,
    pub rule_defects: Vec<JsonRuleDefect>,
}

fn json_position(position: LineColumn) -> JsonPosition {
    JsonPosition {
        line: position.one_based_line,
        column: position.one_based_column,
    }
}

fn json_location(project: &Project, location: Location) -> JsonLocation {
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

fn json_diagnostic(project: &Project, diagnostic: &Diagnostic) -> JsonDiagnostic {
    JsonDiagnostic {
        rule: diagnostic.rule().to_string(),
        code: diagnostic.code().to_string(),
        severity: json_severity(diagnostic.severity()),
        message: diagnostic.message().to_owned(),
        location: json_location(project, diagnostic.origin()),
        reported_through: diagnostic
            .reported_through()
            .iter()
            .map(|location| json_location(project, *location))
            .collect(),
    }
}

fn json_rule_defect(defect: &RuleDefect) -> JsonRuleDefect {
    match defect {
        RuleDefect::UndeclaredCode { rule, code } => JsonRuleDefect::UndeclaredCode {
            rule: rule.to_string(),
            code: (*code).to_owned(),
        },
    }
}

pub fn json_report(projects: &[ProjectAnalysis<'_>]) -> JsonReport {
    let reasons_for_incompleteness: Vec<String> = projects
        .iter()
        .flat_map(|checked| checked.analysis.completeness.reasons_for_incompleteness())
        .cloned()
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
    }
}

pub fn render_json_report(projects: &[ProjectAnalysis<'_>]) -> Result<String, serde_json::Error> {
    let mut text = serde_json::to_string(&json_report(projects))?;
    text.push('\n');
    Ok(text)
}
