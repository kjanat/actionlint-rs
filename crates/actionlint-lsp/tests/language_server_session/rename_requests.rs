use std::path::PathBuf;

use actionlint::ConfigurationChoice;
use indoc::indoc;
use serde_json::Value;
use serde_json::json;

use crate::Editor;
use crate::byte_offset_at;
use crate::position_at;
use crate::position_of;
use crate::range_of;
use crate::text_with_edits_applied;
use crate::uri_of;

const WORKFLOW: &str = ".github/workflows/rename.yml";

const WORKFLOW_WITH_A_JOB_VARIABLE: &str = indoc! {r#"
    on: pull_request
    permissions: {}
    jobs:
      update:
        runs-on: ubuntu-latest
        env:
          HEAD_REF: ${{ github.head_ref }}
        steps:
          - run: echo "updating ${HEAD_REF}"
"#};

fn versioned_edits() -> Value {
    json!({ "workspace": { "workspaceEdit": { "documentChanges": true } } })
}

fn position_inside(text: &str, needle: &str) -> Value {
    position_at(text, crate::offset_of(text, needle) + needle.len())
}

fn rename(editor: &mut Editor, path: &str, position: Value, new_name: &str) -> Value {
    editor.request(
        "textDocument/rename",
        json!({ "textDocument": { "uri": uri_of(path) }, "position": position, "newName": new_name }),
    )
}

fn prepare_rename(editor: &mut Editor, path: &str, position: Value) -> Value {
    editor.request(
        "textDocument/prepareRename",
        json!({ "textDocument": { "uri": uri_of(path) }, "position": position }),
    )
}

#[test]
fn prepare_rename_answers_the_range_and_the_name_of_the_variable_at_the_cursor() {
    let mut editor = Editor::with_capabilities(versioned_edits());
    editor.open(WORKFLOW, 3, WORKFLOW_WITH_A_JOB_VARIABLE);
    let at_the_declaration = position_inside(WORKFLOW_WITH_A_JOB_VARIABLE, "      HEAD_");
    let at_the_read = position_inside(WORKFLOW_WITH_A_JOB_VARIABLE, "${HEAD_");
    similar_asserts::assert_eq!(
        actual: prepare_rename(&mut editor, WORKFLOW, at_the_declaration)["result"].clone(),
        expected: json!({
            "range": range_of(WORKFLOW_WITH_A_JOB_VARIABLE, "HEAD_REF"),
            "placeholder": "HEAD_REF"
        })
    );
    similar_asserts::assert_eq!(
        actual: prepare_rename(&mut editor, WORKFLOW, at_the_read)["result"]["range"]["start"]
            .clone(),
        expected: position_inside(WORKFLOW_WITH_A_JOB_VARIABLE, "updating ${")
    );
}

#[test]
fn a_rename_answers_edits_of_the_open_version_from_the_declaration_and_from_a_read() {
    let mut editor = Editor::with_capabilities(versioned_edits());
    editor.open(WORKFLOW, 3, WORKFLOW_WITH_A_JOB_VARIABLE);
    let renamed_from: Vec<(Value, String)> = ["      HEAD_", "${HEAD_"]
        .into_iter()
        .map(|cursor_after| {
            let position = position_inside(WORKFLOW_WITH_A_JOB_VARIABLE, cursor_after);
            let response = rename(&mut editor, WORKFLOW, position, "SOURCE_BRANCH");
            let change = &response["result"]["documentChanges"][0];
            (
                change["textDocument"].clone(),
                text_with_edits_applied(WORKFLOW_WITH_A_JOB_VARIABLE, &change["edits"]),
            )
        })
        .collect();
    let renamed = (
        json!({ "uri": uri_of(WORKFLOW), "version": 3 }),
        WORKFLOW_WITH_A_JOB_VARIABLE.replace("HEAD_REF", "SOURCE_BRANCH"),
    );
    similar_asserts::assert_eq!(actual: renamed_from, expected: vec![renamed.clone(), renamed]);
}

#[test]
fn a_client_without_document_changes_receives_the_rename_as_changes_by_uri() {
    let mut editor = Editor::in_workspace();
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_A_JOB_VARIABLE);
    let position = position_inside(WORKFLOW_WITH_A_JOB_VARIABLE, "      HEAD_");
    let response = rename(&mut editor, WORKFLOW, position, "BRANCH");
    let changes = response["result"]["changes"].as_object().unwrap();
    similar_asserts::assert_eq!(
        actual: changes
            .iter()
            .map(|(uri, edits)| {
                (uri.clone(), text_with_edits_applied(WORKFLOW_WITH_A_JOB_VARIABLE, edits))
            })
            .collect::<Vec<_>>(),
        expected: vec![(
            uri_of(WORKFLOW),
            WORKFLOW_WITH_A_JOB_VARIABLE.replace("HEAD_REF", "BRANCH")
        )]
    );
}

#[test]
fn a_position_without_a_variable_an_unparsed_document_and_a_closed_document_rename_nothing() {
    let mut editor = Editor::with_capabilities(versioned_edits());
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_A_JOB_VARIABLE);
    let broken = ".github/workflows/broken.yml";
    editor.open(broken, 1, "on: [push\n");
    let start = json!({ "line": 0, "character": 1 });
    similar_asserts::assert_eq!(
        actual: [
            prepare_rename(&mut editor, WORKFLOW, start.clone())["result"].clone(),
            prepare_rename(&mut editor, broken, start.clone())["result"].clone(),
            rename(&mut editor, ".github/workflows/closed.yml", start, "X")["result"].clone(),
        ],
        expected: [Value::Null, Value::Null, Value::Null]
    );
}

#[test]
fn a_refused_rename_is_a_request_failed_error_with_the_refusal_as_its_message() {
    let mut editor = Editor::with_capabilities(versioned_edits());
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_A_JOB_VARIABLE);
    let position = position_inside(WORKFLOW_WITH_A_JOB_VARIABLE, "      HEAD_");
    let response = rename(&mut editor, WORKFLOW, position, "A=B");
    similar_asserts::assert_eq!(
        actual: response["error"].clone(),
        expected: json!({
            "code": -32803,
            "message": r#""A=B" can't be an environment variable name, it contains "=""#
        })
    );
}

#[test]
fn a_rename_in_a_text_with_crlf_line_endings_and_wide_characters_edits_whole_names() {
    let text = concat!(
        "on: push\r\n",
        "permissions: {}\r\n",
        "jobs:\r\n",
        "  test:\r\n",
        "    runs-on: ubuntu-latest\r\n",
        "    env:\r\n",
        "      HEAD_REF: main\r\n",
        "    steps:\r\n",
        "      - run: echo \"é😀 $HEAD_REF\"\r\n",
    );
    let mut editor = Editor::with_capabilities(versioned_edits());
    editor.open(WORKFLOW, 1, text);
    let response = rename(
        &mut editor,
        WORKFLOW,
        position_of(text, "HEAD_REF\""),
        "BRANCH",
    );
    similar_asserts::assert_eq!(
        actual: text_with_edits_applied(text, &response["result"]["documentChanges"][0]["edits"]),
        expected: text.replace("HEAD_REF", "BRANCH")
    );
}

struct SharedRename {
    workflow: &'static str,
    renamed_workflow: &'static str,
    expected: Value,
}

impl SharedRename {
    fn new(workflow: &'static str, renamed_workflow: &'static str, expected: &str) -> Self {
        Self {
            workflow,
            renamed_workflow,
            expected: serde_json::from_str(expected).unwrap(),
        }
    }

    fn text(&self, key: &str) -> &str {
        self.expected[key].as_str().unwrap()
    }

    fn list(&self, key: &str) -> &[Value] {
        self.expected[key].as_array().unwrap()
    }
}

fn shared_renames() -> [SharedRename; 2] {
    [
        SharedRename::new(
            include_str!("../../../../tests/fixtures/rename/environment-variable/workflow.yml"),
            include_str!(
                "../../../../tests/fixtures/rename/environment-variable/renamed-workflow.yml"
            ),
            include_str!("../../../../tests/fixtures/rename/environment-variable/rename.json"),
        ),
        SharedRename::new(
            include_str!("../../../../tests/fixtures/rename/job-id/workflow.yml"),
            include_str!("../../../../tests/fixtures/rename/job-id/renamed-workflow.yml"),
            include_str!("../../../../tests/fixtures/rename/job-id/rename.json"),
        ),
    ]
}

fn edited_byte_spans(text: &str, edits: &Value) -> Vec<Value> {
    edits
        .as_array()
        .unwrap()
        .iter()
        .map(|edit| {
            json!({
                "start": byte_offset_at(text, &edit["range"]["start"]),
                "end": byte_offset_at(text, &edit["range"]["end"])
            })
        })
        .collect()
}

fn assert_answers(editor: &mut Editor, shared: &SharedRename) {
    let path = shared.text("path");
    let positions: Vec<Value> = shared
        .list("cursors")
        .iter()
        .map(|cursor| {
            let offset = usize::try_from(cursor.as_u64().unwrap()).unwrap();
            position_at(shared.workflow, offset)
        })
        .collect();
    for position in &positions {
        let prepared = prepare_rename(editor, path, position.clone());
        similar_asserts::assert_eq!(
            actual: prepared["result"]["placeholder"].clone(),
            expected: shared.expected["name"].clone()
        );
        let response = rename(editor, path, position.clone(), shared.text("newName"));
        let edits = &response["result"]["documentChanges"][0]["edits"];
        similar_asserts::assert_eq!(
            actual: edited_byte_spans(shared.workflow, edits),
            expected: shared.list("editedByteSpans")
        );
        similar_asserts::assert_eq!(
            actual: text_with_edits_applied(shared.workflow, edits),
            expected: shared.renamed_workflow
        );
    }
    for refusal in shared.list("refusals") {
        let new_name = refusal["newName"].as_str().unwrap();
        let statement = refusal["statement"].as_str().unwrap();
        let message = match refusal["help"].as_str() {
            Some(help) => indoc::formatdoc! {"
                {statement}

                help: {help}"},
            None => statement.to_owned(),
        };
        similar_asserts::assert_eq!(
            actual: rename(editor, path, positions[0].clone(), new_name)["error"].clone(),
            expected: json!({ "code": -32803, "message": message })
        );
    }
}

#[test]
fn the_shared_renames_have_the_same_edits_and_refusals_before_any_check_ends() {
    for shared in shared_renames() {
        let path = shared.text("path").to_owned();
        let mut editor = Editor::with_capabilities(versioned_edits());
        editor.open(&path, 1, "on: push\n");
        let pending = editor.snapshots();
        editor.replace_text(&path, 2, shared.workflow);
        assert_answers(&mut editor, &shared);
        similar_asserts::assert_eq!(actual: pending.len(), expected: 1);
    }
}

#[test]
fn a_rename_answers_after_a_failed_check_with_the_text_of_the_latest_edit() {
    for shared in shared_renames() {
        let path = shared.text("path").to_owned();
        let mut editor = Editor::with_capabilities(versioned_edits());
        editor.settings.configuration =
            ConfigurationChoice::UseFile(PathBuf::from("/workspace/missing.yaml"));
        editor.open(&path, 1, shared.renamed_workflow);
        let sent = editor.analyze();
        let check_failed = sent.iter().any(|message| {
            message["method"] == "window/showMessage"
                && message["params"]["message"]
                    .as_str()
                    .is_some_and(|text| text.starts_with("the check failed: "))
        });
        assert!(check_failed, "{sent:?}");
        let stale = position_of(shared.renamed_workflow, shared.text("newName"));
        similar_asserts::assert_eq!(
            actual: prepare_rename(&mut editor, &path, stale)["result"]["placeholder"].clone(),
            expected: shared.expected["newName"].clone()
        );
        editor.replace_text(&path, 2, shared.workflow);
        assert_answers(&mut editor, &shared);
    }
}
