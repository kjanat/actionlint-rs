use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use actionlint::{CalendarDate, RunnerHostInputs, RunnerProviderChoice};
use fujo::{CliError, Flag, flag};

use crate::operational_failure::operational_failure;

pub const RUNNER_PROVIDER_NAMES: &[&str] = &["github", "snapshot"];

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
        runner_provider: Flag<String>,
        runner_scope: Flag<String>,
        runner_snapshot: Flag<PathBuf>,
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

/// `--as-of` and `--runner-as-of` set one date, as in the Go implementation.
///
/// - [`runners.go`, lines 40 to 53][dates]
///
/// [dates]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/cli/runners.go#L40-L53
pub fn runner_host_inputs(
    values: &RunnerInputValues<'_>,
    today: CalendarDate,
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
        (Some(text), _) | (None, Some(text)) => assessment_date(text)?,
        (None, None) => today,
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
        assessment_date: Some(date),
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
        runner_provider: Option<String>,
        runner_scope: Option<String>,
        runner_snapshot: Option<PathBuf>,
    }

    impl Flags {
        fn inputs_reading(
            &self,
            read_snapshot: &dyn Fn(&Path) -> io::Result<Vec<u8>>,
        ) -> Result<RunnerHostInputs, (String, String)> {
            runner_host_inputs(
                &RunnerInputValues {
                    as_of: self.as_of.as_ref(),
                    runner_as_of: self.runner_as_of.as_ref(),
                    runner_provider: self.runner_provider.as_ref(),
                    runner_scope: self.runner_scope.as_ref(),
                    runner_snapshot: self.runner_snapshot.as_ref(),
                },
                today(),
                read_snapshot,
            )
            .map_err(|error| (error.code, error.message))
        }

        fn inputs(&self) -> Result<RunnerHostInputs, (String, String)> {
            self.inputs_reading(&|_| Ok(br#"{"scope": "octo-org/example"}"#.to_vec()))
        }
    }

    fn today() -> CalendarDate {
        CalendarDate::from_days_since_unix_epoch(20_000)
    }

    #[test]
    fn without_runner_flags_the_check_assesses_today_with_the_github_runner_labels() {
        similar_asserts::assert_eq!(
            actual: Flags::default().inputs(),
            expected: Ok(RunnerHostInputs {
                assessment_date: Some(today()),
                ..RunnerHostInputs::default()
            }),
        );
    }

    #[test]
    fn the_runner_flags_set_the_date_the_provider_the_scope_and_the_snapshot_text() {
        similar_asserts::assert_eq!(
            actual: Flags {
                as_of: Some("2026-12-08".to_owned()),
                runner_as_of: Some("2026-12-08".to_owned()),
                runner_provider: Some("snapshot".to_owned()),
                runner_scope: Some("octo-org/example".to_owned()),
                runner_snapshot: Some(PathBuf::from("runners.json")),
            }
            .inputs(),
            expected: Ok(RunnerHostInputs {
                assessment_date: CalendarDate::parse("2026-12-08"),
                provider: RunnerProviderChoice::RunnerInventorySnapshot,
                scope: Some("octo-org/example".to_owned()),
                snapshot_text: Some(r#"{"scope": "octo-org/example"}"#.to_owned()),
            }),
        );
        similar_asserts::assert_eq!(
            actual: [
                Flags { runner_as_of: Some("2027-01-01".to_owned()), ..Flags::default() }
                    .inputs()
                    .map(|inputs| inputs.assessment_date),
                Flags { runner_provider: Some("github".to_owned()), ..Flags::default() }
                    .inputs()
                    .map(|inputs| inputs.assessment_date),
            ],
            expected: [Ok(CalendarDate::parse("2027-01-01")), Ok(Some(today()))],
        );
    }

    #[test]
    fn two_different_dates_or_an_invalid_date_stop_the_check() {
        similar_asserts::assert_eq!(
            actual: [
                Flags {
                    as_of: Some("2026-12-08".to_owned()),
                    runner_as_of: Some("2026-12-09".to_owned()),
                    ..Flags::default()
                }
                .inputs(),
                Flags { as_of: Some("2026-02-30".to_owned()), ..Flags::default() }.inputs(),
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
        let help = |flags: Flags| {
            runner_host_inputs(
                &RunnerInputValues {
                    as_of: flags.as_of.as_ref(),
                    runner_as_of: flags.runner_as_of.as_ref(),
                    runner_provider: None,
                    runner_scope: None,
                    runner_snapshot: None,
                },
                today(),
                &|_| Ok(Vec::new()),
            )
            .err()
            .and_then(|error| error.suggest)
        };
        similar_asserts::assert_eq!(
            actual: [
                help(Flags {
                    as_of: Some("2026-12-08".to_owned()),
                    runner_as_of: Some("2026-12-09".to_owned()),
                    ..Flags::default()
                }),
                help(Flags { as_of: Some("8 December".to_owned()), ..Flags::default() }),
            ],
            expected: [
                Some("pass one date, or the same date to both flags".to_owned()),
                Some("write the date as YYYY-MM-DD".to_owned()),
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
