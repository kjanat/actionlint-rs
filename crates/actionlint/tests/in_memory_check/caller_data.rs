use actionlint::in_memory_check::CheckWithRemoteDataRetrievedByTheCaller;
use actionlint::in_memory_check::RemoteRequest;
use actionlint::in_memory_check::RetrievedCommitOfRevision;
use actionlint::in_memory_check::RetrievedRemoteData;
use actionlint::in_memory_check::RetrievedTextOfFile;
use actionlint::in_memory_check::check_in_memory_files_with_remote_data_retrieved_by_the_caller;
use actionlint_diagnostics::IncompletenessNote;
use indoc::indoc;

use crate::file;

const NOT_RETRIEVED_BY_THE_CALLER: &str = "the caller has not retrieved it";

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
        NOT_RETRIEVED_BY_THE_CALLER,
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
fn the_check_asks_for_the_commit_then_for_the_manifest_and_then_checks_the_call() {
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
            "\"actions/checkout@v4\": not checked (retrieval failed: the request failed: {NOT_RETRIEVED_BY_THE_CALLER})"
        )]
    );

    let with_the_commit = check([commit_of_checkout_v4_is_known()]);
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
        actual: rules_and_codes(&with_the_manifest),
        expected: [("unknown-input", "input-not-declared-by-action")]
    );
}

#[test]
fn a_revision_the_caller_found_missing_or_failed_to_retrieve_is_asked_for_no_more() {
    let revision_not_found = check([commit_of_checkout_v4(
        RetrievedCommitOfRevision::RevisionNotFound,
    )]);
    similar_asserts::assert_eq!(actual: revision_not_found.unanswered_remote_requests, expected: []);
    similar_asserts::assert_eq!(
        actual: reasons_for_incompleteness(&revision_not_found),
        expected: [
            "\"actions/checkout@v4\": not checked (no action or workflow at its ref)"
        ]
    );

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
fn after_a_missing_action_yml_the_check_asks_for_action_yaml_and_a_failed_retrieval_ends_the_asking()
 {
    let action_yml_not_found = check([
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

    let retrieval_failed = check([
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
