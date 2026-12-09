use indoc::indoc;
use serde_json::{Value, json};

use actionlint::InMemoryFileSystem;

use crate::{
    CONFIGURATION_PATH, GIT_DIRECTORY_ENTRY, ReplaceableFileSystem, ServerExit, WORKFLOW_PATH,
    WORKFLOW_URI, range, run_server,
};

const WORKFLOW_WITH_A_PWSH_STEP: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        timeout-minutes: 5
        steps:
          - run: Write-Output "$env:GITHUB_SHA"
            shell: pwsh
"#};

fn parameters(capabilities: Value) -> Value {
    json!({
        "processId": null,
        "capabilities": capabilities,
        "workspaceFolders": [{ "uri": "file:///repository", "name": "repository" }]
    })
}

fn repository_with(files: &[(&str, &str)]) -> std::sync::Arc<ReplaceableFileSystem> {
    ReplaceableFileSystem::new(
        files
            .iter()
            .fold(InMemoryFileSystem::new(), |files, (path, text)| {
                files.with_file(path, *text)
            }),
    )
}

const SKIPPED_REASON: &str = "cannot check the run scripts under shell \"pwsh\", a shell other than bash and sh in /repository/.github/workflows/ci.yml";

fn skipped_step_range() -> Value {
    range((7, 8), (8, 19))
}

#[test]
fn a_skipped_script_is_an_information_diagnostic_for_a_client_without_the_notes_capability() {
    let file_system = repository_with(&[
        (GIT_DIRECTORY_ENTRY, ""),
        (WORKFLOW_PATH, WORKFLOW_WITH_A_PWSH_STEP),
    ]);
    let exit = run_server(&file_system, |client| {
        client.initialize(parameters(json!({})));
        client.open(WORKFLOW_URI, 1, WORKFLOW_WITH_A_PWSH_STEP);
        client.expect_diagnostics(
            WORKFLOW_URI,
            Some(1),
            json!([{
                "range": skipped_step_range(),
                "severity": 3,
                "code": "analysis-incomplete",
                "source": "actionlint",
                "message": format!("rules invalid-output-file and shellcheck {SKIPPED_REASON}")
            }]),
        );
        let actions = client.request_code_actions(WORKFLOW_URI, skipped_step_range());
        client.expect_response(&actions, json!([]));
        let hover = client.request_hover(WORKFLOW_URI, 7, 10);
        client.expect_response(&hover, Value::Null);
        client.shut_down();
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

#[test]
fn a_client_with_the_notes_capability_gets_the_notification_and_no_note_diagnostic() {
    let file_system = repository_with(&[
        (GIT_DIRECTORY_ENTRY, ""),
        (WORKFLOW_PATH, WORKFLOW_WITH_A_PWSH_STEP),
    ]);
    let exit = run_server(&file_system, |client| {
        client.initialize(parameters(
            json!({ "experimental": { "actionlint/analysisNotes": true } }),
        ));
        client.open(WORKFLOW_URI, 1, WORKFLOW_WITH_A_PWSH_STEP);
        client.expect_notification(
            "actionlint/analysisNotes",
            json!({ "notes": [{
                "kind": "rule-skipped",
                "rules": ["invalid-output-file", "shellcheck"],
                "reason": SKIPPED_REASON,
                "locations": [{ "uri": WORKFLOW_URI, "range": skipped_step_range() }]
            }] }),
        );
        client.shut_down();
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

#[test]
fn the_scripts_of_disabled_rules_give_neither_a_note_diagnostic_nor_a_message() {
    let workflow = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            timeout-minutes: 5
            steps:
              - run: Write-Output "$env:GITHUB_SHA"
                shell: pwsh
              - if: startsWith('refs/tags/', github.ref)
                run: echo tag
    "#};
    let file_system = repository_with(&[
        (GIT_DIRECTORY_ENTRY, ""),
        (WORKFLOW_PATH, workflow),
        (
            CONFIGURATION_PATH,
            indoc! {r#"
                lint:
                  rules:
                    disable: [invalid-output-file, shellcheck]
            "#},
        ),
    ]);
    let exit = run_server(&file_system, |client| {
        client.initialize(parameters(json!({})));
        client.open(WORKFLOW_URI, 1, workflow);
        let published = client.receive();
        assert_eq!(published["method"], "textDocument/publishDiagnostics");
        assert_eq!(
            published["params"]["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .map(|diagnostic| diagnostic["code"].clone())
                .collect::<Vec<_>>(),
            [json!("literal-searched-for-computed-affix")]
        );
        client.shut_down();
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}
