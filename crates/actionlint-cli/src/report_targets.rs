use std::fmt;
use std::fs::File;
use std::io::BufWriter;
use std::io::Write;
use std::io::{self};
use std::path::PathBuf;
use std::str::FromStr;

use actionlint::report_rendering::ProjectAnalysis;
use actionlint::report_rendering::ReportFormat;
use actionlint::report_rendering::ReportOptions;
use actionlint::report_rendering::TerminalColors;
use actionlint::report_rendering::render_check_summary;
use actionlint::report_rendering::render_incompleteness_note_lines;
use actionlint::report_rendering::render_rule_defect_lines;
use actionlint::report_rendering::write_report;
use fujo::CliError;
use fujo::Output;

use crate::operational_failure::operational_failure;
use crate::operational_failure::with_help;
use crate::terminal_output::ReportDetail;
use crate::terminal_output::hidden_remote_findings_lines;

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
            Self::EmptyFileName(target) => {
                write!(
                    formatter,
                    "report target {target:?} names no file after \"=\""
                )
            }
        }
    }
}

impl InvalidReportTarget {
    pub fn help(&self) -> Option<String> {
        match self {
            Self::UnknownFormat(text) => {
                text.parse::<ReportFormat>().err().map(|error| error.help())
            }
            Self::EmptyFileName(_) => {
                Some("write FORMAT=FILE or FORMAT=- for standard output".to_owned())
            }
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

pub fn report_targets(selections: &[String]) -> Result<Vec<ReportTarget>, CliError> {
    let selections = selections
        .iter()
        .map(|text| {
            text.parse::<ReportTargetSelection>().map_err(|error| {
                with_help(
                    CliError::new(
                        "INVALID_VALUE",
                        format!("--output {text:?} is invalid: {error}"),
                    )
                    .exit_code(2),
                    error.help().as_deref(),
                )
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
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
                format!("two reports target {}", path.display()),
            )
            .exit_code(2)
            .suggest("choose a file for each"));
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
            "a json, jsonl or sarif report needs standard output to itself",
        )
        .exit_code(2)
        .suggest("write the other reports to files with -o FORMAT=FILE"));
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
                format!("report {} already exists", path.display()),
            )
            .exit_code(2)
            .suggest("choose another file or pass --force"));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
pub struct ReportedAnalyses<'report> {
    pub everything: &'report [ProjectAnalysis<'report>],
    pub shown_to_a_person: &'report [ProjectAnalysis<'report>],
}

impl<'report> ReportedAnalyses<'report> {
    fn in_format(self, format: ReportFormat) -> &'report [ProjectAnalysis<'report>] {
        if format.is_structured() {
            self.everything
        } else {
            self.shown_to_a_person
        }
    }
}

/// The summary counts the findings of the first report on standard output, or of the first
/// report file when standard output gets none.
fn report_format_whose_findings_the_summary_counts(targets: &[ReportTarget]) -> ReportFormat {
    targets
        .iter()
        .find(|target| target.destination == ReportDestination::StandardOutput)
        .or(targets.first())
        .map_or(ReportFormat::Pretty, |target| target.format)
}

fn check_summary_of_the_counted_report(
    targets: &[ReportTarget],
    analyses: ReportedAnalyses<'_>,
) -> String {
    let format = report_format_whose_findings_the_summary_counts(targets);
    render_check_summary(analyses.in_format(format), format)
}

fn write_report_of_target(
    target: &ReportTarget,
    analyses: ReportedAnalyses<'_>,
    standard_output_colors: TerminalColors,
    hidden_remote_findings: usize,
    destination: impl Write,
) -> io::Result<()> {
    let colors = match target.destination {
        ReportDestination::StandardOutput => standard_output_colors,
        ReportDestination::File(_) => TerminalColors::Disabled,
    };
    let mut destination = BufWriter::new(destination);
    write_report(
        target.format,
        analyses.in_format(target.format),
        ReportOptions {
            colors,
            tool_version: env!("CARGO_PKG_VERSION"),
            hidden_remote_findings,
        },
        &mut destination,
    )?;
    destination.flush()
}

fn states_rule_defects_and_incompleteness_notes(format: ReportFormat) -> bool {
    match format {
        ReportFormat::Json | ReportFormat::JsonLines | ReportFormat::Sarif => true,
        ReportFormat::Pretty
        | ReportFormat::Text
        | ReportFormat::OneLine
        | ReportFormat::Gcc
        | ReportFormat::GitHubAnnotations => false,
    }
}

pub fn rule_defects_and_notes_for_standard_error(
    targets: &[ReportTarget],
    analyses: &[ProjectAnalysis<'_>],
) -> String {
    let stated_on_standard_output = targets.iter().any(|target| {
        target.destination == ReportDestination::StandardOutput
            && states_rule_defects_and_incompleteness_notes(target.format)
    });
    if stated_on_standard_output {
        return String::new();
    }
    let mut text = render_rule_defect_lines(analyses, TerminalColors::Disabled);
    text.push_str(&render_incompleteness_note_lines(
        analyses,
        TerminalColors::Disabled,
    ));
    text
}

/// Standard output takes the reports directly, since `Output` keeps a copy of all text it writes.
///
/// A closed standard output stops only the report on it. The other reports and the lines on
/// standard error follow, and the failure ends the command.
pub fn write_reports_and_check_summary(
    output: &Output,
    targets: &[ReportTarget],
    analyses: ReportedAnalyses<'_>,
    standard_output_colors: TerminalColors,
    hidden_remote_findings: usize,
    detail: ReportDetail,
) -> Result<(), CliError> {
    let mut written_to_standard_output = Ok(());
    for target in targets {
        let write_to = |destination: &mut dyn Write| {
            write_report_of_target(
                target,
                analyses,
                standard_output_colors,
                hidden_remote_findings,
                destination,
            )
        };
        match &target.destination {
            ReportDestination::StandardOutput => {
                written_to_standard_output =
                    written_to_standard_output.and_then(|()| write_to(&mut io::stdout().lock()));
            }
            ReportDestination::File(path) => File::create(path)
                .and_then(|mut file| write_to(&mut file))
                .map_err(|error| {
                    operational_failure(
                        "REPORT_WRITE_FAILED",
                        format!("{}: {error}", path.display()),
                    )
                })?,
        }
    }
    output.raw_stderr(&rule_defects_and_notes_for_standard_error(
        targets,
        analyses.shown_to_a_person,
    ));
    output.raw_stderr(&check_summary_of_the_counted_report(targets, analyses));
    output.raw_stderr(&hidden_remote_findings_lines(
        hidden_remote_findings,
        detail,
    ));
    Ok(written_to_standard_output?)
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
        similar_asserts::assert_eq!(actual: selection("pretty").0, expected: [stdout(ReportFormat::Pretty)]);
        similar_asserts::assert_eq!(
            actual: selection("pretty,github").0,
            expected: [
                stdout(ReportFormat::Pretty),
                stdout(ReportFormat::GitHubAnnotations)
            ]
        );
        similar_asserts::assert_eq!(
            actual: selection("sarif=a,b.sarif").0,
            expected: [file(ReportFormat::Sarif, "a,b.sarif")]
        );
        similar_asserts::assert_eq!(actual: selection("json=-").0, expected: [stdout(ReportFormat::Json)]);
        similar_asserts::assert_eq!(
            actual: "xml".parse::<ReportTargetSelection>(),
            expected: Err(InvalidReportTarget::UnknownFormat("xml".to_owned()))
        );
        similar_asserts::assert_eq!(
            actual: "json=".parse::<ReportTargetSelection>(),
            expected: Err(InvalidReportTarget::EmptyFileName("json=".to_owned()))
        );
        similar_asserts::assert_eq!(
            actual: InvalidReportTarget::UnknownFormat("xml".to_owned()).to_string(),
            expected: "unknown report format \"xml\""
        );
        similar_asserts::assert_eq!(
            actual: InvalidReportTarget::UnknownFormat("xml".to_owned()).help(),
            expected: Some("choose pretty, text, oneline, gcc, json, jsonl, sarif, github".to_owned())
        );
        similar_asserts::assert_eq!(
            actual: InvalidReportTarget::EmptyFileName("json=".to_owned()).to_string(),
            expected: "report target \"json=\" names no file after \"=\""
        );
        similar_asserts::assert_eq!(
            actual: InvalidReportTarget::EmptyFileName("json=".to_owned()).help(),
            expected: Some("write FORMAT=FILE or FORMAT=- for standard output".to_owned())
        );
    }

    fn texts(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|text| (*text).to_owned()).collect()
    }

    fn failure(texts: &[String]) -> (String, String, Option<String>) {
        let error = report_targets(texts).unwrap_err();
        (error.code, error.message, error.suggest)
    }

    #[test]
    fn targets_default_to_pretty_and_reject_conflicts() {
        similar_asserts::assert_eq!(actual: report_targets(&[]).unwrap(), expected: [stdout(ReportFormat::Pretty)]);
        similar_asserts::assert_eq!(
            actual: report_targets(&texts(&["pretty", "pretty,github"])).unwrap(),
            expected: [
                stdout(ReportFormat::Pretty),
                stdout(ReportFormat::GitHubAnnotations)
            ]
        );
        similar_asserts::assert_eq!(
            actual: failure(&texts(&["pretty", "json"])),
            expected: (
                "MIXED_STANDARD_OUTPUT".to_owned(),
                "a json, jsonl or sarif report needs standard output to itself".to_owned(),
                Some("write the other reports to files with -o FORMAT=FILE".to_owned())
            )
        );
        similar_asserts::assert_eq!(
            actual: failure(&texts(&["json=a.json", "sarif=a.json"])),
            expected: (
                "DUPLICATE_DESTINATION".to_owned(),
                "two reports target a.json".to_owned(),
                Some("choose a file for each".to_owned())
            )
        );
        similar_asserts::assert_eq!(
            actual: failure(&texts(&["json="])),
            expected: (
                "INVALID_VALUE".to_owned(),
                "--output \"json=\" is invalid: report target \"json=\" names no file after \"=\""
                    .to_owned(),
                Some("write FORMAT=FILE or FORMAT=- for standard output".to_owned())
            )
        );
        similar_asserts::assert_eq!(
            actual: report_targets(&texts(&["pretty", "sarif=a.sarif"])).unwrap(),
            expected: [
                stdout(ReportFormat::Pretty),
                file(ReportFormat::Sarif, "a.sarif")
            ]
        );
    }

    use actionlint::report_rendering::render_report;
    use actionlint_analysis::analysis_report::AnalysisReport;
    use actionlint_analysis::rule_defects::RuleDefect;
    use actionlint_diagnostics::Completeness;
    use actionlint_diagnostics::Diagnostic;
    use actionlint_diagnostics::DiagnosticCode;
    use actionlint_diagnostics::Location;
    use actionlint_diagnostics::RuleId;
    use actionlint_diagnostics::Severity;
    use actionlint_diagnostics::source_text::ByteOffset;
    use actionlint_diagnostics::source_text::Span;
    use actionlint_project_model::DocumentRole;
    use actionlint_project_model::Project;
    use actionlint_project_model::ProjectBuilder;
    use actionlint_workflow_documents::model::DocumentKind;

    fn project_with_one_workflow() -> Project {
        let mut builder = ProjectBuilder::new();
        builder
            .add_document(
                "ci.yml",
                "on: push\n",
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        builder.build()
    }

    fn report_with_an_error_a_rule_defect_and_a_note(project: &Project) -> AnalysisReport {
        AnalysisReport::new(Completeness::incomplete("the cache holds no answer"))
            .with_diagnostics(vec![Diagnostic::new(
                RuleId::new("sample-rule").unwrap(),
                DiagnosticCode::new("sample-code").unwrap(),
                Severity::Error,
                Location {
                    source: project.documents()[0].source().id(),
                    span: Span::new(ByteOffset::new(0), ByteOffset::new(2)).unwrap(),
                },
                "message",
            )])
            .with_rule_defects(vec![RuleDefect::UndeclaredCode {
                rule: RuleId::new("sample-rule").unwrap(),
                code: "missing".to_owned(),
            }])
    }

    fn text_written_to(
        target: &ReportTarget,
        analyses: ReportedAnalyses<'_>,
        standard_output_colors: TerminalColors,
    ) -> String {
        let mut written = Vec::new();
        write_report_of_target(target, analyses, standard_output_colors, 0, &mut written).unwrap();
        String::from_utf8(written).unwrap()
    }

    fn rendered(
        format: ReportFormat,
        analyses: &[ProjectAnalysis<'_>],
        colors: TerminalColors,
    ) -> String {
        render_report(
            format,
            analyses,
            ReportOptions {
                colors,
                tool_version: env!("CARGO_PKG_VERSION"),
                hidden_remote_findings: 0,
            },
        )
        .unwrap()
    }

    #[test]
    fn a_report_on_standard_output_takes_the_colors_of_the_terminal_and_a_report_file_takes_none() {
        let project = project_with_one_workflow();
        let analysis = report_with_an_error_a_rule_defect_and_a_note(&project);
        let analyses = [ProjectAnalysis {
            project: &project,
            analysis: &analysis,
        }];
        let reported = ReportedAnalyses {
            everything: &analyses,
            shown_to_a_person: &analyses,
        };
        let colored = rendered(ReportFormat::Pretty, &analyses, TerminalColors::Enabled);
        let plain = rendered(ReportFormat::Pretty, &analyses, TerminalColors::Disabled);
        assert_ne!(colored, plain);
        let on_standard_output = stdout(ReportFormat::Pretty);
        let in_a_file = file(ReportFormat::Pretty, "report.txt");
        similar_asserts::assert_eq!(
            actual: [
                text_written_to(&on_standard_output, reported, TerminalColors::Enabled),
                text_written_to(&on_standard_output, reported, TerminalColors::Disabled),
                text_written_to(&in_a_file, reported, TerminalColors::Enabled),
            ],
            expected: [colored, plain.clone(), plain],
        );
    }

    #[test]
    fn a_structured_report_holds_everything_and_a_text_report_what_is_shown_to_a_person() {
        let project = project_with_one_workflow();
        let analysis = report_with_an_error_a_rule_defect_and_a_note(&project);
        let everything = [ProjectAnalysis {
            project: &project,
            analysis: &analysis,
        }];
        for format in actionlint::report_rendering::REPORT_FORMATS {
            let expected = if format.is_structured() {
                rendered(format, &everything, TerminalColors::Disabled)
            } else {
                rendered(format, &[], TerminalColors::Disabled)
            };
            similar_asserts::assert_eq!(
                actual: text_written_to(
                    &stdout(format),
                    ReportedAnalyses {
                        everything: &everything,
                        shown_to_a_person: &[],
                    },
                    TerminalColors::Disabled,
                ),
                expected: expected,
                "{format}",
            );
        }
    }

    #[test]
    fn the_summary_counts_the_first_report_on_standard_output_or_else_the_first_file() {
        for (targets, expected) in [
            (vec![stdout(ReportFormat::Gcc)], ReportFormat::Gcc),
            (
                vec![
                    file(ReportFormat::Sarif, "report.sarif"),
                    stdout(ReportFormat::Text),
                    stdout(ReportFormat::GitHubAnnotations),
                ],
                ReportFormat::Text,
            ),
            (
                vec![
                    file(ReportFormat::Json, "report.json"),
                    file(ReportFormat::Pretty, "report.txt"),
                ],
                ReportFormat::Json,
            ),
            (Vec::new(), ReportFormat::Pretty),
        ] {
            similar_asserts::assert_eq!(
                actual: report_format_whose_findings_the_summary_counts(&targets),
                expected: expected,
                "{targets:?}"
            );
        }
    }

    #[test]
    fn the_summary_counts_the_analyses_that_the_counted_report_holds() {
        let project = project_with_one_workflow();
        let finding = |severity| {
            Diagnostic::new(
                RuleId::new("sample-rule").unwrap(),
                DiagnosticCode::new("sample-code").unwrap(),
                severity,
                Location {
                    source: project.documents()[0].source().id(),
                    span: Span::new(ByteOffset::new(0), ByteOffset::new(2)).unwrap(),
                },
                "message",
            )
        };
        let report_of = |severities: &[Severity]| {
            AnalysisReport::new(Completeness::complete())
                .with_diagnostics(severities.iter().copied().map(finding).collect())
        };
        let every_finding = report_of(&[Severity::Error, Severity::Error, Severity::Information]);
        let shown_findings = report_of(&[Severity::Error, Severity::Error]);
        let everything = [ProjectAnalysis {
            project: &project,
            analysis: &every_finding,
        }];
        let shown_to_a_person = [ProjectAnalysis {
            project: &project,
            analysis: &shown_findings,
        }];
        let analyses = ReportedAnalyses {
            everything: &everything,
            shown_to_a_person: &shown_to_a_person,
        };
        similar_asserts::assert_eq!(
            actual: [ReportFormat::Text, ReportFormat::Gcc, ReportFormat::Json]
                .map(|format| check_summary_of_the_counted_report(&[stdout(format)], analyses)),
            expected: [
                render_check_summary(&shown_to_a_person, ReportFormat::Text),
                render_check_summary(&shown_to_a_person, ReportFormat::Gcc),
                render_check_summary(&everything, ReportFormat::Json),
            ],
        );
    }

    #[test]
    fn standard_error_states_the_rule_defects_and_notes_that_no_report_on_standard_output_states() {
        let project = project_with_one_workflow();
        let analysis = report_with_an_error_a_rule_defect_and_a_note(&project);
        let analyses = [ProjectAnalysis {
            project: &project,
            analysis: &analysis,
        }];
        let defect =
            "rule defect: rule sample-rule reported code missing, which it does not declare\n";
        let note = "note: the analysis is incomplete: the cache holds no answer\n";
        let both = format!("{defect}{note}");
        for (targets, expected) in [
            (vec![stdout(ReportFormat::Pretty)], both.as_str()),
            (vec![stdout(ReportFormat::Json)], ""),
            (vec![stdout(ReportFormat::JsonLines)], ""),
            (vec![stdout(ReportFormat::Sarif)], ""),
            (vec![stdout(ReportFormat::Text)], both.as_str()),
            (vec![stdout(ReportFormat::OneLine)], both.as_str()),
            (vec![stdout(ReportFormat::Gcc)], both.as_str()),
            (vec![stdout(ReportFormat::GitHubAnnotations)], both.as_str()),
            (vec![file(ReportFormat::Json, "report.json")], both.as_str()),
            (
                vec![
                    stdout(ReportFormat::OneLine),
                    file(ReportFormat::Pretty, "report.txt"),
                ],
                both.as_str(),
            ),
            (
                vec![stdout(ReportFormat::OneLine), stdout(ReportFormat::Pretty)],
                both.as_str(),
            ),
            (
                vec![stdout(ReportFormat::Pretty), stdout(ReportFormat::Json)],
                "",
            ),
        ] {
            similar_asserts::assert_eq!(
                actual: rule_defects_and_notes_for_standard_error(&targets, &analyses),
                expected: expected,
                "{targets:?}"
            );
        }
        let complete = AnalysisReport::new(Completeness::complete());
        similar_asserts::assert_eq!(
            actual: rule_defects_and_notes_for_standard_error(
                &[stdout(ReportFormat::OneLine)],
                &[ProjectAnalysis {
                    project: &project,
                    analysis: &complete,
                }],
            ),
            expected: "",
        );
    }

    #[test]
    fn existing_report_files_need_permission_to_be_replaced() {
        let existing = file(ReportFormat::Json, env!("CARGO_MANIFEST_PATH"));
        let refused = ensure_report_files_may_be_written(
            std::slice::from_ref(&existing),
            ExistingReportFiles::Refuse,
        )
        .unwrap_err();
        similar_asserts::assert_eq!(actual: refused.code, expected: "REPORT_EXISTS");
        similar_asserts::assert_eq!(
            actual: refused.message,
            expected: format!("report {} already exists", env!("CARGO_MANIFEST_PATH"))
        );
        similar_asserts::assert_eq!(
            actual: refused.suggest.as_deref(),
            expected: Some("choose another file or pass --force")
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
