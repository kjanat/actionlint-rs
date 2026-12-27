use actionlint::CheckSettings;
use actionlint_lsp::AnalysisNote;
use actionlint_plugin::CompiledComponentStorage;
use actionlint_plugin::PluginLimits;
use actionlint_plugin::WasmtimeRuleProviderLoader;
use actionlint_test_plugins::rshellcheck_plugin_component;
use indoc::indoc;
use serde_json::Value;
use serde_json::json;

use crate::Editor;
use crate::disk;
use crate::methods;
use crate::position_of;
use crate::publication;
use crate::publications;
use crate::uri_of;

const WORKFLOW: &str = ".github/workflows/ci.yml";

const WORKFLOW_WITH_SCRIPT_EXECUTABLE_BIT_RULE_SKIPS: &str = indoc! {r#"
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

const WORKFLOW_WITH_BASH_STEP_THAT_PASSES_SCRIPT_PATH_AS_COMMAND_STRING: &str =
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

fn host_note() -> AnalysisNote {
    AnalysisNote::PluginNotAvailableHere {
        plugin: "./example.wasm".to_owned(),
    }
}

fn open_and_take_outgoing(
    capabilities: Value,
    host_notes: Vec<AnalysisNote>,
) -> (Editor, Vec<Value>) {
    let mut editor = Editor::with_capabilities(capabilities);
    editor.host_notes = host_notes;
    editor.open(
        WORKFLOW,
        1,
        WORKFLOW_WITH_SCRIPT_EXECUTABLE_BIT_RULE_SKIPS,
    );
    let sent = editor.analyze();
    (editor, sent)
}

fn notes_capability() -> Value {
    json!({ "experimental": { "actionlint/analysisNotes": true } })
}

const RSHELLCHECK_RULES_ON_BY_DEFAULT: [&str; 1] = ["rshellcheck"];

pub(crate) fn run_rshellcheck_plugin_in(editor: &mut Editor) {
    editor.external_rule_provider_loader = Box::new(WasmtimeRuleProviderLoader::new(
        PluginLimits::default(),
        CompiledComponentStorage::ProcessMemory,
    ));
    let component = rshellcheck_plugin_component();
    editor.disk = editor
        .disk
        .clone()
        .with_file_of_bytes(component.path(), component.bytes());
    editor.settings = CheckSettings {
        plugin_components: vec![component.path()],
        ..CheckSettings::default()
    };
}

fn open_under_rshellcheck_and_take_outgoing(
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
fn client_with_notes_capability_receives_notes_without_note_diagnostic() {
    let (_, sent) = open_and_take_outgoing(notes_capability(), vec![host_note()]);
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
        expected: &position_of(WORKFLOW_WITH_SCRIPT_EXECUTABLE_BIT_RULE_SKIPS, "./build.sh")
    );
}

#[test]
fn client_without_notes_capability_receives_located_note_as_message_only() {
    let (_, with_the_capability) = open_and_take_outgoing(notes_capability(), Vec::new());
    let note = with_the_capability[0]["params"]["notes"][0].clone();
    let (mut editor, sent) = open_and_take_outgoing(json!({}), Vec::new());
    similar_asserts::assert_eq!(
        actual: sent,
        expected: vec![json!({
            "jsonrpc": "2.0",
            "method": "window/showMessage",
            "params": {
                "type": 3,
                "message": format!(
                    "rule executable-bit {}",
                    note["reason"].as_str().unwrap()
                )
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
fn server_shows_each_note_once() {
    let (mut editor, sent) = open_and_take_outgoing(json!({}), vec![host_note()]);
    similar_asserts::assert_eq!(
        actual: sent
            .iter()
            .filter(|message| message["method"] == "window/showMessage")
            .map(|message| message["params"]["message"].clone())
            .filter(|message| *message == json!(host_note().wording()))
            .collect::<Vec<Value>>(),
        expected: vec![json!(host_note().wording())]
    );
    editor.replace_text(
        WORKFLOW,
        2,
        WORKFLOW_WITH_SCRIPT_EXECUTABLE_BIT_RULE_SKIPS,
    );
    similar_asserts::assert_eq!(actual: methods(&editor.analyze()), expected: Vec::<String>::new());
}

#[test]
fn server_sends_unchanged_notes_once_and_changed_notes_again() {
    let (mut editor, _) = open_and_take_outgoing(notes_capability(), Vec::new());
    editor.replace_text(
        WORKFLOW,
        2,
        &format!("{WORKFLOW_WITH_SCRIPT_EXECUTABLE_BIT_RULE_SKIPS}# edited\n"),
    );
    similar_asserts::assert_eq!(actual: methods(&editor.analyze()), expected: Vec::<String>::new());
    editor.replace_text(
        WORKFLOW,
        3,
        &WORKFLOW_WITH_SCRIPT_EXECUTABLE_BIT_RULE_SKIPS
            .replace("${{ vars.RUNNER }}", "ubuntu-latest"),
    );
    let sent = editor.analyze();
    similar_asserts::assert_eq!(actual: methods(&sent), expected: ["actionlint/analysisNotes"]);
    similar_asserts::assert_eq!(actual: &sent[0]["params"]["notes"], expected: &json!([]));
}

#[test]
fn disabled_rule_scripts_give_no_note_diagnostic_or_message() {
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
fn pwsh_step_under_rshellcheck_plugin_gets_unchecked_shell_note() {
    let (_, sent) =
        open_under_rshellcheck_and_take_outgoing(notes_capability(), WORKFLOW_WITH_A_PWSH_STEP);
    similar_asserts::assert_eq!(actual: methods(&sent), expected: ["actionlint/analysisNotes"]);
    let notes = &sent[0]["params"]["notes"];
    similar_asserts::assert_eq!(
        actual: json!([
            { "kind": notes[0]["kind"], "rules": notes[0]["rules"], "uri": notes[0]["locations"][0]["uri"] }
        ]),
        expected: json!([
            { "kind": "reason", "rules": null, "uri": uri_of(WORKFLOW) }
        ])
    );
    similar_asserts::assert_eq!(
        actual: &notes[0]["locations"][0]["range"]["start"],
        expected: &position_of(WORKFLOW_WITH_A_PWSH_STEP, "pwsh")
    );
}

#[test]
fn unevaluated_rshellcheck_step_sends_note_to_client_with_notes() {
    let (_, sent) = open_under_rshellcheck_and_take_outgoing(
        notes_capability(),
        WORKFLOW_WITH_BASH_STEP_THAT_PASSES_SCRIPT_PATH_AS_COMMAND_STRING,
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
                "rules": RSHELLCHECK_RULES_ON_BY_DEFAULT,
                "uri": uri_of(WORKFLOW)
            }
        ])
    );
    similar_asserts::assert_eq!(
        actual: &notes[0]["locations"][0]["range"]["start"],
        expected: &position_of(
            WORKFLOW_WITH_BASH_STEP_THAT_PASSES_SCRIPT_PATH_AS_COMMAND_STRING,
            "run: echo"
        )
    );
}

#[test]
fn unevaluated_rshellcheck_step_sends_message_to_client_without_notes() {
    let workflow = WORKFLOW_WITH_BASH_STEP_THAT_PASSES_SCRIPT_PATH_AS_COMMAND_STRING;
    let (_, with_the_capability) =
        open_under_rshellcheck_and_take_outgoing(notes_capability(), workflow);
    let note = with_the_capability[0]["params"]["notes"][0].clone();
    let (_, sent) = open_under_rshellcheck_and_take_outgoing(json!({}), workflow);
    similar_asserts::assert_eq!(
        actual: sent,
        expected: vec![json!({
            "jsonrpc": "2.0",
            "method": "window/showMessage",
            "params": {
                "type": 3,
                "message": format!(
                    "rule rshellcheck {}",
                    note["reason"].as_str().unwrap()
                )
            }
        })]
    );
}

#[test]
fn disabled_rshellcheck_rule_scripts_give_no_note_diagnostic_or_message() {
    let mut editor = Editor::in_workspace();
    editor.disk = disk(&[
        (".git/HEAD", ""),
        (
            ".github/actionlint.yaml",
            indoc! {r#"
                lint:
                  rules:
                    disable: [rshellcheck]
            "#},
        ),
    ]);
    run_rshellcheck_plugin_in(&mut editor);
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
