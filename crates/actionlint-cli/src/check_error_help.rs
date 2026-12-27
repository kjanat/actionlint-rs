use actionlint::CheckError;
use actionlint::EnforcedLifecyclePolicyError;
use actionlint::EnforcedLifecyclePolicyProblem;
use actionlint::configuration::RunnerSnapshotProblem;

/// What to do about a check that stopped, in the words of the command's flags.
pub fn check_error_help(error: &CheckError) -> Option<&'static str> {
    match error {
        CheckError::NoCacheDirectory => {
            Some("pass --cache-directory or set network.cache-directory")
        }
        CheckError::RunnerSnapshot(problem) => Some(runner_snapshot_problem_help(problem)),
        CheckError::NoRunnerProviderForTarget { .. } => Some("pass --runner-target github"),
        CheckError::InvalidBuiltinRules(_)
        | CheckError::InvalidPolicyIdentifier(_)
        | CheckError::Discovery(_)
        | CheckError::Resolution(_)
        | CheckError::PluginResolution(_)
        | CheckError::PluginLoad(_)
        | CheckError::Configuration(_)
        | CheckError::Cancelled(_) => None,
    }
}

fn runner_snapshot_problem_help(problem: &RunnerSnapshotProblem) -> &'static str {
    match problem {
        RunnerSnapshotProblem::ScopeMismatch { .. } => {
            "pass the scope of the snapshot with --runner-scope, or record the snapshot for this scope"
        }
        RunnerSnapshotProblem::InvalidFreshness { .. }
        | RunnerSnapshotProblem::InvalidSupportCatalogFreshness { .. } => {
            "use fresh, stale or missing"
        }
        RunnerSnapshotProblem::Undecodable { .. }
        | RunnerSnapshotProblem::MissingRunners
        | RunnerSnapshotProblem::EmptyOrDuplicateRunnerName { .. }
        | RunnerSnapshotProblem::InvalidRunnerHosting { .. }
        | RunnerSnapshotProblem::InvalidRunnerOperatingSystem { .. }
        | RunnerSnapshotProblem::InvalidRunnerCaseSensitivity { .. }
        | RunnerSnapshotProblem::EmptyRunnerLabel { .. }
        | RunnerSnapshotProblem::InvalidSupportCatalogIdentity
        | RunnerSnapshotProblem::InvalidSupportPolicy { .. } => {
            "fix the file passed with --runner-snapshot"
        }
    }
}

/// The message of the Go implementation for an address without a cached copy names the flag.
///
/// - [`session.go`, lines 75 to 81][go-missing]
///
/// [go-missing]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/integrations/network/session.go#L75-L81
pub fn enforced_policy_error_message(error: &EnforcedLifecyclePolicyError) -> String {
    if matches!(
        error.problem,
        EnforcedLifecyclePolicyProblem::NotCachedWhileOffline(_)
    ) {
        format!("{error} by --offline")
    } else {
        error.to_string()
    }
}

#[cfg(test)]
mod tests {
    use actionlint::configuration::JsonKind;
    use actionlint::configuration::JsonShapeProblem;
    use actionlint::configuration::RunnerSnapshotPart;
    use actionlint::configuration::RunnerSupportPolicyDefect;

    use super::*;

    #[test]
    fn missing_cache_directory_and_providerless_target_name_flag_to_pass() {
        similar_asserts::assert_eq!(
            actual: [
                CheckError::NoCacheDirectory,
                CheckError::NoRunnerProviderForTarget {
                    target: "custom".to_owned(),
                },
            ]
            .map(|error| check_error_help(&error)),
            expected: [
                Some("pass --cache-directory or set network.cache-directory"),
                Some("pass --runner-target github"),
            ],
        );
    }

    #[test]
    fn every_runner_snapshot_problem_has_a_help_text() {
        let policy =
            |defect: RunnerSupportPolicyDefect| RunnerSnapshotProblem::InvalidSupportPolicy {
                policy: "gpu-support".to_owned(),
                defect,
            };
        let fix_snapshot_file = Some("fix the file passed with --runner-snapshot");
        let cases = [
            (
                RunnerSnapshotProblem::Undecodable {
                    part: RunnerSnapshotPart::Snapshot,
                    problem: JsonShapeProblem::Syntax("EOF while parsing an object".to_owned()),
                },
                fix_snapshot_file,
            ),
            (
                RunnerSnapshotProblem::Undecodable {
                    part: RunnerSnapshotPart::Inventory,
                    problem: JsonShapeProblem::WrongType {
                        path: String::new(),
                        found: JsonKind::Number,
                        expected: JsonKind::Object,
                    },
                },
                fix_snapshot_file,
            ),
            (
                RunnerSnapshotProblem::Undecodable {
                    part: RunnerSnapshotPart::Inventory,
                    problem: JsonShapeProblem::WrongType {
                        path: "runners[0].labels[1]".to_owned(),
                        found: JsonKind::Null,
                        expected: JsonKind::Text,
                    },
                },
                fix_snapshot_file,
            ),
            (
                RunnerSnapshotProblem::Undecodable {
                    part: RunnerSnapshotPart::Snapshot,
                    problem: JsonShapeProblem::WrongType {
                        path: "complete".to_owned(),
                        found: JsonKind::List,
                        expected: JsonKind::Boolean,
                    },
                },
                fix_snapshot_file,
            ),
            (
                RunnerSnapshotProblem::Undecodable {
                    part: RunnerSnapshotPart::Snapshot,
                    problem: JsonShapeProblem::UnknownMember {
                        path: "extra".to_owned(),
                    },
                },
                fix_snapshot_file,
            ),
            (
                RunnerSnapshotProblem::Undecodable {
                    part: RunnerSnapshotPart::Inventory,
                    problem: JsonShapeProblem::RepeatedMember {
                        path: "support.policies[0].id".to_owned(),
                    },
                },
                fix_snapshot_file,
            ),
            (
                RunnerSnapshotProblem::InvalidFreshness {
                    freshness: "old".to_owned(),
                },
                Some("use fresh, stale or missing"),
            ),
            (
                RunnerSnapshotProblem::ScopeMismatch {
                    snapshot_scope: "octo-org/example".to_owned(),
                    requested_scope: "repo".to_owned(),
                },
                Some(
                    "pass the scope of the snapshot with --runner-scope, or record the snapshot for this scope",
                ),
            ),
            (RunnerSnapshotProblem::MissingRunners, fix_snapshot_file),
            (
                RunnerSnapshotProblem::EmptyOrDuplicateRunnerName {
                    name: "builder".to_owned(),
                },
                fix_snapshot_file,
            ),
            (
                RunnerSnapshotProblem::InvalidRunnerHosting {
                    runner: "builder".to_owned(),
                    hosting: "cloud".to_owned(),
                },
                fix_snapshot_file,
            ),
            (
                RunnerSnapshotProblem::InvalidRunnerOperatingSystem {
                    runner: "builder".to_owned(),
                    operating_system: "freebsd".to_owned(),
                },
                fix_snapshot_file,
            ),
            (
                RunnerSnapshotProblem::InvalidRunnerCaseSensitivity {
                    runner: "builder".to_owned(),
                    case_sensitivity: "mixed".to_owned(),
                },
                fix_snapshot_file,
            ),
            (
                RunnerSnapshotProblem::EmptyRunnerLabel {
                    runner: "builder".to_owned(),
                },
                fix_snapshot_file,
            ),
            (
                RunnerSnapshotProblem::InvalidSupportCatalogIdentity,
                fix_snapshot_file,
            ),
            (
                RunnerSnapshotProblem::InvalidSupportCatalogFreshness {
                    freshness: "old".to_owned(),
                },
                Some("use fresh, stale or missing"),
            ),
            (
                policy(RunnerSupportPolicyDefect::InvalidIdentifierOrDescription),
                fix_snapshot_file,
            ),
            (
                policy(RunnerSupportPolicyDefect::InvalidUrl),
                fix_snapshot_file,
            ),
            (
                policy(RunnerSupportPolicyDefect::InvalidServiceKind),
                fix_snapshot_file,
            ),
            (
                policy(RunnerSupportPolicyDefect::VersionBoundsWithoutEnterpriseServer),
                fix_snapshot_file,
            ),
            (
                policy(RunnerSupportPolicyDefect::InvalidServiceVersion),
                fix_snapshot_file,
            ),
            (
                policy(RunnerSupportPolicyDefect::EmptyVersionRange),
                fix_snapshot_file,
            ),
            (
                policy(RunnerSupportPolicyDefect::TooManyEntries),
                fix_snapshot_file,
            ),
            (
                policy(RunnerSupportPolicyDefect::InvalidHosting),
                fix_snapshot_file,
            ),
            (
                policy(RunnerSupportPolicyDefect::InvalidOperatingSystem),
                fix_snapshot_file,
            ),
            (
                policy(RunnerSupportPolicyDefect::InvalidArchitecture),
                fix_snapshot_file,
            ),
            (
                policy(RunnerSupportPolicyDefect::InvalidInitialState),
                fix_snapshot_file,
            ),
            (
                policy(RunnerSupportPolicyDefect::InvalidChange),
                fix_snapshot_file,
            ),
        ];
        for (problem, help) in cases {
            let error = CheckError::RunnerSnapshot(problem);
            similar_asserts::assert_eq!(
                actual: check_error_help(&error),
                expected: help,
                "{error:?}"
            );
        }
    }

    #[test]
    fn uncached_policy_names_offline_flag_and_other_problems_do_not() {
        let message = |problem| {
            enforced_policy_error_message(&EnforcedLifecyclePolicyError {
                address: "https://example.org/missing.yml?ref=main".to_owned(),
                problem,
            })
        };
        similar_asserts::assert_eq!(
            actual: [
                message(EnforcedLifecyclePolicyProblem::NotCachedWhileOffline(
                    "https://example.org/missing.yml".to_owned(),
                )),
                message(EnforcedLifecyclePolicyProblem::DownloadStatus(404)),
            ],
            expected: [
                "https://example.org/missing.yml is not cached: network access is disabled by --offline",
                "https://example.org/missing.yml?ref=main: the enforced lifecycle policy download returned HTTP 404",
            ],
        );
    }
}
