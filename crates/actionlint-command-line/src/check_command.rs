use std::path::PathBuf;

use actionlint::report_rendering::{
    ProjectAnalysis, ReportFormat, TerminalColors, render_check_summary,
};
use actionlint::{
    CheckSettings, CheckVerdict, CheckedProject, check_paths_with_configuration, check_verdict,
};
use actionlint_native_host_implementations::clock::{SystemClock, today_in_utc};
use actionlint_native_host_implementations::native_http_client::NativeHttpClient;
use actionlint_rule_analysis::analysis_report::AnalysisReport;
use fujo::{Arg, CliError, Command, Flag, Optional, Output, Required, arg, flag, value};

use crate::check_error_help::{check_error_help, enforced_policy_error_message};
use crate::native_check_host::{HTTP_USER_AGENT, NativeCheckHost};
use crate::operational_failure::{OPERATIONAL_FAILURE_EXIT_STATUS, operational_failure, with_help};
use crate::project_input_flags::{
    ProjectInputFlags, command_line_settings, project_input_flags,
    with_downloaded_enforced_policies,
};
use crate::report_targets::{
    ExistingReportFiles, ReportDestination, ReportTarget, ReportedAnalyses,
    ensure_report_files_may_be_written, report_targets, write_reports,
};
use crate::runner_input_flags::{
    RunnerInputFlags, RunnerInputValues, read_runner_snapshot, runner_host_inputs,
    runner_input_flags,
};
use crate::terminal_output::{ReportDetail, analysis_shown_to_a_person};

pub fn exit_status_of(verdict: CheckVerdict) -> i32 {
    match verdict {
        CheckVerdict::NoErrorDiagnostics => 0,
        CheckVerdict::ErrorDiagnostics => 1,
        CheckVerdict::RuleDefects | CheckVerdict::PluginFailures => OPERATIONAL_FAILURE_EXIT_STATUS,
    }
}

pub fn analyses_shown_to_a_person(
    checked: &[CheckedProject],
    detail: ReportDetail,
) -> Vec<AnalysisReport> {
    checked
        .iter()
        .map(|checked| analysis_shown_to_a_person(&checked.analysis, detail))
        .collect()
}

pub fn projects_with_analyses<'report>(
    checked: &'report [CheckedProject],
    analyses: &'report [AnalysisReport],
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

fn report_detail(verbose: bool, debug: bool) -> ReportDetail {
    match (verbose, debug) {
        (_, true) => ReportDetail::InformationAndEveryNote,
        (true, false) => ReportDetail::InformationToo,
        (false, false) => ReportDetail::ErrorsAndWarnings,
    }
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
    paths: Option<&Vec<PathBuf>>,
    project_inputs: &crate::project_input_flags::ProjectInputValues<'_>,
    runner_inputs: &RunnerInputValues<'_>,
    output: &Output,
) -> Result<Vec<CheckedProject>, CliError> {
    let paths = paths.map_or(&[][..], Vec::as_slice);
    let host = NativeCheckHost::new();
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
    check_paths_with_configuration(&host.environment(), paths, &settings).map_err(|error| {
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
        verbose: Flag<bool, Required>,
        debug: Flag<bool, Required>,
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
    let verbose = flag::boolean("verbose").describe("Show information findings too");
    let debug = flag::boolean("debug").describe(
        "Show information findings, and a note for each value or script that a rule could not check",
    );
    Command::new("check")
        .describe("Lint the workflows and action manifests of a repository")
        .inputs(CheckInputs {
            paths: paths_argument(),
            output,
            force,
            verbose,
            debug,
            project: project_input_flags(),
            runners: runner_input_flags(),
        })
        .action(|context, values: CheckValues<'_>, ()| {
            let targets = match (context.out.options().json, values.output.is_empty()) {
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
            ensure_report_files_may_be_written(&targets, existing)?;
            let checked = run_check(values.paths, &values.project, &values.runners, context.out)?;
            let analyses: Vec<ProjectAnalysis<'_>> =
                checked.iter().map(CheckedProject::view).collect();
            let shown =
                analyses_shown_to_a_person(&checked, report_detail(*values.verbose, *values.debug));
            let shown_to_a_person = projects_with_analyses(&checked, &shown);
            let hidden_remote_findings = checked
                .iter()
                .map(|checked| checked.hidden_remote_findings)
                .sum();
            write_reports(
                context.out,
                &targets,
                ReportedAnalyses {
                    everything: &analyses,
                    shown_to_a_person: &shown_to_a_person,
                },
                terminal_colors_for(context.out.options().color),
                hidden_remote_findings,
            )?;
            context
                .out
                .raw_stderr(&render_check_summary(&shown_to_a_person));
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
    fn exit_statuses_follow_the_verdict() {
        similar_asserts::assert_eq!(actual: exit_status_of(CheckVerdict::NoErrorDiagnostics), expected: 0);
        similar_asserts::assert_eq!(actual: exit_status_of(CheckVerdict::ErrorDiagnostics), expected: 1);
        similar_asserts::assert_eq!(actual: exit_status_of(CheckVerdict::RuleDefects), expected: 2);
        similar_asserts::assert_eq!(actual: exit_status_of(CheckVerdict::PluginFailures), expected: 2);
    }

    #[test]
    fn verbose_adds_information_and_debug_adds_every_note() {
        similar_asserts::assert_eq!(
            actual: [
                report_detail(false, false),
                report_detail(true, false),
                report_detail(false, true),
                report_detail(true, true),
            ],
            expected: [
                ReportDetail::ErrorsAndWarnings,
                ReportDetail::InformationToo,
                ReportDetail::InformationAndEveryNote,
                ReportDetail::InformationAndEveryNote,
            ],
        );
    }

    #[test]
    fn colors_follow_the_terminal_decision_of_the_output() {
        similar_asserts::assert_eq!(actual: terminal_colors_for(true), expected: TerminalColors::Enabled);
        similar_asserts::assert_eq!(actual: terminal_colors_for(false), expected: TerminalColors::Disabled);
    }
}
