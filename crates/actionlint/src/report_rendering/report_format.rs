use std::fmt;
use std::io;
use std::str::FromStr;

use crate::report_rendering::ProjectAnalysis;
use crate::report_rendering::github_annotations_report::write_github_annotations_report;
use crate::report_rendering::json_lines_report::write_json_lines_report;
use crate::report_rendering::json_report::write_json_report;
use crate::report_rendering::line_report::LineReportKind;
use crate::report_rendering::line_report::render_line_report;
use crate::report_rendering::pretty_report::TerminalColors;
use crate::report_rendering::pretty_report::write_pretty_report;
use crate::report_rendering::sarif_report::write_sarif_report;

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

    pub(crate) fn prints_findings_with_the_same_wording_once(self) -> bool {
        match self {
            Self::Pretty | Self::Text | Self::OneLine => true,
            Self::Gcc | Self::Json | Self::JsonLines | Self::Sarif | Self::GitHubAnnotations => {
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

/// Writes the findings of a pretty, json, jsonl, sarif or github report while it renders them.
///
/// A finding under a YAML node with many aliases names each alias, and a pretty report repeats the
/// source line of each finding, so the text of a report can be thousands of times larger than the
/// files it is about.
pub fn write_report(
    format: ReportFormat,
    projects: &[ProjectAnalysis<'_>],
    options: ReportOptions<'_>,
    output: &mut dyn io::Write,
) -> io::Result<()> {
    let mut write_text = |text: String| output.write_all(text.as_bytes());
    match format {
        ReportFormat::Pretty => write_pretty_report(projects, options.colors, output),
        ReportFormat::Text => write_text(render_line_report(projects, LineReportKind::Text)),
        ReportFormat::OneLine => write_text(render_line_report(projects, LineReportKind::OneLine)),
        ReportFormat::Gcc => write_text(render_line_report(projects, LineReportKind::Gcc)),
        ReportFormat::Json => write_json_report(projects, options.hidden_remote_findings, output),
        ReportFormat::JsonLines => {
            write_json_lines_report(projects, options.hidden_remote_findings, output)
        }
        ReportFormat::Sarif => write_sarif_report(projects, options.tool_version, output),
        ReportFormat::GitHubAnnotations => write_github_annotations_report(projects, output),
    }
}

pub fn render_report(
    format: ReportFormat,
    projects: &[ProjectAnalysis<'_>],
    options: ReportOptions<'_>,
) -> io::Result<String> {
    let mut report = Vec::new();
    write_report(format, projects, options, &mut report)?;
    String::from_utf8(report).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}
