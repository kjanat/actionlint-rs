use std::path::PathBuf;

use actionlint::CheckSettings;
use actionlint::CheckVerdict;
use actionlint::CheckedProject;
use actionlint::check_paths;
use actionlint::check_verdict;
use actionlint::native::clock::SystemClock;
use actionlint::native::clock::today_in_utc;
use actionlint::native::http::NativeHttpClient;
use actionlint::report_rendering::ProjectAnalysis;
use actionlint::report_rendering::ReportFormat;
use actionlint::report_rendering::TerminalColors;
use actionlint_linter::report::CheckReport;
use actionlint_semantic::cancellation::AnalysisCancellation;
use fujo::Arg;
use fujo::CliError;
use fujo::Command;
use fujo::Flag;
use fujo::Optional;
use fujo::Output;
use fujo::Required;
use fujo::arg;
use fujo::flag;
use fujo::value;

use crate::check_error_help::check_error_help;
use crate::check_error_help::enforced_policy_error_message;
use crate::native_check_host::HTTP_USER_AGENT;
use crate::native_check_host::NativeCheckHost;
use crate::operational_failure::OPERATIONAL_FAILURE_EXIT_STATUS;
use crate::operational_failure::operational_failure;
use crate::operational_failure::with_help;
use crate::project_input_flags::ProjectInputFlags;
use crate::project_input_flags::command_line_settings;
use crate::project_input_flags::project_input_flags;
use crate::project_input_flags::with_downloaded_enforced_policies;
use crate::report_detail_flags::ReportDetailFlags;
use crate::report_detail_flags::report_detail;
use crate::report_detail_flags::report_detail_flags;
use crate::report_targets::ExistingReportFiles;
use crate::report_targets::ReportDestination;
use crate::report_targets::ReportTarget;
use crate::report_targets::ReportedAnalyses;
use crate::report_targets::refuse_existing_report_files;
use crate::report_targets::report_targets;
use crate::report_targets::write_reports_and_check_summary;
use crate::runner_input_flags::RunnerInputFlags;
use crate::runner_input_flags::RunnerInputValues;
use crate::runner_input_flags::read_runner_snapshot;
use crate::runner_input_flags::runner_host_inputs;
use crate::runner_input_flags::runner_input_flags;
use crate::terminal_output::ReportDetail;
use crate::terminal_output::filter_analysis_to_detail;

pub fn exit_status_of(verdict: CheckVerdict) -> i32 {
    match verdict {
        CheckVerdict::NoErrorDiagnostics => 0,
        CheckVerdict::ErrorDiagnostics => 1,
        CheckVerdict::RuleDefects | CheckVerdict::PluginFailures => OPERATIONAL_FAILURE_EXIT_STATUS,
    }
}

pub fn filter_analyses_to_detail(
    checked: &[CheckedProject],
    detail: ReportDetail,
) -> Vec<CheckReport> {
    checked
        .iter()
        .map(|checked| filter_analysis_to_detail(&checked.analysis, detail))
        .collect()
}

pub fn count_of_hidden_remote_findings(checked: &[CheckedProject]) -> usize {
    checked
        .iter()
        .map(|checked| checked.hidden_remote_findings)
        .sum()
}

pub fn projects_with_analyses<'report>(
    checked: &'report [CheckedProject],
    analyses: &'report [CheckReport],
) -> Vec<ProjectAnalysis<'report>> {
    checked
        .iter()
        .zip(analyses)
        .map(|(checked, analysis)| ProjectAnalysis {
            project: &checked.project,
            analysis,
        })
        .collect()
}

pub fn terminal_colors_for(standard_output_takes_color: bool) -> TerminalColors {
    if standard_output_takes_color {
        TerminalColors::Enabled
    } else {
        TerminalColors::Disabled
    }
}

pub fn paths_argument() -> fujo::Input<Vec<PathBuf>, Optional, fujo::schema::ArgMarker> {
    arg::path("paths")
        .optional()
        .variadic()
        .describe("Directories to discover workflows and action manifests in, or files to lint. Without a path, the check reads the current directory")
}

pub fn run_check(
    host: &NativeCheckHost,
    paths: Option<&Vec<PathBuf>>,
    project_inputs: &crate::project_input_flags::ProjectInputValues<'_>,
    runner_inputs: &RunnerInputValues<'_>,
    output: &Output,
) -> Result<Vec<CheckedProject>, CliError> {
    let paths = paths.map_or(&[][..], Vec::as_slice);
    let mut runner_host_inputs = runner_host_inputs(runner_inputs, &read_runner_snapshot)?;
    runner_host_inputs
        .assessment_date
        .get_or_insert_with(|| today_in_utc(&SystemClock));
    let settings = with_downloaded_enforced_policies(
        CheckSettings {
            runner_host_inputs,
            ..command_line_settings(project_inputs)
        },
        &NativeHttpClient::new(HTTP_USER_AGENT),
        output,
    )
    .map_err(|error| operational_failure("CHECK_FAILED", enforced_policy_error_message(&error)))?;
    check_paths(
        &host.environment(),
        paths,
        &settings,
        &AnalysisCancellation::never_cancelled(),
    )
    .map_err(|error| {
        with_help(
            operational_failure("CHECK_FAILED", &error),
            check_error_help(&error),
        )
    })
}

fujo::inputs! {
    pub struct CheckInputs => CheckValues {
        paths: Arg<Vec<PathBuf>, Optional>,
        output: Flag<Vec<String>, Required>,
        force: Flag<bool, Required>,
        detail: ReportDetailFlags,
        project: ProjectInputFlags,
        runners: RunnerInputFlags,
    }
}

pub fn check_command() -> Command {
    let output = flag::array("output", value::string())
        .alias("o")
        .alias("format")
        .value_hint("format[=file]")
        .describe("Report format pretty, text, oneline, gcc, json, jsonl, sarif or github, written to standard output, or FORMAT=FILE to write a file. Repeat the flag or pass a comma list for several reports")
        .default_description("pretty");
    let force = flag::boolean("force").describe("Replace existing report files");
    Command::new("check")
        .describe("Lint the workflows and action manifests of a repository")
        .inputs(CheckInputs {
            paths: paths_argument(),
            output,
            force,
            detail: report_detail_flags(),
            project: project_input_flags(),
            runners: runner_input_flags(),
        })
        .action(|context, values: CheckValues<'_>, ()| {
            let mut targets = match (context.out.options().json, values.output.is_empty()) {
                (true, true) => vec![ReportTarget {
                    format: ReportFormat::Json,
                    destination: ReportDestination::StandardOutput,
                }],
                (true, false) => {
                    return Err(CliError::new(
                        "JSON_WITH_OUTPUT",
                        "--json selects the json report and cannot be combined with -o",
                    )
                    .exit_code(2)
                    .suggest("write -o json instead of combining --json with -o"));
                }
                (false, _) => report_targets(values.output)?,
            };
            let existing = if *values.force {
                ExistingReportFiles::Replace
            } else {
                ExistingReportFiles::Refuse
            };
            refuse_existing_report_files(&targets, existing)?;
            let detail = report_detail(&values.detail);
            let mut host = NativeCheckHost::new();
            if detail == ReportDetail::InformationAndEveryNote
                && targets.iter().all(|target| {
                    target.destination != ReportDestination::StandardOutput
                        || target.format == ReportFormat::Pretty
                })
            {
                host.inherit_plugin_stdout(values.project.plugin_paths());
            }
            let checked = run_check(
                &host,
                values.paths,
                &values.project,
                &values.runners,
                context.out,
            )?;
            if host.plugin_wrote_stdout() {
                for target in &mut targets {
                    if target.destination == ReportDestination::StandardOutput
                        && target.format == ReportFormat::Pretty
                    {
                        target.destination = ReportDestination::StandardError;
                    }
                }
            }
            let analyses: Vec<ProjectAnalysis<'_>> =
                checked.iter().map(CheckedProject::view).collect();
            let shown = filter_analyses_to_detail(&checked, detail);
            let filtered_to_detail = projects_with_analyses(&checked, &shown);
            write_reports_and_check_summary(
                context.out,
                &targets,
                ReportedAnalyses {
                    everything: &analyses,
                    filtered_to_detail: &filtered_to_detail,
                },
                terminal_colors_for(context.out.options().color),
                count_of_hidden_remote_findings(&checked),
                detail,
            )?;
            context
                .out
                .set_exit_code(exit_status_of(check_verdict(&checked)));
            Ok(())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_statuses_follow_verdict() {
        similar_asserts::assert_eq!(actual: exit_status_of(CheckVerdict::NoErrorDiagnostics), expected: 0);
        similar_asserts::assert_eq!(actual: exit_status_of(CheckVerdict::ErrorDiagnostics), expected: 1);
        similar_asserts::assert_eq!(actual: exit_status_of(CheckVerdict::RuleDefects), expected: 2);
        similar_asserts::assert_eq!(actual: exit_status_of(CheckVerdict::PluginFailures), expected: 2);
    }

    #[test]
    fn colors_follow_output_terminal_decision() {
        similar_asserts::assert_eq!(actual: terminal_colors_for(true), expected: TerminalColors::Enabled);
        similar_asserts::assert_eq!(actual: terminal_colors_for(false), expected: TerminalColors::Disabled);
    }
}
