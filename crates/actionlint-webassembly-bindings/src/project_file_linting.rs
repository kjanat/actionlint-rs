use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::path::Path;
use std::rc::Rc;

use actionlint::diagnostic::IncompletenessNote as CompletenessNote;
use actionlint::{
    CalendarDate, CheckedProject, CommitId, CommittedFileLocation, InMemoryCheckError,
    InMemoryFile, RemoteFileCachePolicy, RemoteFileContent, RemoteRepositoryFiles,
    RemoteRetrievalFailure, RemoteRevision, RevisionResolution, check_in_memory_files_assessed_on,
};

use crate::lint_result::{
    ColumnUnitName, IncompletenessNote, LintResult, ProjectFile, RemoteRequest,
    RetrievedCommitOfRevision, RetrievedRemoteData, RetrievedTextOfFile, lint_diagnostic,
    rule_defect_report, source_location,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectFileLintError {
    Check(InMemoryCheckError),
}

impl fmt::Display for ProjectFileLintError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Check(error) => error.fmt(formatter),
        }
    }
}

impl ProjectFileLintError {
    pub fn help(&self) -> Option<&'static str> {
        match self {
            Self::Check(error) => error.help(),
        }
    }
}

impl Error for ProjectFileLintError {}

const NOT_RETRIEVED_BY_THE_CALLER_OF_LINT_FILES: &str =
    "the caller of lintFiles has not retrieved it";

pub type RetrievedRemoteDataByRequest = BTreeMap<RemoteRequest, RetrievedRemoteData>;

/// Answers the check from the data its caller retrieved, and records each question that has no
/// answer. The browser reads the network through asynchronous calls only, so the caller retrieves
/// the recorded questions and checks again.
pub struct RemoteDataRetrievedByTheCaller {
    retrieved: Rc<RetrievedRemoteDataByRequest>,
    unanswered: Rc<RefCell<BTreeSet<RemoteRequest>>>,
    unanswered_detail: &'static str,
}

impl RemoteDataRetrievedByTheCaller {
    pub fn new(
        retrieved: Rc<RetrievedRemoteDataByRequest>,
        unanswered: Rc<RefCell<BTreeSet<RemoteRequest>>>,
        unanswered_detail: &'static str,
    ) -> Self {
        Self {
            retrieved,
            unanswered,
            unanswered_detail,
        }
    }

    fn unanswered(&self, request: RemoteRequest) -> RemoteRetrievalFailure {
        self.unanswered.borrow_mut().insert(request);
        RemoteRetrievalFailure::Transport {
            detail: self.unanswered_detail.to_owned(),
        }
    }
}

impl RemoteRepositoryFiles for RemoteDataRetrievedByTheCaller {
    fn resolve_revision(
        &self,
        revision: &RemoteRevision,
    ) -> Result<RevisionResolution, RemoteRetrievalFailure> {
        if let Some(commit) = CommitId::parse(&revision.git_ref) {
            return Ok(RevisionResolution::Commit(commit));
        }
        let request = RemoteRequest::CommitOfRevision {
            owner: revision.repository.owner.clone(),
            repository: revision.repository.name.clone(),
            git_ref: revision.git_ref.clone(),
        };
        match self.retrieved.get(&request) {
            Some(RetrievedRemoteData::CommitOfRevision { retrieved, .. }) => match retrieved {
                RetrievedCommitOfRevision::Commit { commit } => CommitId::parse(commit)
                    .map(RevisionResolution::Commit)
                    .ok_or(RemoteRetrievalFailure::AnswerIsNotACommitId),
                RetrievedCommitOfRevision::RevisionNotFound => {
                    Ok(RevisionResolution::RevisionNotFound)
                }
                RetrievedCommitOfRevision::RetrievalFailed { detail } => {
                    Err(RemoteRetrievalFailure::Transport {
                        detail: detail.clone(),
                    })
                }
            },
            Some(RetrievedRemoteData::TextOfFile { .. }) | None => Err(self.unanswered(request)),
        }
    }

    fn fetch_file(
        &self,
        location: &CommittedFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
        let request = RemoteRequest::TextOfFile {
            owner: location.commit.repository.owner.clone(),
            repository: location.commit.repository.name.clone(),
            commit: location.commit.commit.as_str().to_owned(),
            path: location.path.clone(),
        };
        match self.retrieved.get(&request) {
            Some(RetrievedRemoteData::TextOfFile { retrieved, .. }) => match retrieved {
                RetrievedTextOfFile::Text { text } => Ok(RemoteFileContent::Found(text.clone())),
                RetrievedTextOfFile::FileNotFound => Ok(RemoteFileContent::NotFound),
                RetrievedTextOfFile::RetrievalFailed { detail } => {
                    Err(RemoteRetrievalFailure::Transport {
                        detail: detail.clone(),
                    })
                }
            },
            Some(RetrievedRemoteData::CommitOfRevision { .. }) | None => {
                Err(self.unanswered(request))
            }
        }
    }
}

fn in_memory_file(file: &ProjectFile) -> InMemoryFile {
    InMemoryFile {
        path: file.path.clone(),
        text: file.text.clone(),
    }
}

fn lint_result(
    checked: &[CheckedProject],
    unanswered_remote_requests: Vec<RemoteRequest>,
) -> LintResult {
    let mut incompleteness: Vec<IncompletenessNote> = checked
        .iter()
        .flat_map(|checked| {
            checked
                .analysis
                .completeness
                .notes()
                .into_iter()
                .map(|note| match note {
                    CompletenessNote::Reason { reason, locations } => {
                        IncompletenessNote::AnalysisIncomplete {
                            reason: reason.to_owned(),
                            locations: locations
                                .iter()
                                .map(|location| source_location(&checked.project, *location))
                                .collect(),
                        }
                    }
                    CompletenessNote::Unevaluated {
                        rules,
                        reason,
                        locations,
                    } => IncompletenessNote::Unevaluated {
                        rules: rules.iter().map(ToString::to_string).collect(),
                        reason: reason.to_string(),
                        locations: locations
                            .iter()
                            .map(|location| source_location(&checked.project, *location))
                            .collect(),
                    },
                })
                .collect::<Vec<_>>()
        })
        .collect();
    incompleteness.extend(
        checked
            .iter()
            .flat_map(|project| &project.unavailable_plugins)
            .map(|plugin| IncompletenessNote::PluginNotAvailableHere {
                plugin: plugin.to_string(),
            }),
    );
    LintResult {
        column_unit: ColumnUnitName::Utf16CodeUnits,
        complete: incompleteness.is_empty(),
        incompleteness,
        diagnostics: checked
            .iter()
            .flat_map(|project| {
                project
                    .analysis
                    .diagnostics
                    .iter()
                    .map(|diagnostic| lint_diagnostic(&project.project, diagnostic))
            })
            .collect(),
        rule_defects: checked
            .iter()
            .flat_map(|project| project.analysis.rule_defects.iter().map(rule_defect_report))
            .collect(),
        unanswered_remote_requests,
    }
}

/// A JavaScript `Date` gives its UTC year, its month from 0 and its day of the month, and an
/// invalid `Date` gives `NaN`, which reaches Rust as 0.
pub fn calendar_date_of_utc_fields(
    year: u32,
    month_from_zero: u32,
    day: u32,
) -> Option<CalendarDate> {
    let month = month_from_zero.checked_add(1)?;
    CalendarDate::parse(&format!("{year:04}-{month:02}-{day:02}"))
}

pub fn lint_project_files(
    files: &[ProjectFile],
    configuration: Option<&ProjectFile>,
    retrieved: &[RetrievedRemoteData],
    assessment_date: Option<CalendarDate>,
) -> Result<LintResult, ProjectFileLintError> {
    let files: Vec<InMemoryFile> = files.iter().map(in_memory_file).collect();
    let configuration = configuration.map(in_memory_file);
    let retrieved: Rc<RetrievedRemoteDataByRequest> = Rc::new(
        retrieved
            .iter()
            .map(|data| (data.request(), data.clone()))
            .collect(),
    );
    let unanswered = Rc::new(RefCell::new(BTreeSet::new()));
    let remote_files = |_policy: RemoteFileCachePolicy,
                        _cache_directory: &Path|
     -> Box<dyn RemoteRepositoryFiles> {
        Box::new(RemoteDataRetrievedByTheCaller::new(
            Rc::clone(&retrieved),
            Rc::clone(&unanswered),
            NOT_RETRIEVED_BY_THE_CALLER_OF_LINT_FILES,
        ))
    };
    let checked = check_in_memory_files_assessed_on(
        &files,
        configuration.as_ref(),
        &remote_files,
        assessment_date,
    )
    .map_err(ProjectFileLintError::Check)?;
    let unanswered_remote_requests = unanswered.borrow().iter().cloned().collect();
    Ok(lint_result(&checked, unanswered_remote_requests))
}

#[cfg(test)]
mod tests {
    use super::*;
    use indoc::indoc;

    fn file(path: &str, text: &str) -> ProjectFile {
        ProjectFile {
            path: path.to_owned(),
            text: text.to_owned(),
        }
    }

    const WORKFLOW: &str = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v4
              - uses: ./actions/setup
                with:
                  version: 1
    "#};

    const ACTION: &str = indoc! {r#"
        name: Setup
        description: Set up
        runs:
          using: composite
          steps:
            - run: echo setup
              shell: bash
    "#};

    const WORKFLOW_WITH_A_RETIRED_RUNNER_AND_NODE_RELEASE: &str = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          build:
            runs-on: [self-hosted, linux, arm]
            steps:
              - uses: actions/setup-node@v4
                with:
                  node-version: 16
    "#};

    #[test]
    fn a_date_of_the_host_lets_runner_support_and_runtime_lifecycle_report() {
        let rules_on = |assessment_date: Option<CalendarDate>| {
            let result = lint_project_files(
                &[file(
                    ".github/workflows/ci.yml",
                    WORKFLOW_WITH_A_RETIRED_RUNNER_AND_NODE_RELEASE,
                )],
                Some(&file(
                    ".github/actionlint.yaml",
                    "repository: { service: github.com }\n",
                )),
                &[],
                assessment_date,
            )
            .unwrap();
            rules_of(&result)
                .into_iter()
                .filter(|rule| ["runner-support", "runtime-lifecycle"].contains(rule))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        similar_asserts::assert_eq!(
            actual: [rules_on(CalendarDate::parse("2026-12-08")), rules_on(None)],
            expected: [
                vec!["runner-support".to_owned(), "runtime-lifecycle".to_owned()],
                Vec::new(),
            ]
        );
    }

    #[test]
    fn the_utc_fields_of_a_javascript_date_give_its_calendar_date_and_an_invalid_date_none() {
        similar_asserts::assert_eq!(
            actual: [
                calendar_date_of_utc_fields(2026, 11, 8),
                calendar_date_of_utc_fields(2024, 1, 29),
                calendar_date_of_utc_fields(0, 0, 0),
                calendar_date_of_utc_fields(2026, u32::MAX, 1),
            ],
            expected: [
                CalendarDate::parse("2026-12-08"),
                CalendarDate::parse("2024-02-29"),
                None,
                None,
            ]
        );
    }

    fn rules_of(result: &LintResult) -> Vec<&str> {
        result
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.rule.as_str())
            .collect()
    }

    fn places_of_the_analysis_incomplete_notes<'result>(
        result: &'result LintResult,
        text_of_the_file: &'result str,
    ) -> Vec<(Option<&'result str>, &'result str)> {
        result
            .incompleteness
            .iter()
            .filter_map(|note| match note {
                IncompletenessNote::AnalysisIncomplete { locations, .. } => Some(locations),
                IncompletenessNote::Unevaluated { .. }
                | IncompletenessNote::PluginNotAvailableHere { .. } => None,
            })
            .flatten()
            .map(|location| {
                (
                    location.file.as_deref(),
                    &text_of_the_file
                        [location.byte_span.start as usize..location.byte_span.end as usize],
                )
            })
            .collect()
    }

    #[test]
    fn a_workflow_resolves_its_local_action_and_names_its_unresolved_remote_action() {
        let result = lint_project_files(
            &[
                file(".github/workflows/ci.yml", WORKFLOW),
                file("actions/setup/action.yml", ACTION),
            ],
            None,
            &[],
            None,
        )
        .unwrap();
        similar_asserts::assert_eq!(actual: rules_of(&result), expected: ["unknown-input"]);
        similar_asserts::assert_eq!(
            actual: places_of_the_analysis_incomplete_notes(&result, WORKFLOW),
            expected: [(Some(".github/workflows/ci.yml"), "actions/checkout@v4")]
        );
        similar_asserts::assert_eq!(
            actual: result
                .incompleteness
                .iter()
                .filter(|note| !matches!(note, IncompletenessNote::AnalysisIncomplete { .. }))
                .cloned()
                .collect::<Vec<_>>(),
            expected: []
        );
        similar_asserts::assert_eq!(actual: result.complete, expected: false);
        similar_asserts::assert_eq!(
            actual: result.column_unit,
            expected: ColumnUnitName::Utf16CodeUnits
        );
        similar_asserts::assert_eq!(actual: result.rule_defects, expected: []);
    }

    const WORKFLOW_THAT_RUNS_A_REPOSITORY_SCRIPT: &str = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v4
              - run: ./scripts/build.sh
    "#};

    const WORKFLOW_WITHOUT_A_REPOSITORY_SCRIPT: &str = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v4
              - run: echo build
    "#};

    fn unevaluated_rules_with_the_text_under_their_locations<'result>(
        result: &'result LintResult,
        text_of_the_file: &'result str,
    ) -> Vec<(Vec<&'result str>, Vec<&'result str>)> {
        result
            .incompleteness
            .iter()
            .filter_map(|note| match note {
                IncompletenessNote::Unevaluated {
                    rules, locations, ..
                } => Some((
                    rules.iter().map(String::as_str).collect(),
                    locations
                        .iter()
                        .map(|location| {
                            &text_of_the_file
                                [location.byte_span.start as usize..location.byte_span.end as usize]
                        })
                        .collect(),
                )),
                IncompletenessNote::AnalysisIncomplete { .. }
                | IncompletenessNote::PluginNotAvailableHere { .. } => None,
            })
            .collect()
    }

    #[test]
    fn a_repository_script_run_by_a_step_gives_an_executable_bit_note_at_the_script() {
        let result = lint_project_files(
            &[
                file(
                    ".github/workflows/ci.yml",
                    WORKFLOW_THAT_RUNS_A_REPOSITORY_SCRIPT,
                ),
                file("scripts/build.sh", "echo build\n"),
            ],
            None,
            &[],
            None,
        )
        .unwrap();
        similar_asserts::assert_eq!(
            actual: unevaluated_rules_with_the_text_under_their_locations(
                &result,
                WORKFLOW_THAT_RUNS_A_REPOSITORY_SCRIPT
            ),
            expected: [(vec!["executable-bit"], vec!["./scripts/build.sh"])]
        );
    }

    #[test]
    fn a_workflow_without_a_repository_script_gives_no_executable_bit_note() {
        let result = lint_project_files(
            &[file(
                ".github/workflows/ci.yml",
                WORKFLOW_WITHOUT_A_REPOSITORY_SCRIPT,
            )],
            None,
            &[],
            None,
        )
        .unwrap();
        similar_asserts::assert_eq!(
            actual: unevaluated_rules_with_the_text_under_their_locations(
                &result,
                WORKFLOW_WITHOUT_A_REPOSITORY_SCRIPT
            )
            .into_iter()
            .filter(|(rules, _)| rules.contains(&"executable-bit"))
            .collect::<Vec<_>>(),
            expected: []
        );
    }

    #[test]
    fn a_configuration_applies_and_a_configured_plugin_is_a_note() {
        let result = lint_project_files(
            &[
                file(".github/workflows/ci.yml", WORKFLOW),
                file("actions/setup/action.yml", ACTION),
            ],
            Some(&file(
                ".github/actionlint.yml",
                indoc! {r#"
                    lint:
                      rules:
                        disable: [unknown-input]
                    plugins:
                      - name: example
                        component: example.wasm
                "#},
            )),
            &[],
            None,
        )
        .unwrap();
        similar_asserts::assert_eq!(actual: rules_of(&result), expected: Vec::<&str>::new());
        similar_asserts::assert_eq!(
            actual: result.incompleteness.last(),
            expected: Some(&IncompletenessNote::PluginNotAvailableHere {
                plugin: "./example.wasm".to_owned()
            })
        );
    }

    #[test]
    fn invalid_paths_are_errors_with_the_facade_wording() {
        let error = lint_project_files(&[file("/a.yml", "")], None, &[], None).unwrap_err();
        similar_asserts::assert_eq!(
            actual: error.to_string(),
            expected: "file path \"/a.yml\" is invalid: the path starts with \"/\""
        );
        similar_asserts::assert_eq!(
            actual: error.help(),
            expected: Some("give a path relative to the repository root")
        );
        similar_asserts::assert_eq!(actual: lint_project_files(&[], None, &[], None).unwrap().diagnostics, expected: []);
    }
}

#[cfg(test)]
mod remote_data_retrieved_by_the_caller {
    use super::*;
    use indoc::indoc;

    const CHECKOUT_COMMIT: &str = "11d5960a326750d5838078e36cf38b85af677262";

    const WORKFLOW_THAT_CALLS_A_REMOTE_ACTION: &str = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v4
                with:
                  depth: 1
    "#};

    const CHECKOUT_ACTION_MANIFEST: &str = indoc! {r#"
        name: Checkout
        description: Check out a repository
        inputs:
          fetch-depth:
            description: Number of commits to fetch
            default: '1'
        runs:
          using: node24
          main: dist/index.js
    "#};

    fn lint(retrieved: &[RetrievedRemoteData]) -> LintResult {
        lint_project_files(
            &[ProjectFile {
                path: ".github/workflows/ci.yml".to_owned(),
                text: WORKFLOW_THAT_CALLS_A_REMOTE_ACTION.to_owned(),
            }],
            None,
            retrieved,
            None,
        )
        .unwrap()
    }

    fn commit_of_checkout_v4(retrieved: RetrievedCommitOfRevision) -> RetrievedRemoteData {
        RetrievedRemoteData::CommitOfRevision {
            owner: "actions".to_owned(),
            repository: "checkout".to_owned(),
            git_ref: "v4".to_owned(),
            retrieved,
        }
    }

    fn text_of_checkout_file(path: &str, retrieved: RetrievedTextOfFile) -> RetrievedRemoteData {
        RetrievedRemoteData::TextOfFile {
            owner: "actions".to_owned(),
            repository: "checkout".to_owned(),
            commit: CHECKOUT_COMMIT.to_owned(),
            path: path.to_owned(),
            retrieved,
        }
    }

    fn commit_of_checkout_v4_is_known() -> RetrievedRemoteData {
        commit_of_checkout_v4(RetrievedCommitOfRevision::Commit {
            commit: CHECKOUT_COMMIT.to_owned(),
        })
    }

    fn reasons_for_incompleteness(result: &LintResult) -> Vec<&str> {
        result
            .incompleteness
            .iter()
            .filter_map(|note| match note {
                IncompletenessNote::AnalysisIncomplete { reason, .. } => Some(reason.as_str()),
                IncompletenessNote::Unevaluated { .. }
                | IncompletenessNote::PluginNotAvailableHere { .. } => None,
            })
            .collect()
    }

    #[test]
    fn the_check_asks_for_the_commit_then_for_the_manifest_and_then_checks_the_call() {
        let without_answers = lint(&[]);
        similar_asserts::assert_eq!(
            actual: without_answers.unanswered_remote_requests,
            expected: [RemoteRequest::CommitOfRevision {
                owner: "actions".to_owned(),
                repository: "checkout".to_owned(),
                git_ref: "v4".to_owned(),
            }]
        );
        similar_asserts::assert_eq!(actual: without_answers.diagnostics, expected: []);

        let with_the_commit = lint(&[commit_of_checkout_v4_is_known()]);
        similar_asserts::assert_eq!(
            actual: with_the_commit.unanswered_remote_requests,
            expected: [RemoteRequest::TextOfFile {
                owner: "actions".to_owned(),
                repository: "checkout".to_owned(),
                commit: CHECKOUT_COMMIT.to_owned(),
                path: "action.yml".to_owned(),
            }]
        );

        let with_the_manifest = lint(&[
            commit_of_checkout_v4_is_known(),
            text_of_checkout_file(
                "action.yml",
                RetrievedTextOfFile::Text {
                    text: CHECKOUT_ACTION_MANIFEST.to_owned(),
                },
            ),
        ]);
        similar_asserts::assert_eq!(
            actual: with_the_manifest.unanswered_remote_requests,
            expected: []
        );
        similar_asserts::assert_eq!(
            actual: reasons_for_incompleteness(&with_the_manifest),
            expected: Vec::<&str>::new()
        );
        similar_asserts::assert_eq!(
            actual: with_the_manifest
                .diagnostics
                .iter()
                .map(|diagnostic| (diagnostic.rule.as_str(), diagnostic.code.as_str()))
                .collect::<Vec<_>>(),
            expected: [("unknown-input", "input-not-declared-by-action")]
        );
    }

    #[test]
    fn a_revision_the_caller_found_missing_or_failed_to_retrieve_is_asked_for_no_more() {
        let revision_not_found = lint(&[commit_of_checkout_v4(
            RetrievedCommitOfRevision::RevisionNotFound,
        )]);
        similar_asserts::assert_eq!(actual: revision_not_found.unanswered_remote_requests, expected: []);
        similar_asserts::assert_eq!(
            actual: reasons_for_incompleteness(&revision_not_found),
            expected: [
                "\"actions/checkout@v4\": not checked (no action or workflow at its ref)"
            ]
        );

        let retrieval_failed = lint(&[commit_of_checkout_v4(
            RetrievedCommitOfRevision::RetrievalFailed {
                detail: "GitHub answered with status 403".to_owned(),
            },
        )]);
        similar_asserts::assert_eq!(actual: retrieval_failed.unanswered_remote_requests, expected: []);
        similar_asserts::assert_eq!(
            actual: reasons_for_incompleteness(&retrieval_failed),
            expected: [
                "\"actions/checkout@v4\": not checked (retrieval failed: the request failed: GitHub answered with status 403)"
            ]
        );

        let commit_is_no_commit_id =
            lint(&[commit_of_checkout_v4(RetrievedCommitOfRevision::Commit {
                commit: "v4".to_owned(),
            })]);
        similar_asserts::assert_eq!(actual: commit_is_no_commit_id.unanswered_remote_requests, expected: []);
        similar_asserts::assert_eq!(
            actual: reasons_for_incompleteness(&commit_is_no_commit_id),
            expected: [
                "\"actions/checkout@v4\": not checked (retrieval failed: the server answered with an invalid commit id)"
            ]
        );
    }

    #[test]
    fn after_a_missing_action_yml_the_check_asks_for_action_yaml_and_a_failed_retrieval_ends_the_asking()
     {
        let action_yml_not_found = lint(&[
            commit_of_checkout_v4_is_known(),
            text_of_checkout_file("action.yml", RetrievedTextOfFile::FileNotFound),
        ]);
        similar_asserts::assert_eq!(
            actual: action_yml_not_found.unanswered_remote_requests,
            expected: [RemoteRequest::TextOfFile {
                owner: "actions".to_owned(),
                repository: "checkout".to_owned(),
                commit: CHECKOUT_COMMIT.to_owned(),
                path: "action.yaml".to_owned(),
            }]
        );

        let retrieval_failed = lint(&[
            commit_of_checkout_v4_is_known(),
            text_of_checkout_file(
                "action.yml",
                RetrievedTextOfFile::RetrievalFailed {
                    detail: "GitHub answered with status 500".to_owned(),
                },
            ),
        ]);
        similar_asserts::assert_eq!(actual: retrieval_failed.unanswered_remote_requests, expected: []);
        similar_asserts::assert_eq!(
            actual: reasons_for_incompleteness(&retrieval_failed),
            expected: [
                "\"actions/checkout@v4\": not checked (retrieval failed: the request failed: GitHub answered with status 500)"
            ]
        );
    }

    #[test]
    fn a_full_commit_id_as_the_revision_needs_no_request_for_its_commit() {
        let result = lint_project_files(
            &[ProjectFile {
                path: ".github/workflows/ci.yml".to_owned(),
                text: WORKFLOW_THAT_CALLS_A_REMOTE_ACTION
                    .replace("@v4", &format!("@{CHECKOUT_COMMIT}")),
            }],
            None,
            &[],
            None,
        )
        .unwrap();
        similar_asserts::assert_eq!(
            actual: result.unanswered_remote_requests,
            expected: [RemoteRequest::TextOfFile {
                owner: "actions".to_owned(),
                repository: "checkout".to_owned(),
                commit: CHECKOUT_COMMIT.to_owned(),
                path: "action.yml".to_owned(),
            }]
        );
    }
}
