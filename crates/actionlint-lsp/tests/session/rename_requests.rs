use indoc::indoc;
use serde_json::Value;
use serde_json::json;

use crate::Editor;
use crate::offset_of;
use crate::position_at;
use crate::range_of;
use crate::text_with_edits_applied;
use crate::uri_of;

const WORKFLOW: &str = ".github/workflows/rename.yml";

const WORKFLOW_WITH_TWO_JOBS: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        outputs:
          version: ${{ steps.read.outputs.version }}
        steps:
          - id: read
            run: echo "version=1" >> "$GITHUB_OUTPUT"
      publish:
        needs: build
        runs-on: ubuntu-latest
        steps:
          - run: echo "${{ needs.build.outputs.version }}"
"#};

fn versioned_edits() -> Value {
    json!({ "workspace": { "workspaceEdit": { "documentChanges": true } } })
}

fn position_inside(text: &str, needle: &str) -> Value {
    position_at(text, offset_of(text, needle) + needle.len())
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
fn prepare_rename_answers_the_range_and_the_id_of_the_job_at_the_cursor() {
    let mut editor = Editor::with_capabilities(versioned_edits());
    editor.open(WORKFLOW, 3, WORKFLOW_WITH_TWO_JOBS);
    let at_the_key = position_inside(WORKFLOW_WITH_TWO_JOBS, "  bu");
    let at_the_needs = position_inside(WORKFLOW_WITH_TWO_JOBS, "needs: bu");
    similar_asserts::assert_eq!(
        actual: prepare_rename(&mut editor, WORKFLOW, at_the_key)["result"].clone(),
        expected: json!({ "range": range_of(WORKFLOW_WITH_TWO_JOBS, "build"), "placeholder": "build" })
    );
    similar_asserts::assert_eq!(
        actual: prepare_rename(&mut editor, WORKFLOW, at_the_needs)["result"]["range"]["start"]
            .clone(),
        expected: position_inside(WORKFLOW_WITH_TWO_JOBS, "needs: ")
    );
}

#[test]
fn a_rename_answers_edits_of_the_open_version_from_the_key_and_from_each_reference() {
    let mut editor = Editor::with_capabilities(versioned_edits());
    editor.open(WORKFLOW, 3, WORKFLOW_WITH_TWO_JOBS);
    let renamed_from: Vec<(Value, String)> = ["  bu", "needs: bu", "needs.bu"]
        .into_iter()
        .map(|cursor_after| {
            let position = position_inside(WORKFLOW_WITH_TWO_JOBS, cursor_after);
            let response = rename(&mut editor, WORKFLOW, position, "compile");
            let change = &response["result"]["documentChanges"][0];
            (
                change["textDocument"].clone(),
                text_with_edits_applied(WORKFLOW_WITH_TWO_JOBS, &change["edits"]),
            )
        })
        .collect();
    let renamed = (
        json!({ "uri": uri_of(WORKFLOW), "version": 3 }),
        WORKFLOW_WITH_TWO_JOBS
            .replace("  build:", "  compile:")
            .replace("needs: build", "needs: compile")
            .replace("needs.build", "needs.compile"),
    );
    similar_asserts::assert_eq!(
        actual: renamed_from,
        expected: vec![renamed.clone(), renamed.clone(), renamed]
    );
}

#[test]
fn a_client_without_document_changes_receives_the_rename_as_changes_by_uri() {
    let mut editor = Editor::in_workspace();
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_TWO_JOBS);
    let position = position_inside(WORKFLOW_WITH_TWO_JOBS, "  bu");
    let response = rename(&mut editor, WORKFLOW, position, "compile");
    let changes = response["result"]["changes"].as_object().unwrap();
    similar_asserts::assert_eq!(
        actual: changes
            .iter()
            .map(|(uri, edits)| (uri.clone(), text_with_edits_applied(WORKFLOW_WITH_TWO_JOBS, edits)))
            .collect::<Vec<_>>(),
        expected: vec![(uri_of(WORKFLOW), WORKFLOW_WITH_TWO_JOBS.replace("build", "compile"))]
    );
}

#[test]
fn a_position_without_a_job_an_unparsed_document_and_a_closed_document_rename_nothing() {
    let mut editor = Editor::with_capabilities(versioned_edits());
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_TWO_JOBS);
    let broken = ".github/workflows/broken.yml";
    editor.open(broken, 1, "on: [push\n");
    let start = json!({ "line": 0, "character": 1 });
    similar_asserts::assert_eq!(
        actual: [
            prepare_rename(&mut editor, WORKFLOW, start.clone())["result"].clone(),
            prepare_rename(&mut editor, broken, start.clone())["result"].clone(),
            rename(&mut editor, ".github/workflows/closed.yml", start, "x")["result"].clone(),
        ],
        expected: [Value::Null, Value::Null, Value::Null]
    );
}

#[test]
fn a_refused_rename_is_a_request_failed_error_with_the_refusal_as_its_message() {
    let mut editor = Editor::with_capabilities(versioned_edits());
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_TWO_JOBS);
    let position = position_inside(WORKFLOW_WITH_TWO_JOBS, "  bu");
    similar_asserts::assert_eq!(
        actual: rename(&mut editor, WORKFLOW, position, "publish")["error"].clone(),
        expected: json!({
            "code": -32803,
            "message": "renaming \"build\" to \"publish\" changes what a name in this file refers to\n\nhelp: choose a name that nothing in this file uses yet"
        })
    );
}

#[test]
fn a_step_id_in_an_action_manifest_of_the_workspace_is_renamed_at_every_reference() {
    let manifest = "setup/action.yml";
    let text = indoc! {r#"
        name: setup
        description: reads the version
        outputs:
          version:
            description: the version
            value: ${{ steps.read.outputs.version }}
        runs:
          using: composite
          steps:
            - id: read
              shell: bash
              run: echo "version=1" >> "$GITHUB_OUTPUT"
    "#};
    let mut editor = Editor::in_workspace();
    editor.open(manifest, 1, text);
    let response = rename(
        &mut editor,
        manifest,
        position_inside(text, "id: re"),
        "load",
    );
    let changes = response["result"]["changes"].as_object().unwrap();
    similar_asserts::assert_eq!(
        actual: changes
            .iter()
            .map(|(uri, edits)| (uri.clone(), text_with_edits_applied(text, edits)))
            .collect::<Vec<_>>(),
        expected: vec![(
            uri_of(manifest),
            text.replace("steps.read", "steps.load").replace("id: read", "id: load")
        )]
    );
}

#[test]
fn a_document_outside_every_workspace_folder_is_renamed_as_a_workflow() {
    let mut editor = Editor::before_initialize();
    editor.initialize(json!({ "processId": null, "capabilities": {} }));
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_TWO_JOBS);
    let position = position_inside(WORKFLOW_WITH_TWO_JOBS, "  bu");
    let response = rename(&mut editor, WORKFLOW, position, "compile");
    let changes = response["result"]["changes"].as_object().unwrap();
    similar_asserts::assert_eq!(
        actual: changes
            .iter()
            .map(|(uri, edits)| (uri.clone(), text_with_edits_applied(WORKFLOW_WITH_TWO_JOBS, edits)))
            .collect::<Vec<_>>(),
        expected: vec![(uri_of(WORKFLOW), WORKFLOW_WITH_TWO_JOBS.replace("build", "compile"))]
    );
}
