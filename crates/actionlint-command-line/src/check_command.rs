use std::env;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use actionlint::{
    CheckVerdict, GitCommandLine, NativeFileSystem, NetworkAccess, PluginLimits, PluginReference,
    ProjectAnalysis, TerminalColors, check_paths_with_plugins, check_verdict,
    default_cache_directory, github_remote_files, load_plugins, render_json_report,
    render_pretty_report, render_summary_line,
};
use fujo::{CliError, Command, arg, flag, value};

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
        CheckVerdict::RuleDefects | CheckVerdict::PluginFailures => OPERATIONAL_FAILURE_EXIT_STATUS,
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

pub fn network_access_for(offline: bool) -> NetworkAccess {
    if offline {
        NetworkAccess::Offline
    } else {
        NetworkAccess::Online
    }
}

pub fn chosen_cache_directory(
    requested: Option<PathBuf>,
    platform: Option<PathBuf>,
) -> Result<PathBuf, CliError> {
    requested.or(platform).ok_or_else(|| {
        operational_failure(
            "NO_CACHE_DIRECTORY",
            "the platform has no cache directory; pass --cache-directory",
        )
    })
}

pub fn check_command() -> Command {
    let paths = arg::path("paths")
        .optional()
        .variadic()
        .describe("Directories to discover workflows and action manifests in, or files to lint; the current directory by default");
    let format = flag::parse::<ReportFormat>("format")
        .describe("Report format: pretty or json")
        .default(ReportFormat::Pretty)
        .default_description("pretty");
    let offline = flag::boolean("offline").describe(
        "Resolve remote actions and reusable workflows only from the cache, without network access",
    );
    let cache_directory = flag::path("cache-directory")
        .optional()
        .describe("Directory for cached remote action manifests and reusable workflows")
        .default_description("the actionlint directory in the platform cache directory");
    let plugin_components = flag::array("plugin", value::path())
        .describe("WebAssembly component file of a plugin to run; repeat the flag for each plugin");
    Command::new("check")
        .describe("Lint the workflows and action manifests of a repository")
        .inputs((paths, format, offline, cache_directory, plugin_components))
        .action(
            |context, (paths, format, offline, cache_directory, plugin_components), ()| {
                let paths = paths.map_or(&[][..], Vec::as_slice);
                let cache_directory =
                    chosen_cache_directory(cache_directory.cloned(), default_cache_directory())?;
                let plugin_references: Vec<PluginReference> = plugin_components
                    .iter()
                    .map(|path| PluginReference::LocalComponentFile { path: path.clone() })
                    .collect();
                let plugins = load_plugins(
                    &plugin_references,
                    &cache_directory,
                    PluginLimits::default(),
                )
                .map_err(|error| operational_failure("PLUGIN_FAILED", error))?;
                let remote =
                    github_remote_files(network_access_for(*offline), &cache_directory, |name| {
                        env::var(name).ok()
                    });
                let checked = check_paths_with_plugins(
                    &NativeFileSystem,
                    &GitCommandLine::new(GIT_PROGRAM),
                    &remote,
                    paths,
                    &plugins,
                )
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
            },
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_statuses_follow_the_verdict() {
        assert_eq!(exit_status_of(CheckVerdict::NoErrorDiagnostics), 0);
        assert_eq!(exit_status_of(CheckVerdict::ErrorDiagnostics), 1);
        assert_eq!(exit_status_of(CheckVerdict::RuleDefects), 2);
        assert_eq!(exit_status_of(CheckVerdict::PluginFailures), 2);
    }

    #[test]
    fn colors_follow_the_terminal_decision_of_the_output() {
        assert_eq!(terminal_colors_for(true), TerminalColors::Enabled);
        assert_eq!(terminal_colors_for(false), TerminalColors::Disabled);
    }

    #[test]
    fn the_offline_flag_selects_the_network_access() {
        assert_eq!(network_access_for(true), NetworkAccess::Offline);
        assert_eq!(network_access_for(false), NetworkAccess::Online);
    }

    #[test]
    fn a_requested_cache_directory_wins_over_the_platform_directory() {
        let requested = PathBuf::from("requested");
        let platform = PathBuf::from("platform");
        assert_eq!(
            chosen_cache_directory(Some(requested.clone()), Some(platform.clone())).ok(),
            Some(requested)
        );
        assert_eq!(
            chosen_cache_directory(None, Some(platform.clone())).ok(),
            Some(platform)
        );
        let failure = chosen_cache_directory(None, None).unwrap_err();
        assert_eq!(failure.code, "NO_CACHE_DIRECTORY");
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
