use actionlint_language_server::RELATED_LOCATION_MESSAGE;
use indoc::formatdoc;
use indoc::indoc;
use serde_json::Value;
use serde_json::json;

use crate::Editor;
use crate::Publication;
use crate::disk;
use crate::methods;
use crate::publication;
use crate::publications;
use crate::range_of;
use crate::uri_of;
use crate::whole_document;

const WORKFLOW: &str = ".github/workflows/ci.yml";
const OTHER_WORKFLOW: &str = ".github/workflows/other.yml";

const WORKFLOW_WITH_A_REPOSITORY_URL: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - uses: https://github.com/octo/setup@0123456789abcdef0123456789abcdef01234567
"#};

const REPOSITORY_URL_IN_USES: &str =
    "https://github.com/octo/setup@0123456789abcdef0123456789abcdef01234567";

const WORKFLOW_WITHOUT_FINDINGS: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - run: echo test
"#};

const WORKFLOW_WITH_SWAPPED_ARGUMENTS: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - if: startsWith('refs/tags/', github.ref)
            run: echo tag
"#};

const REPOSITORY_URL: &[&str] = &["repository-url-in-uses"];

fn editor_with_the_published_workflow(capabilities: Value) -> (Editor, Vec<Value>) {
    let mut editor = Editor::with_capabilities(capabilities);
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_A_REPOSITORY_URL);
    let published = editor.analyze();
    (editor, published)
}

#[test]
fn a_change_of_an_unrelated_file_publishes_nothing() {
    let (mut editor, published) = editor_with_the_published_workflow(json!({}));
    similar_asserts::assert_eq!(
        actual: publications(&published),
        expected: vec![publication(WORKFLOW, Some(1), REPOSITORY_URL)]
    );
    editor.disk = disk(&[(OTHER_WORKFLOW, WORKFLOW_WITHOUT_FINDINGS)]);
    editor.file_changed_on_disk(OTHER_WORKFLOW);
    similar_asserts::assert_eq!(actual: editor.analyze(), expected: Vec::<Value>::new());
}

#[test]
fn a_watched_change_without_a_file_path_schedules_no_analysis() {
    let (mut editor, _) = editor_with_the_published_workflow(json!({}));
    editor.notify(
        "workspace/didChangeWatchedFiles",
        json!({ "changes": [{ "uri": "untitled:Untitled-1", "type": 2 }] }),
    );
    similar_asserts::assert_eq!(actual: editor.snapshots().len(), expected: 0);
    editor.notify("workspace/didChangeWatchedFiles", json!({ "changes": [] }));
    similar_asserts::assert_eq!(actual: editor.snapshots().len(), expected: 0);
}

#[test]
fn a_recheck_with_the_same_result_and_version_publishes_nothing() {
    let (mut editor, published) = editor_with_the_published_workflow(
        json!({ "experimental": { "actionlint/analysisNotes": true } }),
    );
    similar_asserts::assert_eq!(
        actual: methods(&published),
        expected: ["textDocument/publishDiagnostics", "actionlint/analysisNotes"]
    );
    editor.file_changed_on_disk(WORKFLOW);
    similar_asserts::assert_eq!(actual: editor.analyze(), expected: Vec::<Value>::new());
    editor.save(WORKFLOW);
    similar_asserts::assert_eq!(actual: editor.analyze(), expected: Vec::<Value>::new());
}

#[test]
fn a_recheck_with_the_same_result_and_a_new_version_publishes_once() {
    let (mut editor, _) = editor_with_the_published_workflow(json!({}));
    editor.replace_text(
        WORKFLOW,
        2,
        &format!("{WORKFLOW_WITH_A_REPOSITORY_URL}# edited\n"),
    );
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(WORKFLOW, Some(2), REPOSITORY_URL)]
    );
    editor.file_changed_on_disk(WORKFLOW);
    similar_asserts::assert_eq!(actual: editor.analyze(), expected: Vec::<Value>::new());
}

#[test]
fn a_changed_result_of_one_file_publishes_that_file_alone() {
    let mut editor = Editor::in_workspace();
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_A_REPOSITORY_URL);
    editor.open(OTHER_WORKFLOW, 1, WORKFLOW_WITH_A_REPOSITORY_URL);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![
            publication(WORKFLOW, Some(1), REPOSITORY_URL),
            publication(OTHER_WORKFLOW, Some(1), REPOSITORY_URL),
        ]
    );
    editor.replace_text(OTHER_WORKFLOW, 2, WORKFLOW_WITHOUT_FINDINGS);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(OTHER_WORKFLOW, None, &[])]
    );
}

#[test]
fn an_analysis_of_a_superseded_revision_publishes_nothing() {
    let mut editor = Editor::in_workspace();
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_A_REPOSITORY_URL);
    let superseded = editor.snapshots();
    editor.replace_text(WORKFLOW, 2, WORKFLOW_WITH_SWAPPED_ARGUMENTS);
    let current = editor.snapshots();
    similar_asserts::assert_eq!(
        actual: editor.complete(&superseded[0]),
        expected: Vec::<Value>::new()
    );
    similar_asserts::assert_eq!(
        actual: publications(&editor.complete(&current[0])),
        expected: vec![publication(
            WORKFLOW,
            Some(2),
            &["literal-searched-for-computed-affix"]
        )]
    );
    similar_asserts::assert_eq!(
        actual: editor.complete(&superseded[0]),
        expected: Vec::<Value>::new()
    );
}

#[test]
fn a_client_that_keeps_diagnostic_data_receives_the_rule_the_statement_and_the_help() {
    let mut editor = Editor::with_capabilities(
        json!({ "textDocument": { "publishDiagnostics": { "dataSupport": true } } }),
    );
    editor.open(
        WORKFLOW,
        1,
        &WORKFLOW_WITH_A_REPOSITORY_URL.replace("github.com", "codeberg.org"),
    );
    let published = editor.analyze();
    let diagnostic = &published[0]["params"]["diagnostics"][0];
    let data = &diagnostic["data"];
    similar_asserts::assert_eq!(actual: &data["rule"], expected: &json!("vendor-lock-in"));
    similar_asserts::assert_eq!(
        actual: diagnostic["message"].as_str().unwrap(),
        expected: formatdoc! {r#"
            {statement}

            help: {help}"#,
            statement = data["statement"].as_str().unwrap(),
            help = data["help"].as_str().unwrap(),
        }
    );
    let (_, published) = editor_with_the_published_workflow(json!({}));
    similar_asserts::assert_eq!(
        actual: published[0]["params"]["diagnostics"][0].get("data"),
        expected: None
    );
}

#[test]
fn a_published_diagnostic_covers_the_text_of_its_finding() {
    let (_, published) = editor_with_the_published_workflow(json!({}));
    let diagnostic = &published[0]["params"]["diagnostics"][0];
    similar_asserts::assert_eq!(
        actual: json!({
            "range": diagnostic["range"],
            "severity": diagnostic["severity"],
            "code": diagnostic["code"],
            "source": diagnostic["source"]
        }),
        expected: json!({
            "range": range_of(WORKFLOW_WITH_A_REPOSITORY_URL, REPOSITORY_URL_IN_USES),
            "severity": 1,
            "code": "repository-url-in-uses",
            "source": "actionlint"
        })
    );
}

fn fix_parts(actions: &Value) -> Vec<Value> {
    actions
        .as_array()
        .into_iter()
        .flatten()
        .map(|action| {
            json!({
                "kind": action["kind"],
                "isPreferred": action["isPreferred"],
                "codes": crate::codes_of(&action["diagnostics"]),
                "edit": action["edit"]
            })
        })
        .collect()
}

const REPOSITORY_WITHOUT_THE_URL: &str = "octo/setup@0123456789abcdef0123456789abcdef01234567";

#[test]
fn a_fix_is_offered_as_changes_by_uri_with_its_kind_and_preference() {
    let (mut editor, _) = editor_with_the_published_workflow(json!({}));
    let finding = range_of(WORKFLOW_WITH_A_REPOSITORY_URL, REPOSITORY_URL_IN_USES);
    let mut changes = serde_json::Map::new();
    changes.insert(
        uri_of(WORKFLOW),
        json!([{ "range": finding, "newText": REPOSITORY_WITHOUT_THE_URL }]),
    );
    similar_asserts::assert_eq!(
        actual: fix_parts(&editor.code_actions(WORKFLOW, finding.clone())),
        expected: vec![json!({
            "kind": "quickfix",
            "isPreferred": true,
            "codes": ["repository-url-in-uses"],
            "edit": { "changes": changes }
        })]
    );
    similar_asserts::assert_eq!(
        actual: editor.code_actions(WORKFLOW, range_of(WORKFLOW_WITH_A_REPOSITORY_URL, "on")),
        expected: json!([])
    );
}

#[test]
fn a_fix_that_needs_review_is_offered_with_its_own_kind_and_without_preference() {
    let mut editor = Editor::in_workspace();
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_SWAPPED_ARGUMENTS);
    editor.analyze();
    let actions = editor.code_actions(WORKFLOW, whole_document(WORKFLOW_WITH_SWAPPED_ARGUMENTS));
    similar_asserts::assert_eq!(
        actual: actions
            .as_array()
            .into_iter()
            .flatten()
            .map(|action| json!([action["kind"], action["isPreferred"]]))
            .collect::<Vec<Value>>(),
        expected: vec![json!(["quickfix.needs-review", false])]
    );
}

#[test]
fn a_fix_carries_the_document_version_when_the_client_supports_document_changes() {
    let (mut editor, _) = editor_with_the_published_workflow(
        json!({ "workspace": { "workspaceEdit": { "documentChanges": true } } }),
    );
    let finding = range_of(WORKFLOW_WITH_A_REPOSITORY_URL, REPOSITORY_URL_IN_USES);
    let actions = editor.code_actions(WORKFLOW, finding.clone());
    similar_asserts::assert_eq!(
        actual: &actions[0]["edit"],
        expected: &json!({ "documentChanges": [{
            "textDocument": { "uri": uri_of(WORKFLOW), "version": 1 },
            "edits": [{ "range": finding, "newText": REPOSITORY_WITHOUT_THE_URL }]
        }] })
    );
}

#[test]
fn a_successful_analysis_after_a_failed_one_publishes_again() {
    let (mut editor, published) = editor_with_the_published_workflow(
        json!({ "experimental": { "actionlint/analysisNotes": true } }),
    );
    let published_before_the_failure = methods(&published);
    editor.disk = disk(&[
        (".git/HEAD", ""),
        (".github/actionlint.yaml/inside", "a directory"),
    ]);
    editor.file_changed_on_disk(".github/actionlint.yaml");
    similar_asserts::assert_eq!(
        actual: methods(&editor.analyze()),
        expected: ["window/logMessage", "window/showMessage"]
    );
    editor.disk = disk(&[(".git/HEAD", "")]);
    editor.file_changed_on_disk(".github/actionlint.yaml");
    let published_after_the_failure = editor.analyze();
    similar_asserts::assert_eq!(
        actual: methods(&published_after_the_failure),
        expected: published_before_the_failure
    );
    similar_asserts::assert_eq!(
        actual: publications(&published_after_the_failure),
        expected: vec![publication(WORKFLOW, Some(1), REPOSITORY_URL)]
    );
    editor.file_changed_on_disk(".github/actionlint.yaml");
    similar_asserts::assert_eq!(actual: editor.analyze(), expected: Vec::<Value>::new());
}

#[test]
fn a_check_that_fails_is_logged_and_shown_with_the_same_words() {
    let mut editor = Editor::in_workspace();
    editor.disk = disk(&[
        (".git/HEAD", ""),
        (".github/actionlint.yaml/inside", "a directory"),
    ]);
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_A_REPOSITORY_URL);
    let sent = editor.analyze();
    similar_asserts::assert_eq!(
        actual: sent
            .iter()
            .map(|message| json!([message["method"], message["params"]["type"]]))
            .collect::<Vec<Value>>(),
        expected: vec![json!(["window/logMessage", 1]), json!(["window/showMessage", 1])]
    );
    similar_asserts::assert_eq!(
        actual: &sent[0]["params"]["message"],
        expected: &sent[1]["params"]["message"]
    );
    similar_asserts::assert_eq!(
        actual: publications(&sent),
        expected: Vec::<Publication>::new()
    );
}

const WORKFLOW_WITH_A_STEP_LOCAL_ENV_REFERENCE: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - run: echo hi
            env:
              FILE: artifact.txt
          - name: Show ${{ env.FILE }}
            run: echo shown
"#};

fn related_information_of_the_first_finding(capabilities: Value) -> Value {
    let mut editor = Editor::with_capabilities(capabilities);
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_A_STEP_LOCAL_ENV_REFERENCE);
    editor
        .analyze()
        .iter()
        .flat_map(|message| {
            message["params"]["diagnostics"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .find(|diagnostic| diagnostic["code"] == "env-declared-only-by-an-earlier-step")
        .and_then(|diagnostic| diagnostic.get("relatedInformation").cloned())
        .unwrap_or(Value::Null)
}

#[test]
fn a_client_that_shows_related_information_receives_the_related_locations_of_a_finding() {
    similar_asserts::assert_eq!(
        actual: related_information_of_the_first_finding(
            json!({ "textDocument": { "publishDiagnostics": { "relatedInformation": true } } })
        ),
        expected: json!([{
            "location": {
                "uri": uri_of(WORKFLOW),
                "range": range_of(WORKFLOW_WITH_A_STEP_LOCAL_ENV_REFERENCE, "FILE: artifact.txt")
            },
            "message": RELATED_LOCATION_MESSAGE
        }])
    );
    similar_asserts::assert_eq!(
        actual: related_information_of_the_first_finding(json!({})),
        expected: Value::Null
    );
}

const DEPRECATED_RUNTIME_ACTION: &str = indoc! {r#"
    name: Old
    description: Runs on an old runtime
    runs:
      using: node20
      main: index.js
"#};

const WORKFLOW_WITH_AN_UNUSED_SUPPRESSION: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test: # actionlint:ignore job-id
        runs-on: ubuntu-latest
        steps:
          - run: echo test
"#};

fn codes_and_tags(capabilities: Value) -> Vec<Value> {
    let mut editor = Editor::with_capabilities(capabilities);
    editor.disk = disk(&[("actions/old/index.js", "")]);
    editor.open("actions/old/action.yml", 1, DEPRECATED_RUNTIME_ACTION);
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_AN_UNUSED_SUPPRESSION);
    editor
        .analyze()
        .iter()
        .flat_map(|message| {
            message["params"]["diagnostics"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .map(|diagnostic| json!([diagnostic["code"], diagnostic.get("tags")]))
        .collect()
}

#[test]
fn deprecated_and_unused_findings_carry_the_tags_the_client_shows() {
    similar_asserts::assert_eq!(
        actual: codes_and_tags(
            json!({ "textDocument": { "publishDiagnostics": { "tagSupport": { "valueSet": [1, 2] } } } })
        ),
        expected: vec![
            json!(["unused-suppression-selector", [1]]),
            json!(["runtime-replaced-by-node24", [2]]),
        ]
    );
    similar_asserts::assert_eq!(
        actual: codes_and_tags(
            json!({ "textDocument": { "publishDiagnostics": { "tagSupport": { "valueSet": [2] } } } })
        ),
        expected: vec![
            json!(["unused-suppression-selector", null]),
            json!(["runtime-replaced-by-node24", [2]]),
        ]
    );
    similar_asserts::assert_eq!(
        actual: codes_and_tags(json!({})),
        expected: vec![
            json!(["unused-suppression-selector", null]),
            json!(["runtime-replaced-by-node24", null]),
        ]
    );
}
