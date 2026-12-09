use std::fmt;
use std::str::FromStr;

use serde::Serialize;

use crate::ProjectAnalysis;
use crate::github_annotations_report::render_github_annotations_report;
use crate::json_report::{
    JsonColumnUnit, JsonDiagnostic, JsonIncompletenessNote, JsonRuleDefect, json_diagnostic,
    json_report, json_rule_defect,
};
use crate::line_report::{LineReportKind, render_line_report};
use crate::pretty_report::{TerminalColors, render_pretty_report};
use crate::sarif_report::render_sarif_report;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ReportFormat {
    Pretty,
    Text,
    OneLine,
    Gcc,
    Json,
    JsonLines,
    Sarif,
    GitHubAnnotations,
}

pub const REPORT_FORMATS: [ReportFormat; 8] = [
    ReportFormat::Pretty,
    ReportFormat::Text,
    ReportFormat::OneLine,
    ReportFormat::Gcc,
    ReportFormat::Json,
    ReportFormat::JsonLines,
    ReportFormat::Sarif,
    ReportFormat::GitHubAnnotations,
];

impl ReportFormat {
    pub fn name(self) -> &'static str {
        match self {
            Self::Pretty => "pretty",
            Self::Text => "text",
            Self::OneLine => "oneline",
            Self::Gcc => "gcc",
            Self::Json => "json",
            Self::JsonLines => "jsonl",
            Self::Sarif => "sarif",
            Self::GitHubAnnotations => "github",
        }
    }

    pub fn is_structured(self) -> bool {
        match self {
            Self::Json | Self::JsonLines | Self::Sarif => true,
            Self::Pretty | Self::Text | Self::OneLine | Self::Gcc | Self::GitHubAnnotations => {
                false
            }
        }
    }
}

impl fmt::Display for ReportFormat {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownReportFormat(pub String);

impl fmt::Display for UnknownReportFormat {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "unknown report format {:?}", self.0)
    }
}

impl UnknownReportFormat {
    pub fn help(&self) -> String {
        format!(
            "choose {}",
            REPORT_FORMATS
                .iter()
                .map(|format| format.name())
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

impl std::error::Error for UnknownReportFormat {}

impl FromStr for ReportFormat {
    type Err = UnknownReportFormat;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        REPORT_FORMATS
            .into_iter()
            .find(|format| format.name() == text)
            .ok_or_else(|| UnknownReportFormat(text.to_owned()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReportOptions<'tool> {
    pub colors: TerminalColors,
    pub tool_version: &'tool str,
    pub hidden_remote_findings: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum JsonLinesRecord {
    Diagnostic(JsonDiagnostic),
    Summary {
        column_unit: JsonColumnUnit,
        complete: bool,
        reasons_for_incompleteness: Vec<JsonIncompletenessNote>,
        rule_defects: Vec<JsonRuleDefect>,
        checked_files: usize,
        hidden_remote_findings: usize,
    },
}

fn render_json_lines_report(
    projects: &[ProjectAnalysis<'_>],
    hidden_remote_findings: usize,
) -> Result<String, serde_json::Error> {
    let report = json_report(projects, hidden_remote_findings);
    let mut text = String::new();
    let diagnostics = projects.iter().flat_map(|checked| {
        checked
            .analysis
            .diagnostics
            .iter()
            .map(|diagnostic| json_diagnostic(checked.project, diagnostic))
    });
    for diagnostic in diagnostics {
        text.push_str(&serde_json::to_string(&JsonLinesRecord::Diagnostic(
            diagnostic,
        ))?);
        text.push('\n');
    }
    let summary = JsonLinesRecord::Summary {
        column_unit: report.column_unit,
        complete: report.complete,
        reasons_for_incompleteness: report.reasons_for_incompleteness,
        rule_defects: projects
            .iter()
            .flat_map(|checked| checked.analysis.rule_defects.iter().map(json_rule_defect))
            .collect(),
        checked_files: report.checked_files,
        hidden_remote_findings: report.hidden_remote_findings,
    };
    text.push_str(&serde_json::to_string(&summary)?);
    text.push('\n');
    Ok(text)
}

pub fn render_report(
    format: ReportFormat,
    projects: &[ProjectAnalysis<'_>],
    options: ReportOptions<'_>,
) -> Result<String, serde_json::Error> {
    match format {
        ReportFormat::Pretty => Ok(render_pretty_report(projects, options.colors)),
        ReportFormat::Text => Ok(render_line_report(projects, LineReportKind::Text)),
        ReportFormat::OneLine => Ok(render_line_report(projects, LineReportKind::OneLine)),
        ReportFormat::Gcc => Ok(render_line_report(projects, LineReportKind::Gcc)),
        ReportFormat::Json => {
            crate::json_report::render_json_report(projects, options.hidden_remote_findings)
        }
        ReportFormat::JsonLines => {
            render_json_lines_report(projects, options.hidden_remote_findings)
        }
        ReportFormat::Sarif => render_sarif_report(projects, options.tool_version),
        ReportFormat::GitHubAnnotations => Ok(render_github_annotations_report(projects)),
    }
}
