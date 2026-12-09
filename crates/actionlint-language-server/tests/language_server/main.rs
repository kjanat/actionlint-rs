use indoc::{formatdoc, indoc};
mod analysis_notes_in_editors;
mod environment_variable_rename;
mod fix_validity_during_rechecks;
mod superseded_analyses_during_remote_lookups;

use actionlint::RepositoryFileScope;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use actionlint::{
    CheckEnvironment, CommandLineSettings, CompiledComponentStorage, ConfigurationChoice,
    InMemoryFileSystem, InMemoryRemoteRepositoryFiles, PluginLimits, PluginRuntime, PluginSupport,
    RemoteFileCachePolicy, RemoteRepositoryFiles,
};
use actionlint_host_interfaces::{
    DirectoryEntry, EntryKindAfterFollowingLinks, FileSystem, FileSystemError, GitError,
    GitIgnoreFileMatches, GitRepository, GitWorkingTreeListing,
};
use actionlint_language_server::{LanguageServerError, LanguageServerHost, ServerExit, serve};
use lsp_server::{Connection, Message, Notification, Request, RequestId};
use serde_json::{Value, json};

const RECEIVE_DEADLINE: Duration = Duration::from_secs(20);
const ROOT_URI: &str = "file:///repository";
const WORKFLOW_PATH: &str = "/repository/.github/workflows/ci.yml";
const WORKFLOW_URI: &str = "file:///repository/.github/workflows/ci.yml";
const ACTION_URI: &str = "file:///repository/actions/setup/action.yml";
const CONFIGURATION_PATH: &str = "/repository/.github/actionlint.yaml";
const CONFIGURATION_URI: &str = "file:///repository/.github/actionlint.yaml";
const GIT_DIRECTORY_ENTRY: &str = "/repository/.git/HEAD";

const FIXABLE_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - uses: https://github.com/actions/checkout@v4
          - if: startsWith('refs/tags/', github.ref)
            run: echo tag
"#};

const WORKFLOW_WITH_SWAPPED_ARGUMENTS: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - uses: actions/checkout@v4
          - if: startsWith('refs/tags/', github.ref)
            run: echo tag
"#};

const LOCAL_ACTION_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - uses: actions/checkout@v4
          - uses: ./actions/setup
            with:
              version: 1
"#};

const ACTION_WITHOUT_INPUTS: &str = indoc! {r#"
    name: Setup
    description: Set up
    runs:
      using: composite
      steps:
        - run: echo setup
          shell: bash
"#};

const VENDOR_LOCK_IN_EXPLANATION: &str = indoc! {r#"
    vendor-lock-in (enabled by default)
      Report uses references that name a repository by URL
      subject: UsesReference, which occurs in each uses: of a step, and of a job that calls a reusable workflow
      code: repository-url-in-uses (error)
        effect on the run: the step or job fails when reached
        evidence, the runner source:
          https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionManager.cs#L1698
"#};

struct ReplaceableFileSystem {
    current: Mutex<InMemoryFileSystem>,
    text_file_reads: AtomicUsize,
}

impl ReplaceableFileSystem {
    fn new(files: InMemoryFileSystem) -> Arc<Self> {
        Arc::new(Self {
            current: Mutex::new(files),
            text_file_reads: AtomicUsize::new(0),
        })
    }

    fn replace(&self, files: InMemoryFileSystem) {
        *self.current.lock().unwrap() = files;
    }

    fn text_file_reads(&self) -> usize {
        self.text_file_reads.load(Ordering::SeqCst)
    }
}

impl FileSystem for ReplaceableFileSystem {
    fn entry_kind(
        &self,
        path: &Path,
    ) -> Result<Option<EntryKindAfterFollowingLinks>, FileSystemError> {
        self.current.lock().unwrap().entry_kind(path)
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError> {
        self.current.lock().unwrap().read_directory(path)
    }

    fn read_text_file(&self, path: &Path) -> Result<String, FileSystemError> {
        self.text_file_reads.fetch_add(1, Ordering::SeqCst);
        self.current.lock().unwrap().read_text_file(path)
    }

    fn working_directory(&self) -> Option<PathBuf> {
        self.current.lock().unwrap().working_directory()
    }

    fn path_with_symbolic_links_resolved(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
        self.current
            .lock()
            .unwrap()
            .path_with_symbolic_links_resolved(path)
    }
}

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

struct GatedGitRepository {
    started: mpsc::Sender<()>,
    released: Mutex<mpsc::Receiver<()>>,
}

impl GitRepository for GatedGitRepository {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        self.started.send(()).ok();
        self.released.lock().unwrap().recv().ok();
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

struct AnalysisGate {
    started: mpsc::Receiver<()>,
    release: mpsc::Sender<()>,
}

impl AnalysisGate {
    fn wait_until_an_analysis_starts(&self) {
        self.started.recv_timeout(RECEIVE_DEADLINE).unwrap();
    }

    fn release_the_analysis(&self) {
        self.release.send(()).unwrap();
    }
}

fn gated_git_repository() -> (GatedGitRepository, AnalysisGate) {
    let (started, started_receiver) = mpsc::channel();
    let (release, released) = mpsc::channel();
    (
        GatedGitRepository {
            started,
            released: Mutex::new(released),
        },
        AnalysisGate {
            started: started_receiver,
            release,
        },
    )
}

struct ListedGitRepository {
    ignored: BTreeSet<String>,
}

impl GitRepository for ListedGitRepository {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        Ok(GitWorkingTreeListing::Listed(Vec::new()))
    }

    fn paths_matched_by_ignore_files(
        &self,
        _directory: &Path,
        paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        Ok(GitIgnoreFileMatches::Matched(
            paths
                .iter()
                .filter(|path| self.ignored.contains(*path))
                .cloned()
                .collect(),
        ))
    }
}

struct PanickingGitRepository;

impl GitRepository for PanickingGitRepository {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        panic!("the analysis worker panics while it lists files");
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
    _directory: &Path,
) -> Box<dyn RemoteRepositoryFiles> {
    Box::new(InMemoryRemoteRepositoryFiles::new())
}

struct Client {
    connection: Connection,
    next_request: i32,
}

impl Client {
    fn request(&mut self, method: &str, params: Value) -> RequestId {
        self.next_request += 1;
        let id = RequestId::from(self.next_request);
        self.connection
            .sender
            .send(Message::Request(Request {
                id: id.clone(),
                method: method.to_owned(),
                params,
            }))
            .unwrap();
        id
    }

    fn notify(&self, method: &str, params: Value) {
        self.connection
            .sender
            .send(Message::Notification(Notification {
                method: method.to_owned(),
                params,
            }))
            .unwrap();
    }

    fn receive(&self) -> Value {
        let message = self
            .connection
            .receiver
            .recv_timeout(RECEIVE_DEADLINE)
            .unwrap();
        serde_json::to_value(message).unwrap()
    }

    fn expect_response(&self, id: &RequestId, result: Value) {
        assert_eq!(
            self.receive(),
            json!({ "id": serde_json::to_value(id).unwrap(), "result": result })
        );
    }

    fn expect_error(&self, id: &RequestId, code: i32, message: &str) {
        assert_eq!(
            self.receive(),
            json!({
                "id": serde_json::to_value(id).unwrap(),
                "error": { "code": code, "message": message }
            })
        );
    }

    fn expect_notification(&self, method: &str, params: Value) {
        assert_eq!(
            self.receive(),
            json!({ "method": method, "params": params })
        );
    }

    fn expect_diagnostics(&self, uri: &str, version: Option<i32>, diagnostics: Value) {
        let mut params = json!({ "uri": uri, "diagnostics": diagnostics });
        if let Some(version) = version {
            params["version"] = json!(version);
        }
        self.expect_notification("textDocument/publishDiagnostics", params);
    }

    fn expect_log(&self, kind: u8, message: &str) {
        self.expect_notification(
            "window/logMessage",
            json!({ "type": kind, "message": message }),
        );
    }

    fn initialize(&mut self, params: Value) -> Value {
        let id = self.request("initialize", params);
        let response = self.receive();
        assert_eq!(response["id"], serde_json::to_value(&id).unwrap());
        self.notify("initialized", json!({}));
        response["result"].clone()
    }

    fn open(&self, uri: &str, version: i32, text: &str) {
        self.notify(
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": uri, "languageId": "yaml", "version": version, "text": text } }),
        );
    }

    fn replace_text(&self, uri: &str, version: i32, text: &str) {
        self.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": uri, "version": version },
                "contentChanges": [{ "text": text }]
            }),
        );
    }

    fn request_code_actions(&mut self, uri: &str, range: Value) -> RequestId {
        self.request(
            "textDocument/codeAction",
            json!({ "textDocument": { "uri": uri }, "range": range, "context": { "diagnostics": [] } }),
        )
    }

    fn request_hover(&mut self, uri: &str, line: u32, character: u32) -> RequestId {
        self.request(
            "textDocument/hover",
            json!({ "textDocument": { "uri": uri }, "position": { "line": line, "character": character } }),
        )
    }

    fn shut_down(&mut self) {
        let id = self.request("shutdown", Value::Null);
        self.expect_response(&id, Value::Null);
        self.notify("exit", Value::Null);
    }
}

fn workspace_parameters() -> Value {
    json!({
        "processId": null,
        "capabilities": {},
        "workspaceFolders": [{ "uri": ROOT_URI, "name": "repository" }]
    })
}

type RemoteFilesForCheck =
    Box<dyn Fn(RemoteFileCachePolicy, &Path) -> Box<dyn RemoteRepositoryFiles> + Send + Sync>;

struct TestHost {
    file_system: Arc<ReplaceableFileSystem>,
    git: Arc<dyn GitRepository + Send + Sync>,
    plugin_runtime: PluginRuntime,
    remote_files: RemoteFilesForCheck,
}

impl LanguageServerHost for TestHost {
    fn check_environment(&self) -> CheckEnvironment<'_> {
        CheckEnvironment {
            file_system: &*self.file_system,
            git: &*self.git,
            platform_cache_directory: Some(PathBuf::from("/cache")),
            remote_files: &*self.remote_files,
            plugins: PluginSupport::RunComponents(self.plugin_runtime.clone()),
            repository_file_scope: RepositoryFileScope::WholeRepository,
        }
    }
}

fn run_server(
    file_system: &Arc<ReplaceableFileSystem>,
    script: impl FnOnce(&mut Client),
) -> Result<ServerExit, LanguageServerError> {
    run_server_with_settings(file_system, &CommandLineSettings::default(), script)
}

fn run_server_with_settings(
    file_system: &Arc<ReplaceableFileSystem>,
    settings: &CommandLineSettings,
    script: impl FnOnce(&mut Client),
) -> Result<ServerExit, LanguageServerError> {
    run_server_with_git_repository(file_system, Arc::new(NoGitRepository), settings, script)
}

fn process_memory_plugin_runtime() -> PluginRuntime {
    PluginRuntime::new(
        PluginLimits::default(),
        CompiledComponentStorage::ProcessMemory,
    )
}

fn run_server_with_git_repository(
    file_system: &Arc<ReplaceableFileSystem>,
    git: Arc<dyn GitRepository + Send + Sync>,
    settings: &CommandLineSettings,
    script: impl FnOnce(&mut Client),
) -> Result<ServerExit, LanguageServerError> {
    run_server_with_plugin_runtime(
        file_system,
        git,
        process_memory_plugin_runtime(),
        settings,
        script,
    )
}

fn run_server_with_plugin_runtime(
    file_system: &Arc<ReplaceableFileSystem>,
    git: Arc<dyn GitRepository + Send + Sync>,
    plugin_runtime: PluginRuntime,
    settings: &CommandLineSettings,
    script: impl FnOnce(&mut Client),
) -> Result<ServerExit, LanguageServerError> {
    run_server_with_host(
        TestHost {
            file_system: Arc::clone(file_system),
            git,
            plugin_runtime,
            remote_files: Box::new(no_remote_files),
        },
        settings,
        script,
    )
}

fn run_server_with_remote_files(
    file_system: &Arc<ReplaceableFileSystem>,
    remote_files: RemoteFilesForCheck,
    script: impl FnOnce(&mut Client),
) -> Result<ServerExit, LanguageServerError> {
    run_server_with_host(
        TestHost {
            file_system: Arc::clone(file_system),
            git: Arc::new(NoGitRepository),
            plugin_runtime: process_memory_plugin_runtime(),
            remote_files,
        },
        &CommandLineSettings::default(),
        script,
    )
}

fn run_server_with_host(
    host: TestHost,
    settings: &CommandLineSettings,
    script: impl FnOnce(&mut Client),
) -> Result<ServerExit, LanguageServerError> {
    let (server_connection, client_connection) = Connection::memory();
    thread::scope(|scope| {
        let server = scope.spawn(move || serve(&server_connection, host, settings));
        let mut client = Client {
            connection: client_connection,
            next_request: 0,
        };
        script(&mut client);
        drop(client);
        server.join().unwrap()
    })
}

fn range(start: (u32, u32), end: (u32, u32)) -> Value {
    json!({
        "start": { "line": start.0, "character": start.1 },
        "end": { "line": end.0, "character": end.1 }
    })
}

pub(crate) fn checkout_note_diagnostic(line: u32) -> Value {
    json!({
        "range": range((line, 14), (line, 33)),
        "severity": 3,
        "code": "analysis-incomplete",
        "source": "actionlint",
        "message": "\"actions/checkout@v4\" names no action or workflow file at its ref, so its contract is unknown"
    })
}

fn vendor_lock_in_diagnostic() -> Value {
    json!({
        "range": range((6, 14), (6, 52)),
        "severity": 1,
        "code": "repository-url-in-uses",
        "source": "actionlint",
        "message": indoc! {r#"
            uses names the repository by its github.com URL, and GitHub Actions reads only owner/repo[/path]@ref

            help: write "actions/checkout@v4""#}
    })
}

fn swapped_arguments_diagnostic() -> Value {
    json!({
        "range": range((7, 12), (7, 48)),
        "severity": 2,
        "code": "literal-searched-for-computed-affix",
        "source": "actionlint",
        "message": indoc! {r#"
            startsWith() tests whether the string literal "refs/tags/" starts with the second argument

            help: to test the second argument for the prefix "refs/tags/", swap the arguments"#}
    })
}

#[test]
fn a_session_publishes_diagnostics_explains_rules_offers_fixes_and_shuts_down() {
    let file_system = ReplaceableFileSystem::new(
        InMemoryFileSystem::new().with_file(WORKFLOW_PATH, FIXABLE_WORKFLOW),
    );
    let exit = run_server(&file_system, |client| {
        let result = client.initialize(workspace_parameters());
        assert_eq!(
            result,
            json!({
                "capabilities": {
                    "positionEncoding": "utf-16",
                    "textDocumentSync": { "openClose": true, "change": 2 },
                    "hoverProvider": true,
                    "codeActionProvider": { "codeActionKinds": ["quickfix", "quickfix.needs-review"] },
                    "renameProvider": { "prepareProvider": true }
                },
                "serverInfo": { "name": "actionlint", "version": env!("CARGO_PKG_VERSION") }
            })
        );
        client.open(WORKFLOW_URI, 1, FIXABLE_WORKFLOW);
        client.expect_diagnostics(
            WORKFLOW_URI,
            Some(1),
            json!([vendor_lock_in_diagnostic(), swapped_arguments_diagnostic()]),
        );

        let hover = client.request(
            "textDocument/hover",
            json!({ "textDocument": { "uri": WORKFLOW_URI }, "position": { "line": 6, "character": 20 } }),
        );
        client.expect_response(
            &hover,
            json!({
                "contents": {
                    "kind": "markdown",
                    "value": formatdoc!(
                        r#"
                            **vendor-lock-in** `repository-url-in-uses`

                            uses names the repository by its github.com URL, and GitHub Actions reads only owner/repo[/path]@ref

                            help: write "actions/checkout@v4"

                            ```text
                            {VENDOR_LOCK_IN_EXPLANATION}```"#
                    )
                },
                "range": range((6, 14), (6, 52))
            }),
        );
        let empty_hover = client.request(
            "textDocument/hover",
            json!({ "textDocument": { "uri": WORKFLOW_URI }, "position": { "line": 0, "character": 0 } }),
        );
        client.expect_response(&empty_hover, Value::Null);
        let distant_actions = client.request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": WORKFLOW_URI },
                "range": range((0, 0), (0, 2)),
                "context": { "diagnostics": [] }
            }),
        );
        client.expect_response(&distant_actions, json!([]));

        let actions = client.request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": WORKFLOW_URI },
                "range": range((6, 0), (7, 20)),
                "context": { "diagnostics": [] }
            }),
        );
        client.expect_response(
            &actions,
            json!([
                {
                    "title": "Write \"actions/checkout@v4\"",
                    "kind": "quickfix",
                    "diagnostics": [vendor_lock_in_diagnostic()],
                    "edit": { "changes": { WORKFLOW_URI: [
                        { "range": range((6, 14), (6, 52)), "newText": "actions/checkout@v4" }
                    ] } },
                    "isPreferred": true
                },
                {
                    "title": "Swap the arguments of startsWith()",
                    "kind": "quickfix.needs-review",
                    "diagnostics": [swapped_arguments_diagnostic()],
                    "edit": { "changes": { WORKFLOW_URI: [
                        { "range": range((7, 23), (7, 35)), "newText": "github.ref" },
                        { "range": range((7, 37), (7, 47)), "newText": "'refs/tags/'" }
                    ] } },
                    "isPreferred": false
                }
            ]),
        );

        client.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": WORKFLOW_URI, "version": 2 },
                "contentChanges": [
                    { "range": range((6, 14), (6, 52)), "text": "actions/checkout@v4" },
                    { "range": range((7, 23), (7, 47)), "text": "github.ref, 'refs/tags/'" }
                ]
            }),
        );
        client.expect_diagnostics(WORKFLOW_URI, Some(2), json!([checkout_note_diagnostic(6)]));
        let no_actions = client.request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": WORKFLOW_URI },
                "range": range((0, 0), (9, 0)),
                "context": { "diagnostics": [] }
            }),
        );
        client.expect_response(&no_actions, json!([]));
        client.shut_down();
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

#[test]
fn local_uses_resolve_against_open_buffers_before_the_disk() {
    let file_system = ReplaceableFileSystem::new(
        InMemoryFileSystem::new().with_file(WORKFLOW_PATH, LOCAL_ACTION_WORKFLOW),
    );
    let exit = run_server(&file_system, |client| {
        client.initialize(workspace_parameters());
        client.open(ACTION_URI, 3, ACTION_WITHOUT_INPUTS);
        client.expect_diagnostics(
            WORKFLOW_URI,
            None,
            json!([{
                "range": range((9, 10), (9, 17)),
                "severity": 2,
                "code": "input-not-declared-by-action",
                "source": "actionlint",
                "message": indoc! {r#"
                    input "version" is not declared by action "./actions/setup"

                    help: it accepts no inputs"#}
            }]),
        );
        client.expect_notification(
            "window/showMessage",
            json!({
                "type": 3,
                "message": "\"actions/checkout@v4\" names no action or workflow file at its ref, so its contract is unknown"
            }),
        );
        client.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": ACTION_URI, "version": 4 },
                "contentChanges": [{ "range": range((2, 0), (2, 0)), "text": indoc! {r#"
                    inputs:
                      version:
                        description: Version
                "#} }]
            }),
        );
        client.expect_diagnostics(WORKFLOW_URI, None, json!([]));
        client.notify(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": ACTION_URI } }),
        );
        client.expect_diagnostics(
            WORKFLOW_URI,
            None,
            json!([{
                "range": range((7, 14), (7, 29)),
                "severity": 1,
                "code": "local-action-not-found",
                "source": "actionlint",
                "message": "\"./actions/setup\" names directory \"actions/setup\", which has no action.yml, action.yaml or Dockerfile in this repository, and the step runs on a checkout of this repository"
            }]),
        );
        client.shut_down();
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

#[test]
fn configuration_changes_in_a_buffer_and_on_disk_reload_the_settings() {
    let repository = || {
        InMemoryFileSystem::new()
            .with_file(GIT_DIRECTORY_ENTRY, "")
            .with_file(WORKFLOW_PATH, LOCAL_ACTION_WORKFLOW)
            .with_file(
                "/repository/actions/setup/action.yml",
                ACTION_WITHOUT_INPUTS,
            )
    };
    let file_system = ReplaceableFileSystem::new(repository());
    let unknown_input = json!([{
        "range": range((9, 10), (9, 17)),
        "severity": 2,
        "code": "input-not-declared-by-action",
        "source": "actionlint",
        "message": indoc! {r#"
            input "version" is not declared by action "./actions/setup"

            help: it accepts no inputs"#}
    }, checkout_note_diagnostic(6)]);
    let only_the_note = json!([checkout_note_diagnostic(6)]);
    let exit = run_server(&file_system, |client| {
        let mut parameters = workspace_parameters();
        parameters["capabilities"] =
            json!({ "workspace": { "didChangeWatchedFiles": { "dynamicRegistration": true } } });
        client.initialize(parameters);
        assert_eq!(
            client.receive(),
            json!({
                "id": "actionlint-watched-files",
                "method": "client/registerCapability",
                "params": { "registrations": [{
                    "id": "actionlint-watched-files",
                    "method": "workspace/didChangeWatchedFiles",
                    "registerOptions": { "watchers": [
                        { "globPattern": "**/.github/actionlint.{yaml,yml,json,jsonc,toml}" },
                        { "globPattern": "**/.github/workflows/*.{yml,yaml}" },
                        { "globPattern": "**/action.{yml,yaml}" },
                        { "globPattern": "**/Dockerfile" }
                    ] }
                }] }
            })
        );
        client
            .connection
            .sender
            .send(Message::Response(lsp_server::Response {
                id: RequestId::from("actionlint-watched-files".to_owned()),
                response_result: Ok(Value::Null),
            }))
            .unwrap();
        client.open(WORKFLOW_URI, 1, LOCAL_ACTION_WORKFLOW);
        client.expect_diagnostics(WORKFLOW_URI, Some(1), unknown_input.clone());

        client.open(
            CONFIGURATION_URI,
            1,
            indoc! {r#"
                lint:
                  rules:
                    disable: [unknown-input]
            "#},
        );
        client.expect_diagnostics(WORKFLOW_URI, Some(1), only_the_note.clone());
        client.notify(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": CONFIGURATION_URI } }),
        );
        client.expect_diagnostics(WORKFLOW_URI, Some(1), unknown_input.clone());

        file_system.replace(repository().with_file(
            CONFIGURATION_PATH,
            indoc! {r#"
                lint:
                  rules:
                    disable: [unknown-input]
            "#},
        ));
        client.notify(
            "workspace/didChangeWatchedFiles",
            json!({ "changes": [{ "uri": CONFIGURATION_URI, "type": 1 }] }),
        );
        client.expect_diagnostics(WORKFLOW_URI, Some(1), only_the_note);

        file_system.replace(repository().with_file(CONFIGURATION_PATH, "lint: [\n"));
        client.notify(
            "workspace/didChangeWatchedFiles",
            json!({ "changes": [{ "uri": CONFIGURATION_URI, "type": 2 }] }),
        );
        let reloaded = client.receive();
        assert_eq!(reloaded["method"], "textDocument/publishDiagnostics");
        assert_eq!(reloaded["params"]["uri"], CONFIGURATION_URI);
        assert_eq!(
            reloaded["params"]["diagnostics"][0]["code"],
            "invalid-configuration-syntax"
        );
        client.expect_diagnostics(WORKFLOW_URI, Some(1), unknown_input.clone());
        client.shut_down();
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

#[test]
fn without_workspace_folders_the_open_documents_are_checked_as_named_files() {
    let file_system = ReplaceableFileSystem::new(InMemoryFileSystem::new());
    let exit = run_server(&file_system, |client| {
        client.initialize(json!({ "processId": null, "capabilities": {} }));
        client.open(WORKFLOW_URI, 7, FIXABLE_WORKFLOW);
        client.expect_diagnostics(
            WORKFLOW_URI,
            Some(7),
            json!([vendor_lock_in_diagnostic(), swapped_arguments_diagnostic()]),
        );
        client.notify(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": WORKFLOW_URI } }),
        );
        client.expect_diagnostics(WORKFLOW_URI, None, json!([]));
        client.shut_down();
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

#[test]
fn protocol_misuse_gets_errors_and_log_messages() {
    let file_system = ReplaceableFileSystem::new(
        InMemoryFileSystem::new()
            .with_file(GIT_DIRECTORY_ENTRY, "")
            .with_file(WORKFLOW_PATH, FIXABLE_WORKFLOW)
            .with_file("/repository/.github/actionlint.yaml/inside", "a directory"),
    );
    let exit = run_server(&file_system, |client| {
        let mut parameters = workspace_parameters();
        parameters["workspaceFolders"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "uri": "untitled:folder", "name": "unsaved" }));
        client.initialize(parameters);
        client.open("untitled:Untitled-1", 1, "on: push\n");
        client.expect_log(
            3,
            "untitled:Untitled-1 is not checked because it is not a file URI",
        );
        client.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": "untitled:Untitled-1", "version": 2 },
                "contentChanges": [{ "text": "on: pull_request\n" }]
            }),
        );
        client.expect_log(
            3,
            "untitled:Untitled-1 is not checked because it is not a file URI",
        );
        client.notify(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": "untitled:Untitled-1" } }),
        );
        client.expect_log(
            3,
            "untitled:Untitled-1 is not checked because it is not a file URI",
        );
        client.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": WORKFLOW_URI, "version": 2 },
                "contentChanges": [{ "text": "on: push\n" }]
            }),
        );
        client.expect_log(
            1,
            "file:///repository/.github/workflows/ci.yml changed without being opened first",
        );
        client.open(WORKFLOW_URI, 1, FIXABLE_WORKFLOW);
        client.expect_log(
            1,
            "the check failed: /repository/.github/actionlint.yaml: the configuration file is not a regular file",
        );
        client.expect_notification(
            "window/showMessage",
            json!({
                "type": 1,
                "message": "the check failed: /repository/.github/actionlint.yaml: the configuration file is not a regular file"
            }),
        );
        client.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": WORKFLOW_URI, "version": 2 },
                "contentChanges": [{ "range": range((3, 0), (1, 0)), "text": "" }]
            }),
        );
        client.expect_log(
            1,
            "a change of file:///repository/.github/workflows/ci.yml names range 3:0-1:0, which lies outside the document, so the server keeps the earlier text",
        );
        client.notify("textDocument/didOpen", json!({ "textDocument": 5 }));
        let logged = client.receive();
        assert_eq!(logged["method"], "window/logMessage");
        assert_eq!(logged["params"]["type"], 1);
        assert!(
            logged["params"]["message"]
                .as_str()
                .unwrap()
                .starts_with("the parameters of textDocument/didOpen are invalid: ")
        );
        client.notify("$/setTrace", json!({ "value": "off" }));
        let unknown = client.request("textDocument/completion", json!({}));
        client.expect_error(
            &unknown,
            -32601,
            "the server does not handle textDocument/completion",
        );
        let invalid_hover = client.request("textDocument/hover", json!({ "position": 1 }));
        let error = client.receive();
        assert_eq!(error["id"], serde_json::to_value(&invalid_hover).unwrap());
        assert_eq!(error["error"]["code"], -32602);
        let invalid_actions = client.request("textDocument/codeAction", json!({}));
        let error = client.receive();
        assert_eq!(error["id"], serde_json::to_value(&invalid_actions).unwrap());
        assert_eq!(error["error"]["code"], -32602);
        let other_file_actions = client.request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": "file:///elsewhere.yml" },
                "range": range((0, 0), (0, 0)),
                "context": { "diagnostics": [] }
            }),
        );
        client.expect_response(&other_file_actions, json!([]));
        let non_file_actions = client.request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": "untitled:Untitled-1" },
                "range": range((0, 0), (0, 0)),
                "context": { "diagnostics": [] }
            }),
        );
        client.expect_response(&non_file_actions, json!([]));
        for uri in ["untitled:Untitled-1", "file:///elsewhere.yml"] {
            let hover = client.request(
                "textDocument/hover",
                json!({ "textDocument": { "uri": uri }, "position": { "line": 0, "character": 0 } }),
            );
            client.expect_response(&hover, Value::Null);
        }
        let shutdown = client.request("shutdown", Value::Null);
        client.expect_response(&shutdown, Value::Null);
        let late = client.request("textDocument/hover", json!({}));
        client.expect_error(
            &late,
            -32600,
            "textDocument/hover arrived after the shutdown request",
        );
        client.notify("exit", Value::Null);
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

#[test]
fn exit_without_shutdown_and_a_closed_connection_are_reported() {
    let file_system = ReplaceableFileSystem::new(InMemoryFileSystem::new());
    let exit = run_server(&file_system, |client| {
        client.initialize(workspace_parameters());
        client.notify("exit", Value::Null);
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitWithoutShutdownRequest);

    let closed = run_server(&file_system, |client| {
        client.initialize(workspace_parameters());
    });
    assert!(matches!(
        closed,
        Err(LanguageServerError::ConnectionClosedBeforeExit)
    ));

    let invalid = run_server(&file_system, |client| {
        client.request("initialize", json!({ "capabilities": 3 }));
    });
    assert!(matches!(
        invalid,
        Err(LanguageServerError::InvalidInitializeParameters(_))
    ));

    let never_initialized = run_server(&file_system, |client| {
        let id = client.request("initialize", workspace_parameters());
        assert_eq!(client.receive()["id"], serde_json::to_value(&id).unwrap());
    });
    assert!(matches!(
        never_initialized,
        Err(LanguageServerError::Protocol(_))
    ));

    let not_initialize = run_server(&file_system, |client| {
        client.notify("initialized", json!({}));
    });
    assert!(matches!(
        not_initialize,
        Err(LanguageServerError::Protocol(_))
    ));
}

const UNNAMED_STEP_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - run: echo unnamed
"#};

fn example_plugin_component(file_name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("../wasm32-wasip2/release")
        .join(file_name);
    assert!(
        path.is_file(),
        "{}: `mise run plugins:examples` builds the example plugin components",
        path.display()
    );
    path
}

impl Client {
    fn published_codes(&self, uri: &str, version: i32) -> Vec<String> {
        let notification = self.receive();
        assert_eq!(notification["method"], "textDocument/publishDiagnostics");
        assert_eq!(notification["params"]["uri"], uri);
        assert_eq!(notification["params"]["version"], version);
        notification["params"]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|diagnostic| diagnostic["code"].as_str().unwrap().to_owned())
            .collect()
    }
}

#[test]
fn a_plugin_compiles_once_per_server_and_again_after_its_component_file_changes() {
    let component = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "language-server-plugin-{}.wasm",
        std::process::id()
    ));
    let step_name_required =
        example_plugin_component("actionlint_example_step_name_required_plugin.wasm");
    let misbehaving = example_plugin_component("actionlint_example_misbehaving_plugin.wasm");
    std::fs::copy(&step_name_required, &component).unwrap();
    let file_system = ReplaceableFileSystem::new(
        InMemoryFileSystem::new()
            .with_file(GIT_DIRECTORY_ENTRY, "")
            .with_file(WORKFLOW_PATH, UNNAMED_STEP_WORKFLOW),
    );
    let settings = CommandLineSettings {
        plugin_components: vec![component.clone()],
        ..CommandLineSettings::default()
    };
    let plugin_runtime = process_memory_plugin_runtime();
    let observed_runtime = plugin_runtime.clone();
    let exit = run_server_with_plugin_runtime(
        &file_system,
        Arc::new(NoGitRepository),
        plugin_runtime,
        &settings,
        |client| {
            client.initialize(workspace_parameters());
            client.open(WORKFLOW_URI, 1, UNNAMED_STEP_WORKFLOW);
            assert_eq!(
                client.published_codes(WORKFLOW_URI, 1),
                ["missing-step-name"]
            );
            for version in 2..=3 {
                client.replace_text(
                    WORKFLOW_URI,
                    version,
                    &format!("{UNNAMED_STEP_WORKFLOW}# edit {version}\n"),
                );
                assert_eq!(
                    client.published_codes(WORKFLOW_URI, version),
                    ["missing-step-name"]
                );
            }
            assert_eq!(observed_runtime.compilation_count(), 1);
            std::fs::copy(&misbehaving, &component).unwrap();
            client.replace_text(WORKFLOW_URI, 4, UNNAMED_STEP_WORKFLOW);
            assert_eq!(client.published_codes(WORKFLOW_URI, 4), ["declared-code"]);
            assert_eq!(observed_runtime.compilation_count(), 2);
            std::fs::copy(&step_name_required, &component).unwrap();
            client.replace_text(WORKFLOW_URI, 5, UNNAMED_STEP_WORKFLOW);
            assert_eq!(
                client.published_codes(WORKFLOW_URI, 5),
                ["missing-step-name"]
            );
            assert_eq!(observed_runtime.compilation_count(), 2);
            client.shut_down();
        },
    );
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
    std::fs::remove_file(&component).unwrap();
}

fn expect_check_failure(client: &Client, failure_prefix: &str, shown: bool) {
    let logged = client.receive();
    assert_eq!(logged["method"], "window/logMessage");
    assert_eq!(logged["params"]["type"], 1);
    let message = logged["params"]["message"].as_str().unwrap().to_owned();
    assert!(message.starts_with(failure_prefix), "{message}");
    if shown {
        assert_eq!(
            client.receive(),
            json!({
                "method": "window/showMessage",
                "params": { "type": 1, "message": message }
            })
        );
    }
}

#[test]
fn a_plugin_that_cannot_load_fails_the_check_with_a_log_message_and_one_message_per_failure() {
    let missing = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "language-server-missing-plugin-{}.wasm",
        std::process::id()
    ));
    let step_name_required =
        example_plugin_component("actionlint_example_step_name_required_plugin.wasm");
    let file_system = ReplaceableFileSystem::new(
        InMemoryFileSystem::new()
            .with_file(GIT_DIRECTORY_ENTRY, "")
            .with_file(WORKFLOW_PATH, UNNAMED_STEP_WORKFLOW),
    );
    let settings = CommandLineSettings {
        plugin_components: vec![missing.clone()],
        ..CommandLineSettings::default()
    };
    let failure_prefix = format!(
        "the check failed: plugin component {} cannot be read: ",
        missing.display()
    );
    let exit = run_server_with_settings(&file_system, &settings, |client| {
        client.initialize(workspace_parameters());
        client.open(WORKFLOW_URI, 1, UNNAMED_STEP_WORKFLOW);
        expect_check_failure(client, &failure_prefix, true);
        client.replace_text(WORKFLOW_URI, 2, UNNAMED_STEP_WORKFLOW);
        expect_check_failure(client, &failure_prefix, false);
        std::fs::copy(&step_name_required, &missing).unwrap();
        client.replace_text(WORKFLOW_URI, 3, UNNAMED_STEP_WORKFLOW);
        assert_eq!(
            client.published_codes(WORKFLOW_URI, 3),
            ["missing-step-name"]
        );
        std::fs::remove_file(&missing).unwrap();
        client.replace_text(WORKFLOW_URI, 4, UNNAMED_STEP_WORKFLOW);
        expect_check_failure(client, &failure_prefix, true);
        client.shut_down();
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

#[test]
fn the_configuration_choice_of_the_settings_applies_to_every_check() {
    let file_system = ReplaceableFileSystem::new(
        InMemoryFileSystem::new()
            .with_file(GIT_DIRECTORY_ENTRY, "")
            .with_file(WORKFLOW_PATH, LOCAL_ACTION_WORKFLOW)
            .with_file(
                "/repository/actions/setup/action.yml",
                ACTION_WITHOUT_INPUTS,
            )
            .with_file(
                "/elsewhere/strict.yaml",
                indoc! {r#"
                    lint:
                      rules:
                        disable: [unknown-input]
                "#},
            ),
    );
    let settings = CommandLineSettings {
        configuration: ConfigurationChoice::UseFile(PathBuf::from("/elsewhere/strict.yaml")),
        ..CommandLineSettings::default()
    };
    let exit = run_server_with_settings(&file_system, &settings, |client| {
        client.initialize(workspace_parameters());
        client.open(WORKFLOW_URI, 1, LOCAL_ACTION_WORKFLOW);
        client.open(ACTION_URI, 1, ACTION_WITHOUT_INPUTS);
        client.shut_down();
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

#[test]
fn requests_are_answered_during_analyses_and_only_the_latest_change_publishes() {
    let file_system = ReplaceableFileSystem::new(InMemoryFileSystem::new());
    let (git, gate) = gated_git_repository();
    let exit = run_server_with_git_repository(
        &file_system,
        Arc::new(git),
        &CommandLineSettings::default(),
        move |client| {
            client.initialize(workspace_parameters());
            client.open(WORKFLOW_URI, 1, FIXABLE_WORKFLOW);
            gate.wait_until_an_analysis_starts();
            let hover = client.request_hover(WORKFLOW_URI, 6, 20);
            client.expect_response(&hover, Value::Null);
            client.replace_text(WORKFLOW_URI, 2, "on: push\n");
            gate.wait_until_an_analysis_starts();
            client.replace_text(WORKFLOW_URI, 3, WORKFLOW_WITH_SWAPPED_ARGUMENTS);
            gate.wait_until_an_analysis_starts();
            let hover = client.request_hover(WORKFLOW_URI, 6, 20);
            client.expect_response(&hover, Value::Null);
            for _ in 1..=3 {
                gate.release_the_analysis();
            }
            client.expect_diagnostics(
                WORKFLOW_URI,
                Some(3),
                json!([swapped_arguments_diagnostic(), checkout_note_diagnostic(6)]),
            );

            client.replace_text(WORKFLOW_URI, 4, FIXABLE_WORKFLOW);
            gate.wait_until_an_analysis_starts();
            let pending = client.request_code_actions(WORKFLOW_URI, range((0, 0), (9, 0)));
            let response = client.receive();
            assert_eq!(response["id"], serde_json::to_value(&pending).unwrap());
            assert_eq!(
                response["result"].as_array().map(|actions| actions
                    .iter()
                    .map(|action| action["title"].clone())
                    .collect::<Vec<_>>()),
                Some(vec![json!("Swap the arguments of startsWith()")])
            );
            gate.release_the_analysis();
            client.expect_diagnostics(
                WORKFLOW_URI,
                Some(4),
                json!([vendor_lock_in_diagnostic(), swapped_arguments_diagnostic()]),
            );
            let current = client.request_code_actions(WORKFLOW_URI, range((0, 0), (9, 0)));
            let response = client.receive();
            assert_eq!(response["id"], serde_json::to_value(&current).unwrap());
            assert_eq!(response["result"].as_array().map(Vec::len), Some(2));
            assert!(gate.started.try_recv().is_err());
            client.shut_down();
        },
    );
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

#[test]
fn a_change_during_a_running_analysis_cancels_it_before_it_reads_a_document() {
    let file_system = ReplaceableFileSystem::new(InMemoryFileSystem::new().with_file(
        "/repository/actions/setup/action.yml",
        ACTION_WITHOUT_INPUTS,
    ));
    let (git, gate) = gated_git_repository();
    let reads = Arc::clone(&file_system);
    let exit = run_server_with_git_repository(
        &file_system,
        Arc::new(git),
        &CommandLineSettings::default(),
        move |client| {
            client.initialize(workspace_parameters());
            client.open(WORKFLOW_URI, 1, FIXABLE_WORKFLOW);
            gate.wait_until_an_analysis_starts();
            client.replace_text(WORKFLOW_URI, 2, WORKFLOW_WITH_SWAPPED_ARGUMENTS);
            let hover = client.request_hover(WORKFLOW_URI, 6, 20);
            client.expect_response(&hover, Value::Null);
            gate.release_the_analysis();
            gate.wait_until_an_analysis_starts();
            assert_eq!(reads.text_file_reads(), 0);
            gate.release_the_analysis();
            client.expect_diagnostics(
                WORKFLOW_URI,
                Some(2),
                json!([swapped_arguments_diagnostic(), checkout_note_diagnostic(6)]),
            );
            assert_eq!(reads.text_file_reads(), 1);
            client.shut_down();
        },
    );
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

#[test]
fn code_action_edits_carry_the_document_version_when_the_client_supports_document_changes() {
    let file_system = ReplaceableFileSystem::new(InMemoryFileSystem::new());
    let exit = run_server(&file_system, |client| {
        let mut parameters = workspace_parameters();
        parameters["capabilities"] =
            json!({ "workspace": { "workspaceEdit": { "documentChanges": true } } });
        client.initialize(parameters);
        client.open(WORKFLOW_URI, 5, FIXABLE_WORKFLOW);
        client.expect_diagnostics(
            WORKFLOW_URI,
            Some(5),
            json!([vendor_lock_in_diagnostic(), swapped_arguments_diagnostic()]),
        );
        let actions = client.request_code_actions(WORKFLOW_URI, range((6, 0), (7, 20)));
        client.expect_response(
            &actions,
            json!([
                {
                    "title": "Write \"actions/checkout@v4\"",
                    "kind": "quickfix",
                    "diagnostics": [vendor_lock_in_diagnostic()],
                    "edit": { "documentChanges": [{
                        "textDocument": { "uri": WORKFLOW_URI, "version": 5 },
                        "edits": [{ "range": range((6, 14), (6, 52)), "newText": "actions/checkout@v4" }]
                    }] },
                    "isPreferred": true
                },
                {
                    "title": "Swap the arguments of startsWith()",
                    "kind": "quickfix.needs-review",
                    "diagnostics": [swapped_arguments_diagnostic()],
                    "edit": { "documentChanges": [{
                        "textDocument": { "uri": WORKFLOW_URI, "version": 5 },
                        "edits": [
                            { "range": range((7, 23), (7, 35)), "newText": "github.ref" },
                            { "range": range((7, 37), (7, 47)), "newText": "'refs/tags/'" }
                        ]
                    }] },
                    "isPreferred": false
                }
            ]),
        );
        client.shut_down();
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

#[test]
fn a_failed_recheck_withdraws_only_the_fixes_whose_inputs_changed() {
    let repository = || InMemoryFileSystem::new().with_file(GIT_DIRECTORY_ENTRY, "");
    let file_system = ReplaceableFileSystem::new(repository());
    let exit = run_server(&file_system, |client| {
        client.initialize(workspace_parameters());
        client.open(WORKFLOW_URI, 1, FIXABLE_WORKFLOW);
        client.expect_diagnostics(
            WORKFLOW_URI,
            Some(1),
            json!([vendor_lock_in_diagnostic(), swapped_arguments_diagnostic()]),
        );
        let offered_fixes = |client: &mut Client| {
            let actions = client.request_code_actions(WORKFLOW_URI, range((6, 0), (7, 20)));
            let response = client.receive();
            assert_eq!(response["id"], serde_json::to_value(&actions).unwrap());
            response["result"].as_array().map(Vec::len)
        };
        assert_eq!(offered_fixes(client), Some(2));

        file_system.replace(
            repository().with_file("/repository/.github/actionlint.yaml/inside", "a directory"),
        );
        client.notify(
            "workspace/didChangeWatchedFiles",
            json!({ "changes": [{ "uri": "file:///repository/.github/workflows/other.yml", "type": 1 }] }),
        );
        client.expect_log(
            1,
            "the check failed: /repository/.github/actionlint.yaml: the configuration file is not a regular file",
        );
        client.expect_notification(
            "window/showMessage",
            json!({
                "type": 1,
                "message": "the check failed: /repository/.github/actionlint.yaml: the configuration file is not a regular file"
            }),
        );
        assert_eq!(offered_fixes(client), Some(2));

        client.notify(
            "workspace/didChangeWatchedFiles",
            json!({ "changes": [{ "uri": CONFIGURATION_URI, "type": 1 }] }),
        );
        client.expect_log(
            1,
            "the check failed: /repository/.github/actionlint.yaml: the configuration file is not a regular file",
        );
        assert_eq!(offered_fixes(client), Some(0));
        client.shut_down();
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

#[test]
fn a_workflow_that_exists_only_in_a_buffer_is_checked_in_a_git_workspace() {
    let file_system =
        ReplaceableFileSystem::new(InMemoryFileSystem::new().with_file(GIT_DIRECTORY_ENTRY, ""));
    let git = ListedGitRepository {
        ignored: BTreeSet::from([".github/workflows/ignored.yml".to_owned()]),
    };
    let exit = run_server_with_git_repository(
        &file_system,
        Arc::new(git),
        &CommandLineSettings::default(),
        |client| {
            client.initialize(workspace_parameters());
            client.open(
                "file:///repository/.github/workflows/ignored.yml",
                1,
                FIXABLE_WORKFLOW,
            );
            client.open(WORKFLOW_URI, 1, FIXABLE_WORKFLOW);
            client.expect_diagnostics(
                WORKFLOW_URI,
                Some(1),
                json!([vendor_lock_in_diagnostic(), swapped_arguments_diagnostic()]),
            );
            client.shut_down();
        },
    );
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

#[test]
fn a_panic_in_the_analysis_worker_ends_the_session() {
    let file_system = ReplaceableFileSystem::new(InMemoryFileSystem::new());
    let exit = run_server_with_git_repository(
        &file_system,
        Arc::new(PanickingGitRepository),
        &CommandLineSettings::default(),
        |client| {
            client.initialize(workspace_parameters());
            client.open(WORKFLOW_URI, 1, FIXABLE_WORKFLOW);
            assert!(
                client
                    .connection
                    .receiver
                    .recv_timeout(RECEIVE_DEADLINE)
                    .is_err_and(|error| error.is_disconnected())
            );
        },
    );
    assert!(matches!(
        exit,
        Err(LanguageServerError::AnalysisWorkerStopped)
    ));
}

#[test]
fn exit_returns_while_an_analysis_still_runs() {
    let file_system = ReplaceableFileSystem::new(InMemoryFileSystem::new());
    let (git, gate) = gated_git_repository();
    let exit = run_server_with_git_repository(
        &file_system,
        Arc::new(git),
        &CommandLineSettings::default(),
        move |client| {
            client.initialize(workspace_parameters());
            client.open(WORKFLOW_URI, 1, FIXABLE_WORKFLOW);
            gate.wait_until_an_analysis_starts();
            client.shut_down();
            assert!(
                client
                    .connection
                    .receiver
                    .recv_timeout(RECEIVE_DEADLINE)
                    .is_err_and(|error| error.is_disconnected())
            );
            gate.release_the_analysis();
        },
    );
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}
