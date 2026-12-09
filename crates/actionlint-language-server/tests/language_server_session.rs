use std::path::{Path, PathBuf};

use actionlint::{
    CheckEnvironment, CommandLineSettings, InMemoryFileSystem, InMemoryRemoteRepositoryFiles,
    PluginSupport, RemoteFileCachePolicy, RemoteRepositoryFiles, RepositoryFileScope,
};
use actionlint_host_interfaces::{
    GitError, GitIgnoreFileMatches, GitRepository, GitWorkingTreeListing,
};
use actionlint_language_server::{
    AnalysisNote, AnalysisSnapshot, ClientMessageOutcome, JsonRpcMessage, LanguageServerSession,
    RuleUnavailabilityReason, ServerExit, analyze_snapshot,
};
use indoc::indoc;
use serde_json::{Value, json};

const WORKFLOW_URI: &str = "file:///workspace/.github/workflows/ci.yml";

const DEFECTIVE_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        timeout-minutes: 5
        env:
          GREETING: hello
        steps:
          - uses: https://github.com/actions/checkout@v4
          - run: echo "$GREETING"
"#};

struct NoGitRepository;

impl GitRepository for NoGitRepository {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        Ok(GitWorkingTreeListing::NotInsideWorkingTree)
    }

    fn paths_matched_by_ignore_files(
        &self,
        _directory: &Path,
        _paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        Ok(GitIgnoreFileMatches::NotInsideWorkingTree)
    }
}

fn no_remote_files(
    _policy: RemoteFileCachePolicy,
    _cache_directory: &Path,
) -> Box<dyn RemoteRepositoryFiles> {
    Box::new(InMemoryRemoteRepositoryFiles::new())
}

fn host_notes() -> Vec<AnalysisNote> {
    vec![AnalysisNote::RuleLimitedHere {
        rule: "executable-bit".to_owned(),
        reason: RuleUnavailabilityReason::NeedsGitFileModes,
    }]
}

fn analyze_in_memory(session: &mut LanguageServerSession, snapshot: &AnalysisSnapshot) {
    let file_system = InMemoryFileSystem::new();
    let environment = CheckEnvironment {
        file_system: &file_system,
        git: &NoGitRepository,
        platform_cache_directory: Some(PathBuf::from("/cache")),
        remote_files: &no_remote_files,
        plugins: PluginSupport::ReportConfiguredPluginsAsUnavailable,
        repository_file_scope: RepositoryFileScope::SuppliedFilesOnly,
    };
    let completed = analyze_snapshot(
        &environment,
        &CommandLineSettings::default(),
        snapshot,
        &host_notes(),
    );
    session.complete_analysis(completed).unwrap();
}

fn send(session: &mut LanguageServerSession, message: Value) -> Vec<Value> {
    let message = JsonRpcMessage::from_json_text(&message.to_string()).unwrap();
    assert_eq!(
        session.handle_client_message(message).unwrap(),
        ClientMessageOutcome::KeepServing
    );
    sent(session)
}

fn sent(session: &mut LanguageServerSession) -> Vec<Value> {
    session
        .take_outgoing_messages()
        .iter()
        .map(|message| serde_json::from_str(&message.to_json_text().unwrap()).unwrap())
        .collect()
}

fn position_of(text: &str, needle: &str) -> Value {
    let offset = text.find(needle).unwrap();
    let before = &text[..offset];
    let line_start = before.rfind('\n').map_or(0, |index| index + 1);
    json!({ "line": before.matches('\n').count(), "character": offset - line_start })
}

#[test]
fn a_session_without_a_transport_publishes_fixes_hovers_and_renames() {
    let mut session = LanguageServerSession::new(None).unwrap();
    let initialized = send(
        &mut session,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "processId": null,
                "workspaceFolders": [{ "uri": "file:///workspace", "name": "workspace" }],
                "capabilities": {
                    "workspace": { "workspaceEdit": { "documentChanges": true } },
                    "textDocument": { "publishDiagnostics": { "dataSupport": true } },
                    "experimental": { "actionlint/analysisNotes": true }
                }
            }
        }),
    );
    assert_eq!(initialized[0]["id"], 1);
    assert_eq!(
        initialized[0]["result"]["capabilities"]["renameProvider"],
        json!({ "prepareProvider": true })
    );
    assert_eq!(
        send(
            &mut session,
            json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} })
        ),
        Vec::<Value>::new()
    );

    send(
        &mut session,
        json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": WORKFLOW_URI, "languageId": "yaml", "version": 1, "text": DEFECTIVE_WORKFLOW
            } }
        }),
    );
    let superseded = session.take_analyses_to_start();
    send(
        &mut session,
        json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": WORKFLOW_URI, "version": 2 },
                "contentChanges": [{ "text": DEFECTIVE_WORKFLOW }]
            }
        }),
    );
    let current = session.take_analyses_to_start();
    analyze_in_memory(&mut session, &superseded[0]);
    assert_eq!(sent(&mut session), Vec::<Value>::new());
    analyze_in_memory(&mut session, &current[0]);
    let published = sent(&mut session);
    assert_eq!(
        published
            .iter()
            .map(|message| message["method"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "textDocument/publishDiagnostics",
            "actionlint/analysisNotes"
        ]
    );
    let diagnostics = &published[0]["params"];
    assert_eq!(diagnostics["uri"], WORKFLOW_URI);
    assert_eq!(diagnostics["version"], 2);
    let vendor_lock_in = &diagnostics["diagnostics"][0];
    assert_eq!(vendor_lock_in["code"], "repository-url-in-uses");
    assert_eq!(
        vendor_lock_in["data"],
        json!({
            "rule": "vendor-lock-in",
            "statement": "uses names the repository by its github.com URL, and GitHub Actions reads only owner/repo[/path]@ref",
            "help": "write \"actions/checkout@v4\""
        })
    );
    assert_eq!(
        published[1]["params"],
        json!({ "notes": [
            {
                "kind": "analysis-incomplete",
                "reason": "\"https://github.com/actions/checkout@v4\" names a host other than github.com, so its contract is unknown",
                "locations": [{ "uri": WORKFLOW_URI, "range": vendor_lock_in["range"] }]
            },
            { "kind": "rule-limited-here", "rule": "executable-bit", "reason": "needs-git-file-modes" }
        ] })
    );

    let fixes = send(
        &mut session,
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "textDocument/codeAction",
            "params": {
                "textDocument": { "uri": WORKFLOW_URI },
                "range": vendor_lock_in["range"],
                "context": { "diagnostics": [] }
            }
        }),
    );
    assert_eq!(
        fixes[0]["result"][0]["edit"],
        json!({ "documentChanges": [{
            "textDocument": { "uri": WORKFLOW_URI, "version": 2 },
            "edits": [{ "range": vendor_lock_in["range"], "newText": "actions/checkout@v4" }]
        }] })
    );

    let hover = send(
        &mut session,
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "textDocument/hover",
            "params": {
                "textDocument": { "uri": WORKFLOW_URI },
                "position": vendor_lock_in["range"]["start"]
            }
        }),
    );
    assert!(
        hover[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap()
            .starts_with("**vendor-lock-in** `repository-url-in-uses`")
    );

    let greeting = position_of(DEFECTIVE_WORKFLOW, "GREETING: hello");
    let prepared = send(
        &mut session,
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "textDocument/prepareRename",
            "params": { "textDocument": { "uri": WORKFLOW_URI }, "position": greeting }
        }),
    );
    assert_eq!(prepared[0]["result"]["placeholder"], "GREETING");
    let renamed = send(
        &mut session,
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "textDocument/rename",
            "params": {
                "textDocument": { "uri": WORKFLOW_URI },
                "position": greeting,
                "newName": "SALUTATION"
            }
        }),
    );
    let edits = &renamed[0]["result"]["documentChanges"][0];
    assert_eq!(
        edits["textDocument"],
        json!({ "uri": WORKFLOW_URI, "version": 2 })
    );
    assert_eq!(
        edits["edits"],
        json!([
            {
                "range": { "start": greeting, "end": { "line": greeting["line"], "character": 14 } },
                "newText": "SALUTATION"
            },
            {
                "range": {
                    "start": position_of(DEFECTIVE_WORKFLOW, "GREETING\""),
                    "end": { "line": 10, "character": 28 }
                },
                "newText": "SALUTATION"
            }
        ])
    );

    let shutdown = send(
        &mut session,
        json!({ "jsonrpc": "2.0", "id": 6, "method": "shutdown" }),
    );
    assert_eq!(
        shutdown,
        [json!({ "jsonrpc": "2.0", "id": 6, "result": null })]
    );
    let exit = JsonRpcMessage::from_json_text(r#"{"jsonrpc":"2.0","method":"exit"}"#).unwrap();
    assert_eq!(
        session.handle_client_message(exit).unwrap(),
        ClientMessageOutcome::Exit(ServerExit::ExitAfterShutdownRequest)
    );
}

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

fn published_after_opening(capabilities: Value, text: &str) -> Vec<Value> {
    let mut session = LanguageServerSession::new(None).unwrap();
    send(
        &mut session,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "workspaceFolders": [{ "uri": "file:///workspace", "name": "workspace" }],
                "capabilities": capabilities
            }
        }),
    );
    send(
        &mut session,
        json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": WORKFLOW_URI, "languageId": "yaml", "version": 1, "text": text
            } }
        }),
    );
    for snapshot in session.take_analyses_to_start() {
        analyze_in_memory(&mut session, &snapshot);
    }
    sent(&mut session)
}

#[test]
fn a_skipped_script_is_a_note_diagnostic_or_a_note_by_the_capability_of_the_client() {
    let skipped_step = json!({
        "start": { "line": 7, "character": 8 },
        "end": { "line": 8, "character": 19 }
    });
    let reason = "cannot check the run scripts under shell \"pwsh\", a shell other than bash and sh in /workspace/.github/workflows/ci.yml";
    let without_the_capability = published_after_opening(json!({}), WORKFLOW_WITH_A_PWSH_STEP);
    assert_eq!(
        without_the_capability,
        [
            json!({
                "jsonrpc": "2.0",
                "method": "textDocument/publishDiagnostics",
                "params": {
                    "uri": WORKFLOW_URI,
                    "version": 1,
                    "diagnostics": [{
                        "range": skipped_step,
                        "severity": 3,
                        "code": "analysis-incomplete",
                        "source": "actionlint",
                        "message": format!("rules invalid-output-file and shellcheck {reason}")
                    }]
                }
            }),
            json!({
                "jsonrpc": "2.0",
                "method": "window/showMessage",
                "params": { "type": 3, "message": "rule executable-bit reports less here (needs-git-file-modes)" }
            })
        ]
    );
    let with_the_capability = published_after_opening(
        json!({ "experimental": { "actionlint/analysisNotes": true } }),
        WORKFLOW_WITH_A_PWSH_STEP,
    );
    assert_eq!(
        with_the_capability,
        [json!({
            "jsonrpc": "2.0",
            "method": "actionlint/analysisNotes",
            "params": { "notes": [
                {
                    "kind": "rule-skipped",
                    "rules": ["invalid-output-file", "shellcheck"],
                    "reason": reason,
                    "locations": [{ "uri": WORKFLOW_URI, "range": skipped_step }]
                },
                { "kind": "rule-limited-here", "rule": "executable-bit", "reason": "needs-git-file-modes" }
            ] }
        })]
    );
}
