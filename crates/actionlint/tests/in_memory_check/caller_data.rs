use actionlint::in_memory_check::CheckWithRemoteDataRetrievedByTheCaller;
use actionlint::in_memory_check::RemoteRequest;
use actionlint::in_memory_check::RetrievedCommitOfRevision;
use actionlint::in_memory_check::RetrievedRemoteData;
use actionlint::in_memory_check::RetrievedTextOfFile;
use actionlint::in_memory_check::check_in_memory_files_with_remote_data_retrieved_by_the_caller;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::FixSelection;
use actionlint_diagnostics::IncompletenessNote;
use actionlint_diagnostics::SourceEditability;
use actionlint_diagnostics::apply_text_edits;
use actionlint_diagnostics::plan_fixes;
use indoc::indoc;

use crate::file;

const CALLER_HAS_NOT_RETRIEVED: &str = "the caller has not retrieved it";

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

fn check_of(
    workflow: &str,
    retrieved: impl IntoIterator<Item = RetrievedRemoteData>,
) -> CheckWithRemoteDataRetrievedByTheCaller {
    check_in_memory_files_with_remote_data_retrieved_by_the_caller(
        &[file(".github/workflows/ci.yml", workflow)],
        None,
        retrieved,
        CALLER_HAS_NOT_RETRIEVED,
        None,
    )
    .unwrap()
}

fn check(
    retrieved: impl IntoIterator<Item = RetrievedRemoteData>,
) -> CheckWithRemoteDataRetrievedByTheCaller {
    check_of(WORKFLOW_THAT_CALLS_A_REMOTE_ACTION, retrieved)
}

fn rules_and_codes(check: &CheckWithRemoteDataRetrievedByTheCaller) -> Vec<(&str, &str)> {
    check
        .checked_projects
        .iter()
        .flat_map(|checked| &checked.analysis.diagnostics)
        .map(|diagnostic| (diagnostic.rule().as_str(), diagnostic.code().as_str()))
        .collect()
}

fn commit_of_checkout_v4(retrieved: RetrievedCommitOfRevision) -> RetrievedRemoteData {
    revision("actions", "checkout", "v4", retrieved)
}

fn revision(
    owner: &str,
    repository: &str,
    git_ref: &str,
    retrieved: RetrievedCommitOfRevision,
) -> RetrievedRemoteData {
    RetrievedRemoteData::CommitOfRevision {
        owner: owner.to_owned(),
        repository: repository.to_owned(),
        git_ref: git_ref.to_owned(),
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

fn checkout_v4_commit_answer() -> RetrievedRemoteData {
    commit_of_checkout_v4(RetrievedCommitOfRevision::Commit {
        commit: CHECKOUT_COMMIT.to_owned(),
    })
}

fn reasons_for_incompleteness(check: &CheckWithRemoteDataRetrievedByTheCaller) -> Vec<&str> {
    check
        .checked_projects
        .iter()
        .flat_map(|checked| checked.analysis.completeness.notes())
        .filter_map(|note| match note {
            IncompletenessNote::Reason { reason, .. } => Some(reason),
            IncompletenessNote::Unevaluated { .. } => None,
        })
        .collect()
}

#[test]
fn check_asks_for_commit_then_manifest_then_checks_call() {
    let without_answers = check([]);
    similar_asserts::assert_eq!(
        actual: without_answers.unanswered_remote_requests,
        expected: [RemoteRequest::CommitOfRevision {
            owner: "actions".to_owned(),
            repository: "checkout".to_owned(),
            git_ref: "v4".to_owned(),
        }]
    );
    similar_asserts::assert_eq!(actual: rules_and_codes(&without_answers), expected: []);
    similar_asserts::assert_eq!(
        actual: reasons_for_incompleteness(&without_answers),
        expected: [format!(
            "\"actions/checkout@v4\": not checked (retrieval failed: the request failed: {CALLER_HAS_NOT_RETRIEVED})"
        )]
    );

    let with_the_commit = check([checkout_v4_commit_answer()]);
    similar_asserts::assert_eq!(
        actual: with_the_commit.unanswered_remote_requests,
        expected: [RemoteRequest::TextOfFile {
            owner: "actions".to_owned(),
            repository: "checkout".to_owned(),
            commit: CHECKOUT_COMMIT.to_owned(),
            path: "action.yml".to_owned(),
        }]
    );

    let with_the_manifest = check([
        checkout_v4_commit_answer(),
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
        actual: rules_and_codes(&with_the_manifest),
        expected: [("unknown-input", "input-not-declared-by-action")]
    );
}

#[test]
fn a_missing_revision_needs_evidence_that_the_caller_can_read_the_repository() {
    let missing = commit_of_checkout_v4(RetrievedCommitOfRevision::RevisionNotFound);
    let pending = check([missing.clone()]);
    similar_asserts::assert_eq!(
        actual: pending.unanswered_remote_requests,
        expected: [RemoteRequest::CommitOfRevision {
            owner: "actions".to_owned(),
            repository: "checkout".to_owned(),
            git_ref: "HEAD".to_owned(),
        }]
    );
    assert!(rules_and_codes(&pending).is_empty());
    let revision_not_found = check([
        missing,
        revision(
            "actions",
            "checkout",
            "HEAD",
            RetrievedCommitOfRevision::Commit {
                commit: CHECKOUT_COMMIT.to_owned(),
            },
        ),
    ]);
    similar_asserts::assert_eq!(actual: revision_not_found.unanswered_remote_requests, expected: []);
    similar_asserts::assert_eq!(
        actual: rules_and_codes(&revision_not_found),
        expected: [("missing-repository-action", "repository-ref-not-found")]
    );
    assert!(reasons_for_incompleteness(&revision_not_found).is_empty());
    assert!(
        revision_not_found.checked_projects[0].analysis.diagnostics[0]
            .fixes()
            .iter()
            .all(|fix| fix.edits()[0].replacement != "v4")
    );
}

#[test]
fn a_failed_revision_lookup_ends_the_asking() {
    let retrieval_failed = check([commit_of_checkout_v4(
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
        check([commit_of_checkout_v4(RetrievedCommitOfRevision::Commit {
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
fn check_asks_for_action_yaml_after_missing_action_yml_and_stops_after_failed_retrieval() {
    let action_yml_not_found = check([
        checkout_v4_commit_answer(),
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

    let retrieval_failed = check([
        checkout_v4_commit_answer(),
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
fn full_commit_id_revision_needs_no_commit_request() {
    let result = check_of(
        &WORKFLOW_THAT_CALLS_A_REMOTE_ACTION.replace("@v4", &format!("@{CHECKOUT_COMMIT}")),
        [],
    );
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

#[test]
fn missing_manifests_and_dockerfiles_need_current_repository_access() {
    let mut answers = vec![checkout_v4_commit_answer()];
    for name in ["action.yml", "action.yaml", "Dockerfile", "dockerfile"] {
        let pending = check(answers.clone());
        assert!(rules_and_codes(&pending).is_empty());
        similar_asserts::assert_eq!(actual: reasons_for_incompleteness(&pending).len(), expected: 1);
        answers.push(text_of_checkout_file(
            name,
            RetrievedTextOfFile::FileNotFound,
        ));
    }
    let pending = check(answers.clone());
    assert!(rules_and_codes(&pending).is_empty());
    similar_asserts::assert_eq!(actual: pending.unanswered_remote_requests, expected: [RemoteRequest::CommitOfRevision {
        owner: "actions".to_owned(), repository: "checkout".to_owned(), git_ref: "HEAD".to_owned()
    }]);
    let inaccessible = check(answers.iter().cloned().chain([revision(
        "actions",
        "checkout",
        "HEAD",
        RetrievedCommitOfRevision::RevisionNotFound,
    )]));
    assert!(rules_and_codes(&inaccessible).is_empty());
    assert!(
        reasons_for_incompleteness(&inaccessible)[0].contains("repository missing or inaccessible")
    );
    answers.push(readable_head("actions", "checkout"));
    let missing = check(answers);
    similar_asserts::assert_eq!(
        actual: rules_and_codes(&missing),
        expected: [("missing-repository-action", "repository-action-not-found")]
    );
    assert!(reasons_for_incompleteness(&missing).is_empty());
}

#[test]
fn the_calling_line_reports_a_missing_action_in_a_remote_composite() {
    let workflow = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v4
    "#};
    let checked = check_of(
        workflow,
        [
            checkout_v4_commit_answer(),
            readable_head("actions", "checkout"),
            text_of_checkout_file(
                "action.yml",
                RetrievedTextOfFile::Text {
                    text: indoc! {r#"
                    name: Checkout
                    description: Check out a repository
                    runs:
                      using: composite
                      steps:
                        - uses: actions/checkout/missing@v4
                "#}
                    .to_owned(),
                },
            ),
        ]
        .into_iter()
        .chain(
            ["action.yml", "action.yaml", "Dockerfile", "dockerfile"].map(|file| {
                text_of_checkout_file(
                    &format!("missing/{file}"),
                    RetrievedTextOfFile::FileNotFound,
                )
            }),
        ),
    );
    similar_asserts::assert_eq!(
        actual: rules_and_codes(&checked),
        expected: [("missing-repository-action", "repository-action-not-found")]
    );
    let project = &checked.checked_projects[0];
    let diagnostic = &project.analysis.diagnostics[0];
    assert!(diagnostic.fails_check());
    let at = diagnostic.origin();
    similar_asserts::assert_eq!(
        actual: project.project.source(at.source).unwrap().slice(at.span),
        expected: Some("actions/checkout@v4")
    );
    similar_asserts::assert_eq!(
        actual: diagnostic.cause(),
        expected: Some("GitHub could not find an action at \"actions/checkout/missing@v4\"")
    );
}

#[test]
fn missing_or_inaccessible_repositories_get_a_note_unless_the_official_name_has_one_correction() {
    for (owner, repository) in [
        ("octo", "checko"),
        ("actions", "setup-nova"),
        ("actions", "checko"),
    ] {
        let workflow = WORKFLOW_THAT_CALLS_A_REMOTE_ACTION
            .replace("actions/checkout", &format!("{owner}/{repository}"));
        let missing = revision(
            owner,
            repository,
            "v4",
            RetrievedCommitOfRevision::RevisionNotFound,
        );
        let failure = check_of(
            &workflow,
            [
                missing.clone(),
                revision(
                    owner,
                    repository,
                    "HEAD",
                    RetrievedCommitOfRevision::RetrievalFailed {
                        detail: "access denied".to_owned(),
                    },
                ),
            ],
        );
        assert!(rules_and_codes(&failure).is_empty());
        assert!(reasons_for_incompleteness(&failure)[0].contains("access denied"));
        let checked = check_of(
            &workflow,
            [
                missing,
                revision(
                    owner,
                    repository,
                    "HEAD",
                    RetrievedCommitOfRevision::RevisionNotFound,
                ),
            ],
        );
        if (owner, repository) == ("actions", "checko") {
            let diagnostic = &checked.checked_projects[0].analysis.diagnostics[0];
            assert!(diagnostic.fails_check());
            assert!(
                diagnostic
                    .message()
                    .contains("Did you mean \"actions/checkout@v4\"?")
            );
            assert!(reasons_for_incompleteness(&checked).is_empty());
        } else {
            assert!(rules_and_codes(&checked).is_empty());
            assert!(
                reasons_for_incompleteness(&checked)[0]
                    .contains("repository missing or inaccessible")
            );
        }
    }
}

fn readable_head(owner: &str, repository: &str) -> RetrievedRemoteData {
    revision(
        owner,
        repository,
        "HEAD",
        RetrievedCommitOfRevision::Commit {
            commit: CHECKOUT_COMMIT.to_owned(),
        },
    )
}

fn missing_action_files(
    owner: &str,
    path: &str,
    git_ref: &str,
) -> impl Iterator<Item = RetrievedRemoteData> {
    let (repository, directory) = path.split_once('/').unwrap_or((path, ""));
    let commit = revision(
        owner,
        repository,
        git_ref,
        RetrievedCommitOfRevision::Commit {
            commit: CHECKOUT_COMMIT.to_owned(),
        },
    );
    let files = ["action.yml", "action.yaml", "Dockerfile", "dockerfile"].map(|file| {
        RetrievedRemoteData::TextOfFile {
            owner: owner.to_owned(),
            repository: repository.to_owned(),
            commit: CHECKOUT_COMMIT.to_owned(),
            path: if directory.is_empty() {
                file.to_owned()
            } else {
                format!("{directory}/{file}")
            },
            retrieved: RetrievedTextOfFile::FileNotFound,
        }
    });
    let head = actionlint::host::CommitId::parse(git_ref)
        .is_none()
        .then(|| readable_head(owner, repository));
    std::iter::once(commit).chain(head).chain(files)
}

#[test]
fn only_a_unique_official_action_typo_gets_a_suggested_edit() {
    for (owner, path, correction) in [
        ("actions", "checko", Some("checkout")),
        ("actions", "cache/restor", Some("cache/restore")),
        ("actions", "cache/Save", Some("cache/save")),
        ("actions", "CACHE/save", None),
        ("actions", "CHECKOUT", None),
        ("actions", "setup-nova", None), // Equally close to setup-java and setup-node.
        ("actions", "unrelated", None),
        ("octo", "checko", None),
    ] {
        let workflow = WORKFLOW_THAT_CALLS_A_REMOTE_ACTION.replace(
            "actions/checkout@v4",
            &format!("'{owner}/{path}@release/v4'"),
        );
        let check = check_of(&workflow, missing_action_files(owner, path, "release/v4"));
        similar_asserts::assert_eq!(
            actual: rules_and_codes(&check),
            expected: [("missing-repository-action", "repository-action-not-found")]
        );
        let fixes = check.checked_projects[0].analysis.diagnostics[0].fixes();
        match correction {
            Some(corrected) => {
                let [fix] = fixes else {
                    panic!("{path}: {fixes:?}")
                };
                similar_asserts::assert_eq!(actual: fix.applicability(), expected: FixApplicability::NeedsReview);
                similar_asserts::assert_eq!(
                    actual: apply_text_edits(&workflow, fix.edits()).unwrap(),
                    expected: workflow.replace(path, corrected)
                );
            }
            None if matches!(path, "CACHE/save" | "CHECKOUT") => {
                assert!(!fixes.is_empty());
                for fix in fixes {
                    similar_asserts::assert_eq!(actual: fix.applicability(), expected: FixApplicability::RequiresChoice);
                    let edited = apply_text_edits(&workflow, fix.edits()).unwrap();
                    assert!(edited.contains(&format!("'{owner}/{path}@v")), "{edited}");
                }
            }
            None => assert!(fixes.is_empty(), "{path}: {fixes:?}"),
        }
    }
}

#[test]
fn a_suggested_action_name_keeps_the_commit_id() {
    let workflow = WORKFLOW_THAT_CALLS_A_REMOTE_ACTION.replace(
        "actions/checkout@v4",
        &format!("\"actions/checko@{CHECKOUT_COMMIT}\""),
    );
    let check = check_of(
        &workflow,
        ["action.yml", "action.yaml", "Dockerfile", "dockerfile"]
            .into_iter()
            .map(|path| RetrievedRemoteData::TextOfFile {
                owner: "actions".to_owned(),
                repository: "checko".to_owned(),
                commit: CHECKOUT_COMMIT.to_owned(),
                path: path.to_owned(),
                retrieved: RetrievedTextOfFile::FileNotFound,
            })
            .chain([revision(
                "actions",
                "checko",
                "HEAD",
                RetrievedCommitOfRevision::RevisionNotFound,
            )]),
    );
    let fix = &check.checked_projects[0].analysis.diagnostics[0].fixes()[0];
    similar_asserts::assert_eq!(
        actual: apply_text_edits(&workflow, fix.edits()).unwrap(),
        expected: workflow.replace("checko@", "checkout@")
    );
}

#[test]
fn a_missing_reusable_workflow_and_an_unsupported_host_are_not_missing_repository_actions() {
    let workflow = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          build:
            uses: actions/checkout/.github/workflows/build.yml@v4
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: https://example.com/actions/checko@v4
    "#};
    let checked = check_of(
        workflow,
        [
            commit_of_checkout_v4(RetrievedCommitOfRevision::RevisionNotFound),
            revision(
                "actions",
                "checkout",
                "HEAD",
                RetrievedCommitOfRevision::Commit {
                    commit: CHECKOUT_COMMIT.to_owned(),
                },
            ),
        ],
    );
    assert!(checked.unanswered_remote_requests.is_empty());
    assert!(
        rules_and_codes(&checked)
            .iter()
            .all(|(rule, _)| *rule != "missing-repository-action")
    );
    assert!(
        reasons_for_incompleteness(&checked)
            .iter()
            .any(|reason| reason.contains("build.yml@v4"))
    );
}

fn unavailable_ref(owner: &str, name: &str, git_ref: &str) -> [RetrievedRemoteData; 2] {
    [
        revision(
            owner,
            name,
            git_ref,
            RetrievedCommitOfRevision::RevisionNotFound,
        ),
        revision(
            owner,
            name,
            "HEAD",
            RetrievedCommitOfRevision::Commit {
                commit: CHECKOUT_COMMIT.to_owned(),
            },
        ),
    ]
}

#[test]
fn missing_action_ref_offers_only_verified_versions_and_edits_only_the_ref() {
    // https://github.com/actions/setup-node/blob/8fccf151e3ba8038c300f83b40c8fd1e94f9c5ce/action.yml (v7).
    for reference in [
        "actions/setup-node@v8",
        "'actions/setup-node@v8'",
        "\"actions/setup-node@v8\"",
    ] {
        let workflow = WORKFLOW_THAT_CALLS_A_REMOTE_ACTION
            .replace("actions/checkout@v4", &format!("{reference} # keep"));
        let check = check_of(&workflow, unavailable_ref("actions", "setup-node", "v8"));
        similar_asserts::assert_eq!(
            actual: rules_and_codes(&check),
            expected: [("missing-repository-action", "repository-ref-not-found")]
        );
        assert!(reasons_for_incompleteness(&check).is_empty());
        let checked = &check.checked_projects[0];
        let finding = &checked.analysis.diagnostics[0];
        let origin = finding.origin();
        similar_asserts::assert_eq!(
            actual: checked
                .project
                .source(origin.source)
                .unwrap()
                .slice(origin.span),
            expected: Some("v8")
        );
        assert!(finding.message().contains("actions/setup-node"));
        assert!(finding.message().contains("v8"));
        assert!(finding.help().unwrap().contains("v7"));
        assert!(finding.fails_check());
        assert!(finding.fixes().len() > 1);
        assert!(
            finding
                .fixes()
                .iter()
                .any(|fix| fix.edits()[0].replacement == "v7")
        );
        for selection in [
            FixSelection::SafeFixes,
            FixSelection::SafeFixesAndFixesThatNeedReview,
        ] {
            let plan = plan_fixes([finding.diagnostic()], selection, |_| {
                SourceEditability::Editable
            });
            assert!(plan.is_empty());
            assert!(plan.skipped.is_empty());
        }
        for fix in finding.fixes() {
            let [edit] = fix.edits() else {
                panic!("{fix:?}")
            };
            similar_asserts::assert_eq!(actual: fix.applicability(), expected: FixApplicability::RequiresChoice);
            similar_asserts::assert_eq!(actual: edit.location, expected: origin);
            assert_ne!(edit.replacement, "v8");
            assert!(finding.help().unwrap().contains(&edit.replacement));
            let edited = apply_text_edits(&workflow, fix.edits()).unwrap();
            similar_asserts::assert_eq!(
                actual: edited,
                expected: workflow.replace("@v8", &format!("@{}", edit.replacement))
            );
        }
    }
}

#[test]
fn an_unindexed_major_ref_keeps_the_spelling_hint_without_an_edit() {
    // v4 is a branch in actions/dependency-review-action. The index covers major tags.
    let repository = "dependancy-review-action";
    let workflow = WORKFLOW_THAT_CALLS_A_REMOTE_ACTION.replace("checkout", repository);
    let check = check_of(
        &workflow,
        ["v4", "HEAD"].map(|git_ref| {
            revision(
                "actions",
                repository,
                git_ref,
                RetrievedCommitOfRevision::RevisionNotFound,
            )
        }),
    );
    similar_asserts::assert_eq!(
        actual: rules_and_codes(&check),
        expected: [("missing-repository-action", "repository-action-not-found")]
    );
    let finding = &check.checked_projects[0].analysis.diagnostics[0];
    assert!(finding.fails_check());
    assert!(
        finding
            .message()
            .contains(r#"Did you mean "actions/dependency-review-action"?"#)
    );
    assert!(finding.fixes().is_empty());
    assert!(reasons_for_incompleteness(&check).is_empty());
}

#[test]
fn versions_must_contain_the_action_in_the_requested_directory() {
    // At v2, cache has action.yml only at its root. At v4 it also has restore/action.yml.
    let workflow = WORKFLOW_THAT_CALLS_A_REMOTE_ACTION
        .replace("actions/checkout@v4", "actions/cache/restore@v2");
    let check = check_of(
        &workflow,
        missing_action_files("actions", "cache/restore", "v2"),
    );
    assert!(reasons_for_incompleteness(&check).is_empty());
    let finding = &check.checked_projects[0].analysis.diagnostics[0];
    similar_asserts::assert_eq!(actual: finding.code().as_str(), expected: "repository-action-not-found");
    assert!(!finding.message().contains("Did you mean"));
    let tags: Vec<_> = finding
        .fixes()
        .iter()
        .map(|fix| fix.edits()[0].replacement.as_str())
        .collect();
    assert!(tags.contains(&"v4"));
    assert!(!tags.contains(&"v1"));
    assert!(!tags.contains(&"v2"));
    let typo = workflow.replace("restore", "restor");
    for (git_ref, corrected) in [("v2", false), ("v4", true)] {
        let workflow = typo.replace("v2", git_ref);
        let check = check_of(
            &workflow,
            missing_action_files("actions", "cache/restor", git_ref),
        );
        let finding = &check.checked_projects[0].analysis.diagnostics[0];
        assert!(finding.fails_check());
        assert!(
            finding
                .message()
                .contains(r#"Did you mean "actions/cache/restore"#)
        );
        let fixes = finding.fixes();
        if corrected {
            similar_asserts::assert_eq!(
                actual: apply_text_edits(&workflow, fixes[0].edits()).unwrap(),
                expected: workflow.replace("restor", "restore")
            );
        } else {
            assert!(fixes.is_empty());
        }
    }
}

#[test]
fn a_missing_ref_never_changes_the_path_or_suggests_another_owners_tags() {
    for (owner, path) in [
        ("octo", "setup-node"),
        ("actions", "cache/restor"),
        ("actions", "checko"),
    ] {
        let workflow = WORKFLOW_THAT_CALLS_A_REMOTE_ACTION
            .replace("actions/checkout@v4", &format!("{owner}/{path}@release/v9"));
        let check = check_of(
            &workflow,
            unavailable_ref(owner, path.split('/').next().unwrap(), "release/v9"),
        );
        let finding = &check.checked_projects[0].analysis.diagnostics[0];
        similar_asserts::assert_eq!(actual: finding.code().as_str(), expected: "repository-ref-not-found");
        assert!(finding.fixes().is_empty());
        assert!(!finding.message().contains("Did you mean"));
        assert!(finding.help().is_none());
    }
}

#[test]
fn a_shared_or_escaped_ref_gets_tag_help_without_an_edit() {
    for reference in [
        r#""actions/setup-node@v\x38""#,
        "&node actions/setup-node@v8\n      - uses: *node",
        "&node actions/setup-node@v8\n        env: {VERSION: *node}",
    ] {
        let workflow =
            WORKFLOW_THAT_CALLS_A_REMOTE_ACTION.replace("actions/checkout@v4", reference);
        let check = check_of(&workflow, unavailable_ref("actions", "setup-node", "v8"));
        let findings = &check.checked_projects[0].analysis.diagnostics;
        assert!(!findings.is_empty(), "{reference}");
        for finding in findings {
            similar_asserts::assert_eq!(actual: finding.code().as_str(), expected: "repository-ref-not-found");
            assert!(finding.help().unwrap().contains("v7"));
            assert!(finding.fixes().is_empty());
        }
    }
}

#[test]
fn no_version_choice_replaces_a_pin_even_when_head_matches_it() {
    let workflow = WORKFLOW_THAT_CALLS_A_REMOTE_ACTION.replace(
        "actions/checkout@v4",
        &format!("actions/cache/restore@{CHECKOUT_COMMIT}"),
    );
    for head in [CHECKOUT_COMMIT, "0000000000000000000000000000000000000000"] {
        let answers =
            missing_action_files("actions", "cache/restore", CHECKOUT_COMMIT).chain([revision(
                "actions",
                "cache",
                "HEAD",
                RetrievedCommitOfRevision::Commit {
                    commit: head.to_owned(),
                },
            )]);
        let check = check_of(&workflow, answers);
        let finding = &check.checked_projects[0].analysis.diagnostics[0];
        similar_asserts::assert_eq!(
            actual: finding.message().contains("commit or action"),
            expected: head != CHECKOUT_COMMIT
        );
        assert!(finding.fixes().is_empty());
        assert!(finding.help().is_none());
    }
}
