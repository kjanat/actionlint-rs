use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use actionlint::{
    CalendarDate, RunnerHostInputs, RunnerProviderChoice, RunnerTarget, WorkflowService,
    WorkflowServiceProblem,
};
use fujo::{CliError, Flag, flag};

use crate::operational_failure::operational_failure;

pub const RUNNER_PROVIDER_NAMES: &[&str] = &["github", "snapshot"];
pub const GITHUB_RUNNER_TARGET: &str = "github";

/// The Go implementation reads at most 8 MiB of a runner snapshot.
///
/// - [`runners.go`, lines 59 to 69][limit]
///
/// [limit]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/cli/runners.go#L59-L69
pub const RUNNER_SNAPSHOT_BYTE_LIMIT: u64 = 8 << 20;

fujo::flags! {
    pub struct RunnerInputFlags => RunnerInputValues {
        as_of: Flag<String>,
        runner_as_of: Flag<String>,
        runner_target: Flag<String>,
        runner_provider: Flag<String>,
        runner_scope: Flag<String>,
        runner_snapshot: Flag<PathBuf>,
        runner_service: Flag<String>,
        runner_service_version: Flag<String>,
    }
}

pub fn runner_input_flags() -> RunnerInputFlags {
    RunnerInputFlags {
        as_of: flag::string("as-of")
            .value_hint("YYYY-MM-DD")
            .describe("Assess lifecycle events on this date instead of today"),
        runner_as_of: flag::string("runner-as-of")
            .value_hint("YYYY-MM-DD")
            .describe("Assess runner support on this date instead of today"),
        runner_target: flag::string("runner-target")
            .value_hint("target")
            .describe("Execution target for runner resolution. Only github has a runner provider")
            .default_description(GITHUB_RUNNER_TARGET),
        runner_provider: flag::enumeration("runner-provider", RUNNER_PROVIDER_NAMES)
            .describe("Resolve runs-on with the GitHub runner labels or with the runner inventory of --runner-snapshot")
            .default_description("github"),
        runner_scope: flag::string("runner-scope")
            .value_hint("owner/repository")
            .describe("Organization or repository that the runner snapshot describes")
            .default_description("the project root"),
        runner_snapshot: flag::path("runner-snapshot")
            .value_hint("path")
            .describe("JSON file with the runner inventory of --runner-scope"),
        runner_service: flag::string("runner-service")
            .value_hint("service")
            .describe("Workflow service: github.com, github-data-residency, ghes or unknown. The flag overrides repository.service"),
        runner_service_version: flag::string("runner-service-version")
            .value_hint("version")
            .describe("GitHub Enterprise Server version, when known"),
    }
}

pub fn today_in_utc() -> CalendarDate {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    CalendarDate::from_days_since_unix_epoch(i64::try_from(seconds / 86_400).unwrap_or(i64::MAX))
}

pub fn read_runner_snapshot(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(RUNNER_SNAPSHOT_BYTE_LIMIT + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn assessment_date(text: &str) -> Result<CalendarDate, CliError> {
    CalendarDate::parse(text).ok_or_else(|| {
        operational_failure("INVALID_DATE", format!("\"{text}\" is not a valid date"))
            .suggest("write the date as YYYY-MM-DD")
    })
}

fn runner_service(values: &RunnerInputValues<'_>) -> Result<Option<WorkflowService>, CliError> {
    if values.runner_service.is_none() && values.runner_service_version.is_none() {
        return Ok(None);
    }
    let kind = values.runner_service.map_or("", String::as_str);
    let version = values.runner_service_version.map_or("", String::as_str);
    WorkflowService::parse(kind, version)
        .map(Some)
        .map_err(|problem| match problem {
            WorkflowServiceProblem::UnknownKind(kind) => operational_failure(
                "INVALID_RUNNER_SERVICE",
                format!("\"{kind}\" is not a workflow service"),
            )
            .suggest("use github.com, github-data-residency, ghes or unknown"),
            WorkflowServiceProblem::VersionWithoutEnterpriseServer { kind } => operational_failure(
                "INVALID_RUNNER_SERVICE",
                format!("the workflow service \"{kind}\" has no version"),
            )
            .suggest("pass --runner-service ghes with --runner-service-version"),
            WorkflowServiceProblem::InvalidVersion(version) => operational_failure(
                "INVALID_RUNNER_SERVICE",
                format!("\"{version}\" is not a GitHub Enterprise Server version"),
            )
            .suggest("write the version as two or three numbers, such as 3.14"),
        })
}

/// `--as-of` and `--runner-as-of` set one date, as in the Go implementation. Without either, the
/// host passes the date of its own clock.
///
/// - [`runners.go`, lines 31 to 53][flags]
///
/// [flags]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/cli/runners.go#L31-L53
pub fn runner_host_inputs(
    values: &RunnerInputValues<'_>,
    read_snapshot: &dyn Fn(&Path) -> io::Result<Vec<u8>>,
) -> Result<RunnerHostInputs, CliError> {
    let date = match (values.as_of, values.runner_as_of) {
        (Some(lifecycle), Some(runner)) if lifecycle != runner => {
            return Err(operational_failure(
                "CONFLICTING_DATES",
                format!("--as-of gives {lifecycle} and --runner-as-of gives {runner}"),
            )
            .suggest("pass one date, or the same date to both flags"));
        }
        (Some(text), _) | (None, Some(text)) => Some(assessment_date(text)?),
        (None, None) => None,
    };
    let snapshot_text = values
        .runner_snapshot
        .map(|path| {
            let unreadable = |reason: String| {
                operational_failure(
                    "RUNNER_SNAPSHOT_UNREADABLE",
                    format!(
                        "the runner snapshot {} cannot be read: {reason}",
                        path.display()
                    ),
                )
            };
            let bytes = read_snapshot(path).map_err(|error| unreadable(error.to_string()))?;
            if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > RUNNER_SNAPSHOT_BYTE_LIMIT {
                return Err(unreadable(format!(
                    "it is larger than {RUNNER_SNAPSHOT_BYTE_LIMIT} bytes"
                )));
            }
            String::from_utf8(bytes).map_err(|_| unreadable("it is not UTF-8 text".to_owned()))
        })
        .transpose()?;
    Ok(RunnerHostInputs {
        assessment_date: date,
        target: match values.runner_target.map(String::as_str) {
            None | Some(GITHUB_RUNNER_TARGET) => RunnerTarget::GitHub,
            Some(other) => RunnerTarget::Other(other.to_owned()),
        },
        service: runner_service(values)?,
        provider: match values.runner_provider.map(String::as_str) {
            Some("snapshot") => RunnerProviderChoice::RunnerInventorySnapshot,
            Some(_) | None => RunnerProviderChoice::GitHubRunnerLabels,
        },
        scope: values.runner_scope.cloned(),
        snapshot_text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Flags {
        as_of: Option<String>,
        runner_as_of: Option<String>,
        runner_target: Option<String>,
        runner_provider: Option<String>,
        runner_scope: Option<String>,
        runner_snapshot: Option<PathBuf>,
        runner_service: Option<String>,
        runner_service_version: Option<String>,
    }

    fn text(value: &str) -> Option<String> {
        Some(value.to_owned())
    }

    impl Flags {
        fn checked(
            &self,
            read_snapshot: &dyn Fn(&Path) -> io::Result<Vec<u8>>,
        ) -> Result<RunnerHostInputs, CliError> {
            runner_host_inputs(
                &RunnerInputValues {
                    as_of: self.as_of.as_ref(),
                    runner_as_of: self.runner_as_of.as_ref(),
                    runner_target: self.runner_target.as_ref(),
                    runner_provider: self.runner_provider.as_ref(),
                    runner_scope: self.runner_scope.as_ref(),
                    runner_snapshot: self.runner_snapshot.as_ref(),
                    runner_service: self.runner_service.as_ref(),
                    runner_service_version: self.runner_service_version.as_ref(),
                },
                read_snapshot,
            )
        }

        fn inputs_reading(
            &self,
            read_snapshot: &dyn Fn(&Path) -> io::Result<Vec<u8>>,
        ) -> Result<RunnerHostInputs, (String, String)> {
            self.checked(read_snapshot)
                .map_err(|error| (error.code, error.message))
        }

        fn inputs(&self) -> Result<RunnerHostInputs, (String, String)> {
            self.inputs_reading(&|_| Ok(br#"{"scope": "octo-org/example"}"#.to_vec()))
        }

        fn help(&self) -> Option<String> {
            self.checked(&|_| Ok(Vec::new()))
                .err()
                .and_then(|error| error.suggest)
        }
    }

    #[test]
    fn without_runner_flags_the_host_date_and_the_github_runner_labels_apply() {
        similar_asserts::assert_eq!(
            actual: Flags::default().inputs(),
            expected: Ok(RunnerHostInputs::default()),
        );
    }

    #[test]
    fn the_runner_flags_set_the_date_target_provider_scope_snapshot_and_service() {
        similar_asserts::assert_eq!(
            actual: Flags {
                as_of: text("2026-12-08"),
                runner_as_of: text("2026-12-08"),
                runner_target: text("github"),
                runner_provider: text("snapshot"),
                runner_scope: text("octo-org/example"),
                runner_snapshot: Some(PathBuf::from("runners.json")),
                runner_service: text("ghes"),
                runner_service_version: text("3.14"),
            }
            .inputs(),
            expected: Ok(RunnerHostInputs {
                assessment_date: CalendarDate::parse("2026-12-08"),
                target: RunnerTarget::GitHub,
                provider: RunnerProviderChoice::RunnerInventorySnapshot,
                scope: text("octo-org/example"),
                snapshot_text: text(r#"{"scope": "octo-org/example"}"#),
                service: WorkflowService::parse("ghes", "3.14").ok(),
            }),
        );
        similar_asserts::assert_eq!(
            actual: [
                Flags { runner_as_of: text("2027-01-01"), ..Flags::default() }.inputs(),
                Flags { runner_target: text("custom"), ..Flags::default() }.inputs(),
                Flags { runner_service: text("unknown"), ..Flags::default() }.inputs(),
                Flags { runner_service_version: text("3.14"), ..Flags::default() }.inputs(),
            ],
            expected: [
                Ok(RunnerHostInputs {
                    assessment_date: CalendarDate::parse("2027-01-01"),
                    ..RunnerHostInputs::default()
                }),
                Ok(RunnerHostInputs {
                    target: RunnerTarget::Other("custom".to_owned()),
                    ..RunnerHostInputs::default()
                }),
                Ok(RunnerHostInputs {
                    service: Some(WorkflowService::Unknown),
                    ..RunnerHostInputs::default()
                }),
                Err((
                    "INVALID_RUNNER_SERVICE".to_owned(),
                    "the workflow service \"\" has no version".to_owned(),
                )),
            ],
        );
    }

    #[test]
    fn an_invalid_service_stops_the_check_and_says_what_is_valid() {
        let unknown = Flags {
            runner_service: text("gitlab"),
            ..Flags::default()
        };
        let versioned = Flags {
            runner_service: text("github.com"),
            runner_service_version: text("3.14"),
            ..Flags::default()
        };
        let bad_version = Flags {
            runner_service: text("ghes"),
            runner_service_version: text("3"),
            ..Flags::default()
        };
        similar_asserts::assert_eq!(
            actual: [
                (unknown.inputs().err(), unknown.help()),
                (versioned.inputs().err(), versioned.help()),
                (bad_version.inputs().err(), bad_version.help()),
            ],
            expected: [
                (
                    Some((
                        "INVALID_RUNNER_SERVICE".to_owned(),
                        "\"gitlab\" is not a workflow service".to_owned(),
                    )),
                    text("use github.com, github-data-residency, ghes or unknown"),
                ),
                (
                    Some((
                        "INVALID_RUNNER_SERVICE".to_owned(),
                        "the workflow service \"github.com\" has no version".to_owned(),
                    )),
                    text("pass --runner-service ghes with --runner-service-version"),
                ),
                (
                    Some((
                        "INVALID_RUNNER_SERVICE".to_owned(),
                        "\"3\" is not a GitHub Enterprise Server version".to_owned(),
                    )),
                    text("write the version as two or three numbers, such as 3.14"),
                ),
            ],
        );
    }

    #[test]
    fn two_different_dates_or_an_invalid_date_stop_the_check() {
        similar_asserts::assert_eq!(
            actual: [
                Flags {
                    as_of: text("2026-12-08"),
                    runner_as_of: text("2026-12-09"),
                    ..Flags::default()
                }
                .inputs(),
                Flags { as_of: text("2026-02-30"), ..Flags::default() }.inputs(),
            ],
            expected: [
                Err((
                    "CONFLICTING_DATES".to_owned(),
                    "--as-of gives 2026-12-08 and --runner-as-of gives 2026-12-09".to_owned(),
                )),
                Err((
                    "INVALID_DATE".to_owned(),
                    "\"2026-02-30\" is not a valid date".to_owned(),
                )),
            ],
        );
    }

    #[test]
    fn a_date_error_says_how_to_write_the_date() {
        similar_asserts::assert_eq!(
            actual: [
                Flags {
                    as_of: text("2026-12-08"),
                    runner_as_of: text("2026-12-09"),
                    ..Flags::default()
                }
                .help(),
                Flags { as_of: text("8 December"), ..Flags::default() }.help(),
            ],
            expected: [
                text("pass one date, or the same date to both flags"),
                text("write the date as YYYY-MM-DD"),
            ],
        );
    }

    #[test]
    fn a_snapshot_that_cannot_be_read_is_too_large_or_is_not_utf_8_stops_the_check() {
        let with_snapshot = Flags {
            runner_snapshot: Some(PathBuf::from("runners.json")),
            ..Flags::default()
        };
        let too_large = usize::try_from(RUNNER_SNAPSHOT_BYTE_LIMIT + 1).unwrap();
        similar_asserts::assert_eq!(
            actual: [
                with_snapshot.inputs_reading(&|_| Err(io::Error::from(io::ErrorKind::NotFound))),
                with_snapshot.inputs_reading(&|_| Ok(vec![b' '; too_large])),
                with_snapshot.inputs_reading(&|_| Ok(vec![0xff])),
            ]
            .map(|result| result.map_err(|(code, _)| code)),
            expected: [
                Err("RUNNER_SNAPSHOT_UNREADABLE".to_owned()),
                Err("RUNNER_SNAPSHOT_UNREADABLE".to_owned()),
                Err("RUNNER_SNAPSHOT_UNREADABLE".to_owned()),
            ],
        );
        similar_asserts::assert_eq!(
            actual: with_snapshot
                .inputs_reading(&|_| Ok(vec![b' '; too_large]))
                .map_err(|(_, message)| message),
            expected: Err(
                "the runner snapshot runners.json cannot be read: it is larger than 8388608 bytes"
                    .to_owned()
            ),
        );
    }
}
