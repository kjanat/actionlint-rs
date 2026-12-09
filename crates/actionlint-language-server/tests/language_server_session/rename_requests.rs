use indoc::indoc;
use serde_json::{Value, json};

use crate::{Editor, position_at, position_of, range_of, text_with_edits_applied, uri_of};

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
            "message": indoc! {r#"
                environment variable name "A=B" contains "="

                help: a name cannot contain "&", "=", U+0020 or U+0009"#}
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
