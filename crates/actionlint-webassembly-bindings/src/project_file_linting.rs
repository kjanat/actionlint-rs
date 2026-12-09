use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::path::Path;
use std::rc::Rc;

use actionlint::builtin_rules::{ExecutableBit, SHELLCHECK_RULE_ID};
use actionlint::diagnostic::IncompletenessNote as CompletenessNote;
use actionlint::rule_api::{InvalidRuleDeclaration, Rule};
use actionlint::{
    CheckedProject, CommitId, CommittedFileLocation, InMemoryCheckError, InMemoryFile,
    RemoteFileCachePolicy, RemoteFileContent, RemoteRepositoryFiles, RemoteRetrievalFailure,
    RemoteRevision, RevisionResolution, builtin_rule_set, check_in_memory_files,
};

use crate::lint_result::{
    ColumnUnitName, IncompletenessNote, LintResult, ProjectFile, RemoteRequest,
    RetrievedCommitOfRevision, RetrievedRemoteData, RetrievedTextOfFile, RuleUnavailabilityReason,
    lint_diagnostic, rule_defect_report, source_location,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectFileLintError {
    Check(InMemoryCheckError),
    InvalidBuiltinRules(InvalidRuleDeclaration),
}

impl fmt::Display for ProjectFileLintError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Check(error) => error.fmt(formatter),
            Self::InvalidBuiltinRules(error) => {
                write!(formatter, "the built-in rules are invalid: {error}")
            }
        }
    }
}

impl ProjectFileLintError {
    pub fn help(&self) -> Option<&'static str> {
        match self {
            Self::Check(error) => error.help(),
            Self::InvalidBuiltinRules(_) => None,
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

fn rule_notes() -> Result<Vec<IncompletenessNote>, ProjectFileLintError> {
    let declarations = builtin_rule_set()
        .map_err(ProjectFileLintError::InvalidBuiltinRules)?
        .declarations();
    let runs = |rule: &str| {
        declarations
            .iter()
            .any(|declaration| declaration.id().as_str() == rule)
    };
    let mut notes = Vec::new();
    if !runs(SHELLCHECK_RULE_ID) {
        notes.push(IncompletenessNote::RuleNotAvailableHere {
            rule: SHELLCHECK_RULE_ID.to_owned(),
            reason: RuleUnavailabilityReason::LinksGplLicensedShellCheck,
        });
    }
    notes.push(IncompletenessNote::RuleLimitedHere {
        rule: ExecutableBit::METADATA.id.to_owned(),
        reason: RuleUnavailabilityReason::NeedsGitFileModes,
    });
    Ok(notes)
}

fn lint_result(
    checked: &[CheckedProject],
    unanswered_remote_requests: Vec<RemoteRequest>,
) -> Result<LintResult, ProjectFileLintError> {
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
                    CompletenessNote::RulesSkipped {
                        rules,
                        reason,
                        locations,
                    } => IncompletenessNote::RuleSkipped {
                        rules: rules.iter().map(ToString::to_string).collect(),
                        reason: reason.to_owned(),
                        locations: locations
                            .iter()
                            .map(|location| source_location(&checked.project, *location))
                            .collect(),
                    },
                })
                .collect::<Vec<_>>()
        })
        .collect();
    incompleteness.extend(rule_notes()?);
    incompleteness.extend(
        checked
            .iter()
            .flat_map(|project| &project.unavailable_plugins)
            .map(|plugin| IncompletenessNote::PluginNotAvailableHere {
                plugin: plugin.to_string(),
            }),
    );
    Ok(LintResult {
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
    })
}

pub fn lint_project_files(
    files: &[ProjectFile],
    configuration: Option<&ProjectFile>,
    retrieved: &[RetrievedRemoteData],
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
    let checked = check_in_memory_files(&files, configuration.as_ref(), &remote_files)
        .map_err(ProjectFileLintError::Check)?;
    let unanswered_remote_requests = unanswered.borrow().iter().cloned().collect();
    lint_result(&checked, unanswered_remote_requests)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint_result::{ByteSpan, SourceLocation, SourcePosition};
    use actionlint::diagnostic::RuleId;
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

    fn rules_of(result: &LintResult) -> Vec<&str> {
        result
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.rule.as_str())
            .collect()
    }

    #[test]
    fn a_workflow_resolves_its_local_action_and_names_what_the_browser_leaves_out() {
        let result = lint_project_files(
            &[
                file(".github/workflows/ci.yml", WORKFLOW),
                file("actions/setup/action.yml", ACTION),
            ],
            None,
            &[],
        )
        .unwrap();
        assert_eq!(rules_of(&result), ["unknown-input"]);
        assert_eq!(result.incompleteness[0], IncompletenessNote::AnalysisIncomplete {
            reason: "\"actions/checkout@v4\" could not be retrieved, so its contract is unknown: the request failed: the caller of lintFiles has not retrieved it".to_owned(),
            locations: vec![SourceLocation {
                file: Some(".github/workflows/ci.yml".to_owned()),
                byte_span: ByteSpan { start: 91, end: 110 },
                start: Some(SourcePosition { line: 7, column: 15 }),
                end: Some(SourcePosition { line: 7, column: 34 }),
            }],
        });
        assert_eq!(
            result.incompleteness.last(),
            Some(&IncompletenessNote::RuleLimitedHere {
                rule: "executable-bit".to_owned(),
                reason: RuleUnavailabilityReason::NeedsGitFileModes
            })
        );
        assert!(!result.complete);
        assert_eq!(result.column_unit, ColumnUnitName::Utf16CodeUnits);
        assert!(result.rule_defects.is_empty());
    }

    #[test]
    fn the_shellcheck_note_follows_the_rules_of_this_build() {
        let shellcheck_runs = builtin_rule_set()
            .unwrap()
            .declarations()
            .iter()
            .any(|declaration| declaration.id() == &RuleId::new(SHELLCHECK_RULE_ID).unwrap());
        let notes = rule_notes().unwrap();
        assert_eq!(
            notes.contains(&IncompletenessNote::RuleNotAvailableHere {
                rule: "shellcheck".to_owned(),
                reason: RuleUnavailabilityReason::LinksGplLicensedShellCheck
            }),
            !shellcheck_runs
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
        )
        .unwrap();
        assert_eq!(rules_of(&result), Vec::<&str>::new());
        assert_eq!(
            result.incompleteness.last(),
            Some(&IncompletenessNote::PluginNotAvailableHere {
                plugin: "./example.wasm".to_owned()
            })
        );
    }

    #[test]
    fn invalid_paths_are_errors_with_the_facade_wording() {
        let error = lint_project_files(&[file("/a.yml", "")], None, &[]).unwrap_err();
        assert_eq!(
            error.to_string(),
            "file path \"/a.yml\" is invalid: the path starts with \"/\""
        );
        assert_eq!(
            error.help(),
            Some("give a path relative to the repository root")
        );
        let invalid_rules = ProjectFileLintError::InvalidBuiltinRules(
            InvalidRuleDeclaration::DuplicateRuleId(RuleId::new("job-id").unwrap()),
        );
        assert_eq!(
            invalid_rules.to_string(),
            "the built-in rules are invalid: rule job-id is declared twice"
        );
        assert_eq!(invalid_rules.help(), None);
        assert_eq!(lint_project_files(&[], None, &[]).unwrap().diagnostics, []);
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
                IncompletenessNote::RuleSkipped { .. }
                | IncompletenessNote::RuleNotAvailableHere { .. }
                | IncompletenessNote::RuleLimitedHere { .. }
                | IncompletenessNote::PluginNotAvailableHere { .. } => None,
            })
            .collect()
    }

    #[test]
    fn the_check_asks_for_the_commit_then_for_the_manifest_and_then_checks_the_call() {
        let without_answers = lint(&[]);
        assert_eq!(
            without_answers.unanswered_remote_requests,
            [RemoteRequest::CommitOfRevision {
                owner: "actions".to_owned(),
                repository: "checkout".to_owned(),
                git_ref: "v4".to_owned(),
            }]
        );
        assert_eq!(without_answers.diagnostics, []);

        let with_the_commit = lint(&[commit_of_checkout_v4_is_known()]);
        assert_eq!(
            with_the_commit.unanswered_remote_requests,
            [RemoteRequest::TextOfFile {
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
        assert_eq!(with_the_manifest.unanswered_remote_requests, []);
        assert_eq!(
            reasons_for_incompleteness(&with_the_manifest),
            Vec::<&str>::new()
        );
        assert_eq!(
            with_the_manifest
                .diagnostics
                .iter()
                .map(|diagnostic| (diagnostic.message.as_str(), diagnostic.help.as_deref()))
                .collect::<Vec<_>>(),
            [(
                r#"input "depth" is not declared by action "actions/checkout@v4""#,
                Some(r#"it accepts "fetch-depth""#)
            )]
        );
    }

    #[test]
    fn a_revision_the_caller_found_missing_or_failed_to_retrieve_is_asked_for_no_more() {
        let revision_not_found = lint(&[commit_of_checkout_v4(
            RetrievedCommitOfRevision::RevisionNotFound,
        )]);
        assert_eq!(revision_not_found.unanswered_remote_requests, []);
        assert_eq!(
            reasons_for_incompleteness(&revision_not_found),
            [
                "\"actions/checkout@v4\" names no action or workflow file at its ref, so its contract is unknown"
            ]
        );

        let retrieval_failed = lint(&[commit_of_checkout_v4(
            RetrievedCommitOfRevision::RetrievalFailed {
                detail: "GitHub answered with status 403".to_owned(),
            },
        )]);
        assert_eq!(retrieval_failed.unanswered_remote_requests, []);
        assert_eq!(
            reasons_for_incompleteness(&retrieval_failed),
            [
                "\"actions/checkout@v4\" could not be retrieved, so its contract is unknown: the request failed: GitHub answered with status 403"
            ]
        );

        let commit_is_no_commit_id =
            lint(&[commit_of_checkout_v4(RetrievedCommitOfRevision::Commit {
                commit: "v4".to_owned(),
            })]);
        assert_eq!(commit_is_no_commit_id.unanswered_remote_requests, []);
        assert_eq!(
            reasons_for_incompleteness(&commit_is_no_commit_id),
            [
                "\"actions/checkout@v4\" could not be retrieved, so its contract is unknown: the server answered with an invalid commit id"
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
        assert_eq!(
            action_yml_not_found.unanswered_remote_requests,
            [RemoteRequest::TextOfFile {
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
        assert_eq!(retrieval_failed.unanswered_remote_requests, []);
        assert_eq!(
            reasons_for_incompleteness(&retrieval_failed),
            [
                "\"actions/checkout@v4\" could not be retrieved, so its contract is unknown: the request failed: GitHub answered with status 500"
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
        )
        .unwrap();
        assert_eq!(
            result.unanswered_remote_requests,
            [RemoteRequest::TextOfFile {
                owner: "actions".to_owned(),
                repository: "checkout".to_owned(),
                commit: CHECKOUT_COMMIT.to_owned(),
                path: "action.yml".to_owned(),
            }]
        );
    }
}
