use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::str::FromStr;

use actionlint::report_rendering::{ReportFormat, ReportOptions, render_report};
use actionlint::{ProjectAnalysis, TerminalColors};
use fujo::{CliError, Output};

use crate::operational_failure::operational_failure;

const STANDARD_OUTPUT: &str = "-";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ReportDestination {
    StandardOutput,
    File(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReportTarget {
    pub format: ReportFormat,
    pub destination: ReportDestination,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportTargetSelection(pub Vec<ReportTarget>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidReportTarget {
    UnknownFormat(String),
    EmptyFileName(String),
}

impl fmt::Display for InvalidReportTarget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownFormat(text) => match text.parse::<ReportFormat>() {
                Err(error) => error.fmt(formatter),
                Ok(_) => write!(formatter, "invalid report target {text:?}"),
            },
            Self::EmptyFileName(target) => write!(
                formatter,
                "report target {target:?} names no file after \"=\"; write FORMAT=FILE or FORMAT=- for standard output"
            ),
        }
    }
}

fn parse_format(text: &str) -> Result<ReportFormat, InvalidReportTarget> {
    text.parse()
        .map_err(|_| InvalidReportTarget::UnknownFormat(text.to_owned()))
}

impl FromStr for ReportTargetSelection {
    type Err = InvalidReportTarget;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if let Some((format, file)) = text.split_once('=') {
            let format = parse_format(format)?;
            let destination = match file {
                "" => return Err(InvalidReportTarget::EmptyFileName(text.to_owned())),
                STANDARD_OUTPUT => ReportDestination::StandardOutput,
                path => ReportDestination::File(PathBuf::from(path)),
            };
            return Ok(Self(vec![ReportTarget {
                format,
                destination,
            }]));
        }
        text.split(',')
            .map(|format| {
                parse_format(format).map(|format| ReportTarget {
                    format,
                    destination: ReportDestination::StandardOutput,
                })
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExistingReportFiles {
    Refuse,
    Replace,
}

pub fn report_targets(selections: &[ReportTargetSelection]) -> Result<Vec<ReportTarget>, CliError> {
    let mut targets: Vec<ReportTarget> = Vec::new();
    for target in selections.iter().flat_map(|selection| &selection.0) {
        if targets.contains(target) {
            continue;
        }
        if let ReportDestination::File(path) = &target.destination
            && targets
                .iter()
                .any(|earlier| earlier.destination == target.destination)
        {
            return Err(CliError::new(
                "DUPLICATE_DESTINATION",
                format!(
                    "two reports target {}; choose a file for each",
                    path.display()
                ),
            )
            .exit_code(2));
        }
        targets.push(target.clone());
    }
    if targets.is_empty() {
        targets.push(ReportTarget {
            format: ReportFormat::Pretty,
            destination: ReportDestination::StandardOutput,
        });
    }
    let standard_output: Vec<&ReportTarget> = targets
        .iter()
        .filter(|target| target.destination == ReportDestination::StandardOutput)
        .collect();
    if standard_output.len() > 1
        && standard_output
            .iter()
            .any(|target| target.format.is_structured())
    {
        return Err(CliError::new(
            "MIXED_STANDARD_OUTPUT",
            "a json, jsonl or sarif report needs standard output to itself; write the other reports to files with -o FORMAT=FILE",
        )
        .exit_code(2));
    }
    Ok(targets)
}

pub fn ensure_report_files_may_be_written(
    targets: &[ReportTarget],
    existing: ExistingReportFiles,
) -> Result<(), CliError> {
    if existing == ExistingReportFiles::Replace {
        return Ok(());
    }
    for target in targets {
        if let ReportDestination::File(path) = &target.destination
            && path.exists()
        {
            return Err(CliError::new(
                "REPORT_EXISTS",
                format!(
                    "report {} already exists; choose another file or pass --force",
                    path.display()
                ),
            )
            .exit_code(2));
        }
    }
    Ok(())
}

pub fn write_reports(
    output: &Output,
    targets: &[ReportTarget],
    analyses: &[ProjectAnalysis<'_>],
    standard_output_colors: TerminalColors,
) -> Result<(), CliError> {
    for target in targets {
        let colors = match target.destination {
            ReportDestination::StandardOutput => standard_output_colors,
            ReportDestination::File(_) => TerminalColors::Disabled,
        };
        let report = render_report(
            target.format,
            analyses,
            ReportOptions {
                colors,
                tool_version: env!("CARGO_PKG_VERSION"),
            },
        )
        .map_err(|error| operational_failure("REPORT_FAILED", error))?;
        match &target.destination {
            ReportDestination::StandardOutput => output.raw_stdout(&report),
            ReportDestination::File(path) => fs::write(path, report).map_err(|error| {
                operational_failure(
                    "REPORT_WRITE_FAILED",
                    format!("{}: {error}", path.display()),
                )
            })?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stdout(format: ReportFormat) -> ReportTarget {
        ReportTarget {
            format,
            destination: ReportDestination::StandardOutput,
        }
    }

    fn file(format: ReportFormat, path: &str) -> ReportTarget {
        ReportTarget {
            format,
            destination: ReportDestination::File(PathBuf::from(path)),
        }
    }

    fn selection(text: &str) -> ReportTargetSelection {
        text.parse().unwrap()
    }

    #[test]
    fn targets_parse_bare_formats_comma_lists_and_files() {
        assert_eq!(selection("pretty").0, [stdout(ReportFormat::Pretty)]);
        assert_eq!(
            selection("pretty,github").0,
            [
                stdout(ReportFormat::Pretty),
                stdout(ReportFormat::GitHubAnnotations)
            ]
        );
        assert_eq!(
            selection("sarif=a,b.sarif").0,
            [file(ReportFormat::Sarif, "a,b.sarif")]
        );
        assert_eq!(selection("json=-").0, [stdout(ReportFormat::Json)]);
        assert_eq!(
            "xml".parse::<ReportTargetSelection>(),
            Err(InvalidReportTarget::UnknownFormat("xml".to_owned()))
        );
        assert_eq!(
            "json=".parse::<ReportTargetSelection>(),
            Err(InvalidReportTarget::EmptyFileName("json=".to_owned()))
        );
        assert_eq!(
            InvalidReportTarget::UnknownFormat("xml".to_owned()).to_string(),
            "unknown report format \"xml\"; choose pretty, text, oneline, gcc, json, jsonl, sarif, github"
        );
        assert_eq!(
            InvalidReportTarget::EmptyFileName("json=".to_owned()).to_string(),
            "report target \"json=\" names no file after \"=\"; write FORMAT=FILE or FORMAT=- for standard output"
        );
    }

    #[test]
    fn targets_default_to_pretty_and_reject_conflicts() {
        assert_eq!(report_targets(&[]).unwrap(), [stdout(ReportFormat::Pretty)]);
        assert_eq!(
            report_targets(&[selection("pretty"), selection("pretty,github")]).unwrap(),
            [
                stdout(ReportFormat::Pretty),
                stdout(ReportFormat::GitHubAnnotations)
            ]
        );
        assert_eq!(
            report_targets(&[selection("pretty"), selection("json")])
                .unwrap_err()
                .code,
            "MIXED_STANDARD_OUTPUT"
        );
        assert_eq!(
            report_targets(&[selection("json=a.json"), selection("sarif=a.json")])
                .unwrap_err()
                .code,
            "DUPLICATE_DESTINATION"
        );
        assert_eq!(
            report_targets(&[selection("pretty"), selection("sarif=a.sarif")]).unwrap(),
            [
                stdout(ReportFormat::Pretty),
                file(ReportFormat::Sarif, "a.sarif")
            ]
        );
    }

    #[test]
    fn existing_report_files_need_permission_to_be_replaced() {
        let existing = file(ReportFormat::Json, env!("CARGO_MANIFEST_PATH"));
        assert_eq!(
            ensure_report_files_may_be_written(
                std::slice::from_ref(&existing),
                ExistingReportFiles::Refuse
            )
            .unwrap_err()
            .code,
            "REPORT_EXISTS"
        );
        assert!(
            ensure_report_files_may_be_written(&[existing], ExistingReportFiles::Replace).is_ok()
        );
        assert!(
            ensure_report_files_may_be_written(
                &[stdout(ReportFormat::Json)],
                ExistingReportFiles::Refuse
            )
            .is_ok()
        );
    }
}
