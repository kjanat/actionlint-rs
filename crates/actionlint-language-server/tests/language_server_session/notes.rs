use actionlint::{
    CommandLineSettings, CompiledComponentStorage, PluginLimits, PluginRuntime, PluginSupport,
};
use actionlint_language_server::AnalysisNote;
use indoc::indoc;
use serde_json::{Value, json};

use crate::plugins::plugin_component;
use crate::{Editor, disk, methods, position_of, publication, publications, uri_of};

const WORKFLOW: &str = ".github/workflows/ci.yml";

const WORKFLOW_WITH_A_SCRIPT_THE_EXECUTABLE_BIT_RULE_SKIPS: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        # The linter cannot know vars.RUNNER, so the platform of this runner is unknown.
        runs-on: ${{ vars.RUNNER }}
        steps:
          - run: ./build.sh
"#};

const WORKFLOW_WITH_A_PWSH_STEP: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - run: Write-Output "$env:GITHUB_SHA"
            shell: pwsh
"#};

const WORKFLOW_WITH_A_BASH_STEP_THAT_PASSES_THE_SCRIPT_PATH_AS_THE_COMMAND_STRING: &str =
    indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - run: echo "sha=$GITHUB_SHA" >> "$GITHUB_OUTPUT"
            shell: bash -c {0}
"#};

fn note_of_the_host() -> AnalysisNote {
    AnalysisNote::PluginNotAvailableHere {
        plugin: "./example.wasm".to_owned(),
    }
}

fn sent_after_opening(
    capabilities: Value,
    notes_of_the_host: Vec<AnalysisNote>,
) -> (Editor, Vec<Value>) {
    let mut editor = Editor::with_capabilities(capabilities);
    editor.notes_of_the_host = notes_of_the_host;
    editor.open(
        WORKFLOW,
        1,
        WORKFLOW_WITH_A_SCRIPT_THE_EXECUTABLE_BIT_RULE_SKIPS,
    );
    let sent = editor.analyze();
    (editor, sent)
}

fn notes_capability() -> Value {
    json!({ "experimental": { "actionlint/analysisNotes": true } })
}

const RSHELLCHECK_RULES: [&str; 4] = [
    "rshellcheck",
    "rshellcheck:errexit-status",
    "rshellcheck:invalid-output-file",
    "rshellcheck:workflow-command-syntax",
];

fn run_rshellcheck_plugin_in(editor: &mut Editor) {
    editor.plugins = PluginSupport::RunComponents(PluginRuntime::new(
        PluginLimits::default(),
        CompiledComponentStorage::ProcessMemory,
    ));
    editor.settings = CommandLineSettings {
        plugin_components: vec![plugin_component("actionlint_plugin_rshellcheck.wasm")],
        ..CommandLineSettings::default()
    };
}

fn sent_after_opening_under_the_rshellcheck_plugin(
    capabilities: Value,
    workflow: &str,
) -> (Editor, Vec<Value>) {
    let mut editor = Editor::with_capabilities(capabilities);
    run_rshellcheck_plugin_in(&mut editor);
    editor.open(WORKFLOW, 1, workflow);
    let sent = editor.analyze();
    (editor, sent)
}

#[test]
fn a_client_with_the_notes_capability_receives_the_notes_and_no_note_diagnostic() {
    let (_, sent) = sent_after_opening(notes_capability(), vec![note_of_the_host()]);
    similar_asserts::assert_eq!(actual: methods(&sent), expected: ["actionlint/analysisNotes"]);
    let notes = &sent[0]["params"]["notes"];
    similar_asserts::assert_eq!(
        actual: json!([
            { "kind": notes[0]["kind"], "rules": notes[0]["rules"], "uri": notes[0]["locations"][0]["uri"] },
            notes[1]
        ]),
        expected: json!([
            { "kind": "unevaluated", "rules": ["executable-bit"], "uri": uri_of(WORKFLOW) },
            { "kind": "plugin-not-available-here", "plugin": "./example.wasm" }
        ])
    );
    similar_asserts::assert_eq!(
        actual: &notes[0]["locations"][0]["range"]["start"],
        expected: &position_of(WORKFLOW_WITH_A_SCRIPT_THE_EXECUTABLE_BIT_RULE_SKIPS, "./build.sh")
    );
}

#[test]
fn a_client_without_the_notes_capability_receives_a_located_note_as_an_information_diagnostic() {
    let (_, with_the_capability) = sent_after_opening(notes_capability(), Vec::new());
    let note = with_the_capability[0]["params"]["notes"][0].clone();
    let (mut editor, sent) = sent_after_opening(json!({}), Vec::new());
    similar_asserts::assert_eq!(
        actual: sent,
        expected: vec![json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": {
                "uri": uri_of(WORKFLOW),
                "version": 1,
                "diagnostics": [{
                    "range": note["locations"][0]["range"],
                    "severity": 3,
                    "code": "analysis-incomplete",
                    "source": "actionlint",
                    "message": format!(
                        "rule executable-bit {}",
                        note["reason"].as_str().unwrap()
                    )
                }]
            }
        })]
    );
    let on_the_note = note["locations"][0]["range"].clone();
    similar_asserts::assert_eq!(
        actual: editor.code_actions(WORKFLOW, on_the_note.clone()),
        expected: json!([])
    );
    similar_asserts::assert_eq!(
        actual: editor.hover(WORKFLOW, on_the_note["start"].clone()),
        expected: Value::Null
    );
}

#[test]
fn a_note_without_a_place_in_an_open_document_is_shown_once() {
    let (mut editor, sent) = sent_after_opening(json!({}), vec![note_of_the_host()]);
    similar_asserts::assert_eq!(
        actual: sent
            .iter()
            .filter(|message| message["method"] == "window/showMessage")
            .map(|message| message["params"].clone())
            .collect::<Vec<Value>>(),
        expected: vec![json!({ "type": 3, "message": note_of_the_host().worded() })]
    );
    editor.replace_text(
        WORKFLOW,
        2,
        WORKFLOW_WITH_A_SCRIPT_THE_EXECUTABLE_BIT_RULE_SKIPS,
    );
    similar_asserts::assert_eq!(
        actual: methods(&editor.analyze()),
        expected: ["textDocument/publishDiagnostics"]
    );
}

#[test]
fn unchanged_notes_are_sent_once_and_changed_notes_again() {
    let (mut editor, _) = sent_after_opening(notes_capability(), Vec::new());
    editor.replace_text(
        WORKFLOW,
        2,
        &format!("{WORKFLOW_WITH_A_SCRIPT_THE_EXECUTABLE_BIT_RULE_SKIPS}# edited\n"),
    );
    similar_asserts::assert_eq!(actual: methods(&editor.analyze()), expected: Vec::<String>::new());
    editor.replace_text(
        WORKFLOW,
        3,
        &WORKFLOW_WITH_A_SCRIPT_THE_EXECUTABLE_BIT_RULE_SKIPS
            .replace("${{ vars.RUNNER }}", "ubuntu-latest"),
    );
    let sent = editor.analyze();
    similar_asserts::assert_eq!(actual: methods(&sent), expected: ["actionlint/analysisNotes"]);
    similar_asserts::assert_eq!(actual: &sent[0]["params"]["notes"], expected: &json!([]));
}

#[test]
fn the_scripts_of_disabled_rules_give_neither_a_note_diagnostic_nor_a_message() {
    let workflow = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            # The linter cannot know vars.RUNNER, so the platform of this runner is unknown.
            runs-on: ${{ vars.RUNNER }}
            steps:
              - run: ./build.sh
              - if: startsWith('refs/tags/', github.ref)
                run: echo tag
    "#};
    let mut editor = Editor::in_workspace();
    editor.disk = disk(&[
        (".git/HEAD", ""),
        (
            ".github/actionlint.yaml",
            indoc! {r#"
                lint:
                  rules:
                    disable: [executable-bit]
            "#},
        ),
    ]);
    editor.open(WORKFLOW, 1, workflow);
    let sent = editor.analyze();
    similar_asserts::assert_eq!(actual: methods(&sent), expected: ["textDocument/publishDiagnostics"]);
    similar_asserts::assert_eq!(
        actual: publications(&sent),
        expected: vec![publication(WORKFLOW, Some(1), &["literal-searched-for-computed-affix"])]
    );
}

#[test]
fn a_pwsh_step_under_the_rshellcheck_plugin_gets_a_note_at_its_shell_that_no_plugin_checks_it() {
    let (_, sent) = sent_after_opening_under_the_rshellcheck_plugin(
        notes_capability(),
        WORKFLOW_WITH_A_PWSH_STEP,
    );
    similar_asserts::assert_eq!(actual: methods(&sent), expected: ["actionlint/analysisNotes"]);
    let notes = &sent[0]["params"]["notes"];
    similar_asserts::assert_eq!(
        actual: json!([
            { "kind": notes[0]["kind"], "rules": notes[0]["rules"], "uri": notes[0]["locations"][0]["uri"] }
        ]),
        expected: json!([
            { "kind": "analysis-incomplete", "rules": null, "uri": uri_of(WORKFLOW) }
        ])
    );
    similar_asserts::assert_eq!(
        actual: &notes[0]["locations"][0]["range"]["start"],
        expected: &position_of(WORKFLOW_WITH_A_PWSH_STEP, "pwsh")
    );
}

#[test]
fn a_step_the_rshellcheck_rules_leave_unevaluated_gives_a_client_with_the_notes_capability_their_note()
 {
    let (_, sent) = sent_after_opening_under_the_rshellcheck_plugin(
        notes_capability(),
        WORKFLOW_WITH_A_BASH_STEP_THAT_PASSES_THE_SCRIPT_PATH_AS_THE_COMMAND_STRING,
    );
    similar_asserts::assert_eq!(actual: methods(&sent), expected: ["actionlint/analysisNotes"]);
    let notes = &sent[0]["params"]["notes"];
    similar_asserts::assert_eq!(
        actual: json!([
            { "kind": notes[0]["kind"], "rules": notes[0]["rules"], "uri": notes[0]["locations"][0]["uri"] }
        ]),
        expected: json!([
            {
                "kind": "unevaluated",
                "rules": RSHELLCHECK_RULES,
                "uri": uri_of(WORKFLOW)
            }
        ])
    );
    similar_asserts::assert_eq!(
        actual: &notes[0]["locations"][0]["range"]["start"],
        expected: &position_of(
            WORKFLOW_WITH_A_BASH_STEP_THAT_PASSES_THE_SCRIPT_PATH_AS_THE_COMMAND_STRING,
            "run: echo"
        )
    );
}

#[test]
fn a_step_the_rshellcheck_rules_leave_unevaluated_gives_a_client_without_the_notes_capability_an_information_diagnostic()
 {
    let workflow = WORKFLOW_WITH_A_BASH_STEP_THAT_PASSES_THE_SCRIPT_PATH_AS_THE_COMMAND_STRING;
    let (_, with_the_capability) =
        sent_after_opening_under_the_rshellcheck_plugin(notes_capability(), workflow);
    let note = with_the_capability[0]["params"]["notes"][0].clone();
    let (_, sent) = sent_after_opening_under_the_rshellcheck_plugin(json!({}), workflow);
    similar_asserts::assert_eq!(
        actual: sent,
        expected: vec![json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": {
                "uri": uri_of(WORKFLOW),
                "version": 1,
                "diagnostics": [{
                    "range": note["locations"][0]["range"],
                    "severity": 3,
                    "code": "analysis-incomplete",
                    "source": "actionlint",
                    "message": format!(
                        "rules rshellcheck, rshellcheck:errexit-status, rshellcheck:invalid-output-file and rshellcheck:workflow-command-syntax {}",
                        note["reason"].as_str().unwrap()
                    )
                }]
            }
        })]
    );
}

#[test]
fn the_scripts_of_disabled_rshellcheck_rules_give_neither_a_note_diagnostic_nor_a_message() {
    let mut editor = Editor::in_workspace();
    run_rshellcheck_plugin_in(&mut editor);
    editor.disk = disk(&[
        (".git/HEAD", ""),
        (
            ".github/actionlint.yaml",
            indoc! {r#"
                lint:
                  rules:
                    disable:
                      - rshellcheck
                      - rshellcheck:errexit-status
                      - rshellcheck:invalid-output-file
                      - rshellcheck:workflow-command-syntax
            "#},
        ),
    ]);
    let workflow = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo "sha=$GITHUB_SHA" >> "$GITHUB_OUTPUT"
                shell: bash -c {0}
              - if: startsWith('refs/tags/', github.ref)
                run: echo tag
    "#};
    editor.open(WORKFLOW, 1, workflow);
    let sent = editor.analyze();
    similar_asserts::assert_eq!(actual: methods(&sent), expected: ["textDocument/publishDiagnostics"]);
    similar_asserts::assert_eq!(actual: publications(&sent), expected: vec![publication(WORKFLOW, Some(1), &["literal-searched-for-computed-affix"])]);
}
