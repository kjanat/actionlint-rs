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

fn document_changes_capabilities() -> Value {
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
fn prepare_rename_answers_job_range_and_id_at_cursor() {
    let mut editor = Editor::with_capabilities(document_changes_capabilities());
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
fn rename_edits_open_version_at_key_and_each_reference() {
    let mut editor = Editor::with_capabilities(document_changes_capabilities());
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
fn client_without_document_changes_receives_rename_as_changes_by_uri() {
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
    let mut editor = Editor::with_capabilities(document_changes_capabilities());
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
fn refused_rename_answers_request_failed_with_refusal_message() {
    let mut editor = Editor::with_capabilities(document_changes_capabilities());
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
fn rename_edits_workspace_action_step_id_at_every_reference() {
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
fn rename_treats_document_outside_workspace_folders_as_workflow() {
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

fn script_with_env(runner: &str, shell: &str, script: &str) -> String {
    format!(
        "on: push\njobs:\n  build:\n    runs-on: {runner}\n    steps:\n      - shell: {shell}\n        env: {{ FOO: value }}\n        run: {script}\n"
    )
}

#[test]
fn python_env_rename_follows_runner_case_rules() {
    for (runner, shell, script, expected) in [
        (
            "windows-latest",
            "python",
            "import os; print(os.environ['foo'])",
            "import os; print(os.environ['BAR'])",
        ),
        (
            "ubuntu-latest",
            "python",
            "import os; print(os.environ['foo'])",
            "import os; print(os.environ['foo'])",
        ),
        ("windows-latest", "bash", "echo $foo", "echo $foo"),
    ] {
        let text = script_with_env(runner, shell, script);
        let mut editor = Editor::in_workspace();
        editor.open(WORKFLOW, 1, &text);
        let response = request_rename(&mut editor, WORKFLOW, &text, " FO", "BAR");
        similar_asserts::assert_eq!(
            actual: apply_edits(&response, WORKFLOW, &text),
            expected: script_with_env(runner, shell, expected).replace("FOO", "BAR")
        );
    }
}

#[test]
fn python_env_rename_refuses_ambiguous_reads_and_windows_assignments() {
    for (runner, script) in [
        (
            "${{ inputs.runner }}",
            "import os; print(os.environ['foo'])",
        ),
        ("windows-latest", "import os; os.environ['foo'] = 'other'"),
    ] {
        let text = script_with_env(runner, "python", script);
        let mut editor = Editor::in_workspace();
        editor.open(WORKFLOW, 1, &text);
        let response = request_rename(&mut editor, WORKFLOW, &text, " FO", "BAR");
        similar_asserts::assert_eq!(actual: response["error"]["code"], expected: json!(-32803));
    }
}

#[test]
fn python_env_rename_refuses_a_read_that_only_binds_on_the_windows_caller() {
    let action = "myaction/action.yml";
    let script = indoc! {r#"
        name: action
        description: read
        runs:
          using: composite
          steps:
            - shell: python
              run: import os; print(os.environ['foo'])
    "#};
    let text = indoc! {r#"
        on: push
        env: { FOO: value }
        jobs:
          windows:
            runs-on: windows-latest
            steps:
              - uses: ./myaction
          linux:
            runs-on: ubuntu-latest
            steps:
              - uses: ./myaction
    "#};
    let mut editor = Editor::in_workspace();
    editor.open(action, 1, script);
    editor.open(WORKFLOW, 1, text);
    let response = request_rename(&mut editor, WORKFLOW, text, " FO", "BAR");
    similar_asserts::assert_eq!(actual: response["error"]["code"], expected: json!(-32803), "{response}");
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

fn refused_with_text_unchanged(response: &Value, path: &str, text: &str) -> (Value, String) {
    (
        response["error"]["code"].clone(),
        apply_edits(response, path, text),
    )
}

#[test]
fn env_rename_edits_reads_in_local_composite_action() {
    let action = "myaction/action.yml";
    let action_text = indoc! {r#"
        name: myaction
        description: prints FOO
        runs:
          using: composite
          steps:
            - shell: bash
              run: echo "$FOO"
    "#};
    let workflow_text = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - uses: ./myaction
                env:
                  FOO: original
    "#};
    let mut editor = Editor::in_workspace();
    editor.open(action, 1, action_text);
    editor.open(WORKFLOW, 1, workflow_text);
    let response = request_rename(&mut editor, WORKFLOW, workflow_text, "  FO", "BAR");
    similar_asserts::assert_eq!(
        actual: [
            apply_edits(&response, WORKFLOW, workflow_text),
            apply_edits(&response, action, action_text),
        ],
        expected: [
            workflow_text.replace("FOO", "BAR"),
            action_text.replace("echo \"$FOO\"", "echo \"$BAR\""),
        ]
    );
}

#[test]
fn env_rename_on_linux_runner_keeps_reads_of_names_in_other_case() {
    let text = indoc! {r#"
        on: push
        env:
          FOO: original
        jobs:
          build:
            runs-on: ubuntu-latest
            env:
              foo: local
            steps:
              - run: echo "${{ env.FOO }}"
    "#};
    let mut editor = Editor::in_workspace();
    editor.open(WORKFLOW, 1, text);
    let response = request_rename(&mut editor, WORKFLOW, text, "  fo", "BAR");
    similar_asserts::assert_eq!(
        actual: apply_edits(&response, WORKFLOW, text),
        expected: text.replace("foo: local", "BAR: local")
    );
}

#[test]
fn env_rename_follows_whether_github_env_write_runs() {
    let text_with = |condition: &str| {
        indoc! {r#"
            on: [push, pull_request]
            env:
              FOO: base
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - if: CONDITION
                    run: echo "FOO=override" >> "$GITHUB_ENV"
                  - run: echo "$FOO"
        "#}
        .replace("CONDITION", condition)
    };
    let conditions = ["false", "true", "github.event_name == 'push'"];
    let renamed = conditions.map(|condition| {
        let text = text_with(condition);
        let mut editor = Editor::in_workspace();
        editor.open(WORKFLOW, 1, &text);
        let response = request_rename(&mut editor, WORKFLOW, &text, "  FO", "BAR");
        (refusal(&response), apply_edits(&response, WORKFLOW, &text))
    });
    let [never_runs, always_runs, may_run] = conditions.map(text_with);
    similar_asserts::assert_eq!(
        actual: renamed,
        expected: [
            (
                String::new(),
                never_runs
                    .replace("FOO: base", "BAR: base")
                    .replace("echo \"$FOO\"", "echo \"$BAR\""),
            ),
            (String::new(), always_runs.replace("FOO: base", "BAR: base")),
            (
                "line 10 of \"/workspace/.github/workflows/rename.yml\" reads \"FOO\" from line 9 of \"/workspace/.github/workflows/rename.yml\" when the step on line 8 runs".to_owned(),
                may_run,
            ),
        ]
    );
}

#[test]
fn env_rename_under_computed_step_env_follows_what_analysis_knows() {
    let constant = indoc! {r#"
        on: push
        env:
          FOO: original
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - env: ${{ fromJSON('{"FOO":"local"}') }}
                run: echo "$FOO"
    "#};
    let unknown = indoc! {r#"
        on: push
        env:
          FOO: original
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - env: ${{ fromJSON(vars.STEP_ENV) }}
                run: echo "$FOO"
    "#};
    let beside = indoc! {r#"
        on: push
        env:
          FOO: original
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - env: ${{ fromJSON(vars.STEP_ENV) }}
                run: echo ok
              - run: echo "$FOO"
    "#};
    let renamed = [constant, unknown, beside].map(|text| {
        let mut editor = Editor::in_workspace();
        editor.open(WORKFLOW, 1, text);
        let response = request_rename(&mut editor, WORKFLOW, text, "  FO", "BAR");
        refused_with_text_unchanged(&response, WORKFLOW, text)
    });
    similar_asserts::assert_eq!(
        actual: renamed,
        expected: [
            (Value::Null, constant.replace("FOO: original", "BAR: original")),
            (json!(-32803), unknown.to_owned()),
            (Value::Null, beside.replace("FOO", "BAR")),
        ]
    );
}

#[test]
fn env_rename_refuses_variables_that_action_code_may_read() {
    let reader = "actions/reader/action.yml";
    let reader_text = indoc! {r#"
        name: reader
        description: prints a variable
        runs:
          using: node24
          main: index.js
    "#};
    let reader_code = "actions/reader/index.js";
    let reader_code_text = "console.log(process.env.FOO);\n";
    let opaque = "actions/opaque/action.yml";
    let opaque_text = indoc! {r#"
        name: opaque
        description: runs code outside the workspace
        runs:
          using: node24
          main: dist/index.js
    "#};
    let workflow_text = indoc! {r#"
        on: push
        jobs:
          action:
            runs-on: ubuntu-latest
            steps:
              - uses: ./actions/reader
                env:
                  FOO: value
          script:
            runs-on: ubuntu-latest
            env:
              LEVEL: debug
            steps:
              - uses: ./actions/opaque
              - run: echo "$LEVEL"
          separate:
            runs-on: ubuntu-latest
            env:
              MODE: fast
            steps:
              - run: echo "$MODE"
    "#};
    let mut editor = Editor::in_workspace();
    editor.open(reader, 1, reader_text);
    editor.open(reader_code, 1, reader_code_text);
    editor.open(opaque, 1, opaque_text);
    editor.open(WORKFLOW, 1, workflow_text);
    let renamed = [("  FO", "BAR"), ("  LEV", "VERBOSITY"), ("  MOD", "SPEED")].map(
        |(cursor_after, new_name)| {
            let response =
                request_rename(&mut editor, WORKFLOW, workflow_text, cursor_after, new_name);
            (
                response["error"]["code"].clone(),
                apply_edits(&response, WORKFLOW, workflow_text),
                apply_edits(&response, reader_code, reader_code_text),
            )
        },
    );
    similar_asserts::assert_eq!(
        actual: renamed,
        expected: [
            (json!(-32803), workflow_text.to_owned(), reader_code_text.to_owned()),
            (json!(-32803), workflow_text.to_owned(), reader_code_text.to_owned()),
            (
                Value::Null,
                workflow_text.replace("MODE", "SPEED"),
                reader_code_text.to_owned(),
            ),
        ]
    );
}

#[test]
fn renamed_workflow_name_reads_back_as_requested_name() {
    let text = indoc! {r#"
        name: Build
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
    "#};
    let read_back = |new_name: &str| {
        let mut editor = Editor::in_workspace();
        editor.open(WORKFLOW, 1, text);
        let response = request_rename(&mut editor, WORKFLOW, text, "name: Bu", new_name);
        let renamed = apply_edits(&response, WORKFLOW, text);
        editor.replace_text(WORKFLOW, 2, &renamed);
        let at_name = position_at(&renamed, offset_of(&renamed, "name: ") + "name: ".len() + 1);
        prepare_rename(&mut editor, WORKFLOW, at_name)["result"]["placeholder"].clone()
    };
    similar_asserts::assert_eq!(
        actual: [read_back("Release #1"), read_back("Deploy # nightly")],
        expected: [json!("Release #1"), json!("Deploy # nightly")]
    );
}

#[test]
fn matrix_axis_rename_refuses_include_and_exclude_and_takes_other_names() {
    let text = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            strategy:
              matrix:
                os: [linux]
                variant: [{flavor: a}, {flavor: b}]
            steps:
              - run: echo ok
    "#};
    let mut editor = Editor::in_workspace();
    editor.open(WORKFLOW, 1, text);
    let renamed = ["include", "exclude", "kind"].map(|new_name| {
        let response = request_rename(&mut editor, WORKFLOW, text, "  vari", new_name);
        refused_with_text_unchanged(&response, WORKFLOW, text)
    });
    similar_asserts::assert_eq!(
        actual: renamed,
        expected: [
            (json!(-32803), text.to_owned()),
            (json!(-32803), text.to_owned()),
            (Value::Null, text.replace("variant", "kind")),
        ]
    );
}

#[test]
fn workflow_names_distinguish_case_even_without_references() {
    let mut editor = Editor::in_workspace();
    let text = "name: Build\non: push\njobs: {}\n";
    editor.open(WORKFLOW, 1, text);
    editor.open(
        ".github/workflows/test.yml",
        1,
        &text.replace("Build", "test"),
    );
    let ok = request_rename(&mut editor, WORKFLOW, text, "name: Bu", "Test");
    similar_asserts::assert_eq!(
        actual: apply_edits(&ok, WORKFLOW, text),
        expected: text.replace("Build", "Test")
    );
    let collision = request_rename(&mut editor, WORKFLOW, text, "name: Bu", "test");
    similar_asserts::assert_eq!(actual: collision["error"]["code"], expected: json!(-32803));
}

#[test]
fn environment_collisions_follow_the_runner_even_without_references() {
    for (runner, expected) in [
        ("ubuntu-latest", Value::Null),
        ("windows-latest", json!(-32803)),
    ] {
        let mut editor = Editor::in_workspace();
        let text = format!(
            "on: push\njobs:\n  build:\n    runs-on: {runner}\n    steps:\n      - shell: bash\n        run: |\n          echo FOO=value >> \"$GITHUB_ENV\"\n          echo bar=other >> \"$GITHUB_ENV\"\n"
        );
        editor.open(WORKFLOW, 1, &text);
        let answer = request_rename(&mut editor, WORKFLOW, &text, "echo FO", "BAR");
        similar_asserts::assert_eq!(
            actual: answer["error"]["code"],
            expected: expected,
            "{answer}"
        );
        if expected.is_null() {
            similar_asserts::assert_eq!(
                actual: apply_edits(&answer, WORKFLOW, &text),
                expected: text.replace("FOO", "BAR")
            );
        }
    }
}

#[test]
fn rename_cannot_merge_keys_of_a_deferred_write_even_on_linux() {
    let mut editor = Editor::in_workspace();
    let text = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - id: worker
                background: true
                run: |
                  echo FOO=value >> "$GITHUB_ENV"
                  echo bar=other >> "$GITHUB_ENV"
              - wait: worker
    "#};
    editor.open(WORKFLOW, 1, text);
    let answer = request_rename(&mut editor, WORKFLOW, text, "echo FO", "BAR");
    similar_asserts::assert_eq!(actual: answer["error"]["code"], expected: json!(-32803), "{answer}");
}

#[test]
fn shell_paths_control_whether_a_later_read_can_be_renamed() {
    for (script, refuse) in [
        ("if check; then echo FOO=one >> $GITHUB_ENV; fi", true),
        (
            "if check; then echo FOO=one >> $GITHUB_ENV; else echo FOO=two >> $GITHUB_ENV; fi",
            false,
        ),
        ("check || exit 1; echo FOO=one >> $GITHUB_ENV", true),
        ("echo FOO=one >> $GITHUB_ENV; exit 1", false),
        ("dest=$GITHUB_ENV; echo FOO=one >> $dest", false),
    ] {
        let text = format!(
            "on: push\nenv:\n  FOO: base\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - continue-on-error: true\n        run: {script}\n      - run: echo \"$FOO\"\n"
        );
        let mut editor = Editor::in_workspace();
        editor.open(WORKFLOW, 1, &text);
        let response = request_rename(&mut editor, WORKFLOW, &text, "  FO", "BAR");
        similar_asserts::assert_eq!(
            actual: response["error"].is_object(),
            expected: refuse,
            "{script} {response}"
        );
        if !refuse {
            similar_asserts::assert_eq!(actual: apply_edits(&response, WORKFLOW, &text), expected: text.replace("FOO: base", "BAR: base")
            );
        }
    }
}

#[test]
fn background_writes_enter_the_environment_only_at_synchronization() {
    for (wait, flush) in [
        ("wait: task", true),
        ("cancel: task", true),
        ("wait-all: true", true),
        ("wait: Task", false),
        ("cancel: Task", false),
    ] {
        let text = format!(
            "on: push\nenv:\n  FOO: base\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - id: task\n        background: true\n        run: echo FOO=later >> $GITHUB_ENV\n      - run: echo before $FOO\n      - {wait}\n      - run: echo after $FOO\n"
        );
        let mut editor = Editor::in_workspace();
        editor.open(WORKFLOW, 1, &text);
        let response = request_rename(&mut editor, WORKFLOW, &text, "  FO", "BAR");
        let mut expected = text
            .replace("FOO: base", "BAR: base")
            .replace("before $FOO", "before $BAR");
        if !flush {
            expected = expected.replace("after $FOO", "after $BAR");
        }
        similar_asserts::assert_eq!(actual: apply_edits(&response, WORKFLOW, &text), expected: expected,
            "{wait} {response}"
        );
    }
}

#[test]
fn composite_overrides_hide_writes_until_return() {
    let action = "myaction/action.yml";
    let script = indoc!{r#"
        name: myaction
        description: test
        runs:
          using: composite
          steps:
            - shell: bash
              run: echo FOO=inner >> "$GITHUB_ENV"
            - shell: bash
              run: echo "$FOO"
    "#};
    let text = indoc!{r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - uses: ./myaction
                env:
                  FOO: first
              - run: echo "$FOO"
    "#};
    let mut editor = Editor::in_workspace();
    editor.open(action, 1, script);
    editor.open(WORKFLOW, 1, text);
    let response = request_rename(&mut editor, WORKFLOW, text, "  FO", "BAR");
    similar_asserts::assert_eq!(
        actual: apply_edits(&response, WORKFLOW, text),
        expected: text.replace("FOO: first", "BAR: first"),
        "{response}"
    );
    similar_asserts::assert_eq!(
        actual: apply_edits(&response, action, script),
        expected: script.replace("$FOO", "$BAR")
    );
}

#[test]
fn shared_script_read_cannot_follow_only_one_of_two_callers() {
    let mut editor = Editor::in_workspace();
    let action = "myaction/action.yml";
    let script = "name: action\ndescription: read\nruns:\n  using: composite\n  steps:\n    - shell: bash\n      run: echo $FOO\n";
    let text = "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./myaction\n        env: {FOO: first}\n      - uses: ./myaction\n        env: {FOO: second}\n";
    editor.open(action, 1, script);
    editor.open(WORKFLOW, 1, text);
    let response = request_rename(&mut editor, WORKFLOW, text, "{FO", "BAR");
    similar_asserts::assert_eq!(
        actual: response["error"]["code"],
        expected: json!(-32803),
        "{response}"
    );
}

#[test]
fn rename_updates_all_512_references() {
    let steps = "      - run: echo ${{ env.VERSION }}\n".repeat(512);
    let text = format!(
        "on: push\nenv: {{VERSION: v1}}\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n{steps}"
    );
    let mut editor = Editor::in_workspace();
    editor.open(WORKFLOW, 1, &text);
    let response = request_rename(&mut editor, WORKFLOW, &text, "{VE", "BUILD");
    similar_asserts::assert_eq!(
        actual: apply_edits(&response, WORKFLOW, &text),
        expected: text.replace("VERSION", "BUILD"),
        "{response}"
    );
}
