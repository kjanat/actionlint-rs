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
            "message": "line 11 already declares the job id \"publish\""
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

fn request_rename(
    editor: &mut Editor,
    path: &str,
    text: &str,
    cursor_after: &str,
    new_name: &str,
) -> Value {
    rename(editor, path, position_inside(text, cursor_after), new_name)
}

fn apply_edits(response: &Value, path: &str, text: &str) -> String {
    text_with_edits_applied(text, &response["result"]["changes"][uri_of(path)])
}

fn refusal(response: &Value) -> String {
    response["error"]["message"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn step_rename_keeps_output_names_and_edits_wait_and_cancel() {
    let text = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - id: read
                run: ./emit-output.sh
                background: true
              - wait: read
              - cancel: read
              - run: echo "${{ steps.read.outputs.read }}"
    "#};
    let mut editor = Editor::in_workspace();
    editor.open(WORKFLOW, 1, text);
    let response = request_rename(&mut editor, WORKFLOW, text, "- id: re", "version");
    similar_asserts::assert_eq!(
        actual: apply_edits(&response, WORKFLOW, text),
        expected: text
            .replace("id: read", "id: version")
            .replace("wait: read", "wait: version")
            .replace("cancel: read", "cancel: version")
            .replace("steps.read.outputs.read", "steps.version.outputs.read")
    );
}

#[test]
fn a_rename_of_a_workflow_call_input_edits_each_caller() {
    let called = ".github/workflows/called.yml";
    let called_text = indoc! {r#"
        on:
          workflow_call:
            inputs:
              target:
                type: string
                required: true
        jobs:
          run:
            runs-on: ubuntu-latest
            steps:
              - run: echo "${{ inputs.target }}"
    "#};
    let caller_text = indoc! {r#"
        on: push
        jobs:
          call:
            uses: ./.github/workflows/called.yml
            with:
              target: hello
    "#};
    let mut editor = Editor::in_workspace();
    editor.open(called, 1, called_text);
    editor.open(WORKFLOW, 1, caller_text);
    let response = request_rename(&mut editor, called, called_text, "  tar", "destination");
    similar_asserts::assert_eq!(
        actual: [apply_edits(&response, called, called_text), apply_edits(&response, WORKFLOW, caller_text)],
        expected: [
            called_text.replace("target", "destination"),
            caller_text.replace("target", "destination"),
        ]
    );
}

#[test]
fn rename_edits_quoted_and_unreferenced_job_ids() {
    let text = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
          lonely:
            needs: "build"
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
    "#};
    let mut editor = Editor::in_workspace();
    editor.open(WORKFLOW, 1, text);
    let quoted = request_rename(&mut editor, WORKFLOW, text, "\"bu", "compile");
    let unreferenced = request_rename(&mut editor, WORKFLOW, text, "  lon", "alone");
    similar_asserts::assert_eq!(
        actual: [apply_edits(&quoted, WORKFLOW, text), apply_edits(&unreferenced, WORKFLOW, text)],
        expected: [text.replace("build", "compile"), text.replace("lonely", "alone")]
    );
}

#[test]
fn each_refusal_names_its_line() {
    let text = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            strategy:
              matrix:
                os: [linux]
                include: ${{ fromJSON(vars.MATRIX) }}
            steps:
              - id: twice
                run: echo one
              - id: twice
                run: echo two
              - id: read
                run: echo "cou""nt=3" >> "$GITHUB_OUTPUT"
              - run: echo "${{ steps.read.outputs.count }} ${{ matrix.os }} ${{ needs.release.result }}"
          publish:
            needs: ["bu\x69ld"]
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
    "#};
    let mut editor = Editor::in_workspace();
    editor.open(WORKFLOW, 1, text);
    let refused = [
        ("- id: tw", "again"),
        ("matrix.o", "system"),
        ("outputs.cou", "total"),
        ("  bu", "compile"),
        ("  pub", "build"),
        ("  pub", "release"),
        ("  pub", "1st"),
    ]
    .map(|(cursor_after, new_name)| {
        refusal(&request_rename(
            &mut editor,
            WORKFLOW,
            text,
            cursor_after,
            new_name,
        ))
    });
    similar_asserts::assert_eq!(
        actual: refused,
        expected: [
            "lines 10 and 12 declare the step id \"twice\"\n\nhelp: give each step its own id, then rename again",
            "line 8 of \"/workspace/.github/workflows/rename.yml\" decides matrix keys when the workflow runs\n\nhelp: write each name on line 8 in the YAML, then rename again",
            "the rename can't find \"count\" in the script on line 15\n\nhelp: write count=... once in the script, then rename again",
            "line 18 writes \"build\" as \"bu\\x69ld\"\n\nhelp: write it without quotes or escapes, then rename again",
            "line 3 already declares the job id \"build\"",
            "line 16 of \"/workspace/.github/workflows/rename.yml\" already refers to \"release\"",
            "the new id \"1st\" starts with \"1\"\n\nhelp: an id starts with an ASCII letter or \"_\"",
        ]
    );
}

#[test]
fn rename_refuses_edits_that_change_yaml_parsing() {
    let text = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
          publish:
            needs: build
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
    "#};
    let mut editor = Editor::in_workspace();
    editor.open(WORKFLOW, 1, text);
    similar_asserts::assert_eq!(
        actual: refusal(&request_rename(&mut editor, WORKFLOW, text, "  bu", "null")),
        expected: "after the rename, \"/workspace/.github/workflows/rename.yml\" has a YAML problem on line 3"
    );
}

#[test]
fn env_rename_edits_yaml_and_script_reads() {
    let text = indoc! {r#"
        on: push
        env:
          LEVEL: debug
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo "$LEVEL ${{ env.LEVEL }}"
              - run: env | sort
              - shell: python
                run: import os, subprocess; subprocess.run(["make"], env=os.environ)
    "#};
    let mut editor = Editor::in_workspace();
    editor.open(WORKFLOW, 1, text);
    let response = request_rename(&mut editor, WORKFLOW, text, "  LEV", "VERBOSITY");
    similar_asserts::assert_eq!(
        actual: apply_edits(&response, WORKFLOW, text),
        expected: text.replace("LEVEL", "VERBOSITY")
    );
}

#[test]
fn rename_refuses_action_code_names_and_untracked_script_uses() {
    let action = "actions/setup/action.yml";
    let action_text = indoc! {r#"
        name: setup
        description: setup
        inputs:
          version:
            description: version
        runs:
          using: node24
          main: index.js
    "#};
    let workflow_text = indoc! {r#"
        on: push
        jobs:
          powershell:
            runs-on: windows-latest
            env:
              ALPHA: one
            steps:
              - shell: pwsh
                run: Write-Output $env:ALPHA
          assigned:
            runs-on: ubuntu-latest
            env:
              BRAVO: two
            steps:
              - run: BRAVO=local; echo "$BRAVO"
          indirect:
            runs-on: ubuntu-latest
            env:
              CHARLIE: three
            steps:
              - run: name=CHARLIE; echo "${!name}"
          listed:
            runs-on: ubuntu-latest
            env:
              DELTA: four
            steps:
              - run: printenv DELTA
          collides:
            runs-on: ubuntu-latest
            env:
              ECHO: five
            steps:
              - run: TAKEN=local; echo "$ECHO"
    "#};
    let mut editor = Editor::in_workspace();
    editor.open(action, 1, action_text);
    editor.open(WORKFLOW, 1, workflow_text);
    let refused = [
        (action, action_text, "  vers", "RENAMED"),
        (WORKFLOW, workflow_text, "  ALP", "RENAMED"),
        (WORKFLOW, workflow_text, "  BRA", "RENAMED"),
        (WORKFLOW, workflow_text, "  CHA", "RENAMED"),
        (WORKFLOW, workflow_text, "  DEL", "RENAMED"),
        (WORKFLOW, workflow_text, "  ECH", "TAKEN"),
    ]
    .map(|(path, text, cursor_after, new_name)| {
        refusal(&request_rename(
            &mut editor,
            path,
            text,
            cursor_after,
            new_name,
        ))
    });
    similar_asserts::assert_eq!(
        actual: refused,
        expected: [
            "the rename can't read the action code on line 7 of \"/workspace/actions/setup/action.yml\"",
            "the rename can't read the script on line 9 of \"/workspace/.github/workflows/rename.yml\"",
            "line 15 assigns \"BRAVO\" in the script\n\nhelp: give the script variable its own name, then rename again",
            "the rename can't read the script on line 21 of \"/workspace/.github/workflows/rename.yml\"",
            "the rename can't edit the use of \"DELTA\" on line 27",
            "after the rename, line 33 of \"/workspace/.github/workflows/rename.yml\" refers to \"TAKEN\"",
        ]
    );
}

#[test]
fn rename_edits_open_files_outside_workflow_directories() {
    let mut inside = Editor::in_workspace();
    inside.open("scratch.yml", 1, WORKFLOW_WITH_TWO_JOBS);
    let mut outside = Editor::before_initialize();
    outside.initialize(json!({
        "processId": null,
        "workspaceFolders": [{ "uri": uri_of("sub"), "name": "sub" }],
        "capabilities": {}
    }));
    outside.open(WORKFLOW, 1, WORKFLOW_WITH_TWO_JOBS);
    let beside = request_rename(
        &mut inside,
        "scratch.yml",
        WORKFLOW_WITH_TWO_JOBS,
        "  bu",
        "compile",
    );
    let elsewhere = request_rename(
        &mut outside,
        WORKFLOW,
        WORKFLOW_WITH_TWO_JOBS,
        "  bu",
        "compile",
    );
    similar_asserts::assert_eq!(
        actual: [
            apply_edits(&beside, "scratch.yml", WORKFLOW_WITH_TWO_JOBS),
            apply_edits(&elsewhere, WORKFLOW, WORKFLOW_WITH_TWO_JOBS),
        ],
        expected: [
            WORKFLOW_WITH_TWO_JOBS.replace("build", "compile"),
            WORKFLOW_WITH_TWO_JOBS.replace("build", "compile"),
        ]
    );
}

#[test]
fn a_workflow_name_takes_spaces_and_refuses_an_empty_name() {
    let report = ".github/workflows/report.yml";
    let build_text = indoc! {r#"
        name: Build
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
    "#};
    let report_text = indoc! {r#"
        on:
          workflow_run:
            workflows: [Build]
        jobs:
          report:
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
    "#};
    let mut editor = Editor::in_workspace();
    editor.open(WORKFLOW, 1, build_text);
    editor.open(report, 1, report_text);
    let renamed = request_rename(&mut editor, report, report_text, "[Bu", "Build and test");
    let empty = request_rename(&mut editor, WORKFLOW, build_text, "name: Bu", "");
    similar_asserts::assert_eq!(
        actual: [
            apply_edits(&renamed, WORKFLOW, build_text),
            apply_edits(&renamed, report, report_text),
            refusal(&empty),
        ],
        expected: [
            build_text.replace("name: Build", "name: Build and test"),
            report_text.replace("[Build]", "[Build and test]"),
            "the new workflow name is empty".to_owned(),
        ]
    );
}
