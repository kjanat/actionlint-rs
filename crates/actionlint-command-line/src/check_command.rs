use std::fmt;
use std::str::FromStr;

use actionlint::{
    CheckVerdict, GitCommandLine, NativeFileSystem, ProjectAnalysis, TerminalColors, check_paths,
    check_verdict, render_json_report, render_pretty_report, render_summary_line,
};
use fujo::{Command, arg, flag};

use crate::operational_failure::{OPERATIONAL_FAILURE_EXIT_STATUS, operational_failure};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportFormat {
    Pretty,
    Json,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownReportFormat(String);

impl fmt::Display for UnknownReportFormat {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "unknown report format {:?}; choose pretty or json",
            self.0
        )
    }
}

impl FromStr for ReportFormat {
    type Err = UnknownReportFormat;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "pretty" => Ok(Self::Pretty),
            "json" => Ok(Self::Json),
            other => Err(UnknownReportFormat(other.to_owned())),
        }
    }
}

pub fn exit_status_of(verdict: CheckVerdict) -> i32 {
    match verdict {
        CheckVerdict::NoErrorDiagnostics => 0,
        CheckVerdict::ErrorDiagnostics => 1,
        CheckVerdict::RuleDefects => OPERATIONAL_FAILURE_EXIT_STATUS,
    }
}

pub fn terminal_colors_for(standard_output_takes_color: bool) -> TerminalColors {
    if standard_output_takes_color {
        TerminalColors::Enabled
    } else {
        TerminalColors::Disabled
    }
}

const GIT_PROGRAM: &str = "git";

pub fn check_command() -> Command {
    let paths = arg::path("paths")
        .optional()
        .variadic()
        .describe("Directories to discover workflows and action manifests in, or files to lint; the current directory by default");
    let format = flag::parse::<ReportFormat>("format")
        .describe("Report format: pretty or json")
        .default(ReportFormat::Pretty)
        .default_description("pretty");
    Command::new("check")
        .describe("Lint the workflows and action manifests of a repository")
        .inputs((paths, format))
        .action(|context, (paths, format), ()| {
            let paths = paths.map_or(&[][..], Vec::as_slice);
            let checked = check_paths(&NativeFileSystem, &GitCommandLine::new(GIT_PROGRAM), paths)
                .map_err(|error| operational_failure("CHECK_FAILED", error))?;
            let analyses: Vec<ProjectAnalysis<'_>> =
                checked.iter().map(|checked| checked.view()).collect();
            let report = match format {
                ReportFormat::Pretty => render_pretty_report(
                    &analyses,
                    terminal_colors_for(context.out.options().color),
                ),
                ReportFormat::Json => render_json_report(&analyses)
                    .map_err(|error| operational_failure("REPORT_FAILED", error))?,
            };
            context.out.raw_stdout(&report);
            context.out.raw_stderr(&render_summary_line(&analyses));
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
        assert_eq!(exit_status_of(CheckVerdict::NoErrorDiagnostics), 0);
        assert_eq!(exit_status_of(CheckVerdict::ErrorDiagnostics), 1);
        assert_eq!(exit_status_of(CheckVerdict::RuleDefects), 2);
    }

    #[test]
    fn colors_follow_the_terminal_decision_of_the_output() {
        assert_eq!(terminal_colors_for(true), TerminalColors::Enabled);
        assert_eq!(terminal_colors_for(false), TerminalColors::Disabled);
    }

    #[test]
    fn report_formats_parse_from_their_names() {
        assert_eq!("pretty".parse(), Ok(ReportFormat::Pretty));
        assert_eq!("json".parse(), Ok(ReportFormat::Json));
        assert_eq!(
            "sarif".parse::<ReportFormat>(),
            Err(UnknownReportFormat("sarif".to_owned()))
        );
    }
}
