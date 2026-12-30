mod superseded;

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use actionlint::CheckEnvironment;
use actionlint::CheckSettings;
use actionlint::ConfigurationChoice;
use actionlint::RunnerHostInputs;
use actionlint::host::GitError;
use actionlint::host::GitIgnoreFileMatches;
use actionlint::host::GitRepository;
use actionlint::host::GitWorkingTreeListing;
use actionlint::host::RemoteFileCachePolicy;
use actionlint::host::RemoteRepositoryFiles;
use actionlint::in_memory_check::RemoteDataFromCaller;
use actionlint::memory::InMemoryFileSystem;
use actionlint::memory::NoGitRepository;
use actionlint_github::runners::CalendarDate;
use actionlint_github::runners::WorkflowService;
use actionlint_linter::external::UnavailablePluginLoader;
use actionlint_lsp::ServerExit;
use actionlint_lsp::stdio::LanguageServerError;
use actionlint_lsp::stdio::LanguageServerHost;
use actionlint_lsp::stdio::serve;
use actionlint_semantic::RepositoryFileScope;
use indoc::indoc;
use lsp_server::Connection;
use lsp_server::Message;
use lsp_server::Notification;
use lsp_server::Request;
use lsp_server::RequestId;
use serde_json::Value;
use serde_json::json;

const RECEIVE_DEADLINE: Duration = Duration::from_secs(20);
const ROOT_URI: &str = "file:///repository";
const WORKFLOW_PATH: &str = "/repository/.github/workflows/ci.yml";
const WORKFLOW_URI: &str = "file:///repository/.github/workflows/ci.yml";

const WORKFLOW_WITH_SWAPPED_ARGUMENTS: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - if: startsWith('refs/tags/', github.ref)
            run: echo tag
"#};

const WORKFLOW_WITH_A_REPOSITORY_URL_AND_SWAPPED_ARGUMENTS: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - uses: https://github.com/octo/setup@0123456789abcdef0123456789abcdef01234567
          - if: startsWith('refs/tags/', github.ref)
            run: echo tag
"#};

const SWAPPED_ARGUMENTS: &str = "literal-searched-for-computed-affix";
const REPOSITORY_URL: &str = "repository-url-in-uses";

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

    fn git_ignored_paths(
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

    fn release_analysis(&self) {
        self.release.send(()).unwrap();
    }
}

fn git_repository_with_gate() -> (GatedGitRepository, AnalysisGate) {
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

struct PanickingGitRepository;

impl GitRepository for PanickingGitRepository {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        panic!("the analysis worker panics while it lists files");
    }

    fn git_ignored_paths(
        &self,
        _directory: &Path,
        _paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        Ok(GitIgnoreFileMatches::NotInsideWorkingTree)
    }
}

struct GitRepositoryPanickingOnceArmed {
    armed: Arc<AtomicBool>,
}

impl GitRepository for GitRepositoryPanickingOnceArmed {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        assert!(
            !self.armed.load(Ordering::SeqCst),
            "the rename worker panics while it lists files"
        );
        Ok(GitWorkingTreeListing::NotInsideWorkingTree)
    }

    fn git_ignored_paths(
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
    Box::new(RemoteDataFromCaller::new(
        Default::default(),
        Default::default(),
        "offline",
    ))
}

struct Client {
    connection: Connection,
    next_request: i32,
}

#[derive(Debug, PartialEq, Eq)]
struct Publication {
    uri: String,
    version: Option<i64>,
    codes: Vec<String>,
}

fn publication(version: i64, codes: &[&str]) -> Publication {
    Publication {
        uri: WORKFLOW_URI.to_owned(),
        version: Some(version),
        codes: codes.iter().map(|code| (*code).to_owned()).collect(),
    }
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

    fn request_allowing_notifications(
        &mut self,
        method: &str,
        params: Value,
        expected: fn(&Value) -> bool,
    ) -> Value {
        let id = self.request(method, params);
        loop {
            let message = self.receive();
            if message.get("id").is_none() && expected(&message) {
                continue;
            }
            similar_asserts::assert_eq!(actual: message["id"], expected: json!(id));
            assert!(message.get("method").is_none(), "{message}");
            return message;
        }
    }

    fn result_of(&self, id: &RequestId) -> Value {
        let response = self.receive();
        similar_asserts::assert_eq!(
            actual: &response["id"],
            expected: &serde_json::to_value(id).unwrap()
        );
        response["result"].clone()
    }

    fn receive_publication(&self) -> Publication {
        let notification = self.receive();
        similar_asserts::assert_eq!(
            actual: &notification["method"],
            expected: &json!("textDocument/publishDiagnostics")
        );
        Publication {
            uri: notification["params"]["uri"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            version: notification["params"]["version"].as_i64(),
            codes: notification["params"]["diagnostics"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|diagnostic| diagnostic["code"].as_str())
                .map(str::to_owned)
                .collect(),
        }
    }

    fn server_closed_connection(&self) -> bool {
        self.connection
            .receiver
            .recv_timeout(RECEIVE_DEADLINE)
            .is_err_and(|error| error.is_disconnected())
    }

    fn initialize(&mut self, params: Value) -> Value {
        let id = self.request("initialize", params);
        let result = self.result_of(&id);
        self.notify("initialized", json!({}));
        result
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

    fn whole_document_fix_kinds(&mut self, uri: &str) -> Vec<Value> {
        let id = self.request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": uri },
                "range": {
                    "start": { "line": 0, "character": 0 },
                    "end": { "line": u32::MAX, "character": 0 }
                },
                "context": { "diagnostics": [] }
            }),
        );
        self.result_of(&id)
            .as_array()
            .into_iter()
            .flatten()
            .map(|action| action["kind"].clone())
            .collect()
    }

    fn hover_at_start(&mut self, uri: &str) -> Value {
        let id = self.request(
            "textDocument/hover",
            json!({ "textDocument": { "uri": uri }, "position": { "line": 0, "character": 0 } }),
        );
        self.result_of(&id)
    }

    fn shut_down(&mut self) {
        self.shut_down_allowing_notifications(|_| false);
    }

    fn shut_down_allowing_notifications(&mut self, expected: fn(&Value) -> bool) {
        let response = self.request_allowing_notifications("shutdown", Value::Null, expected);
        similar_asserts::assert_eq!(actual: response.get("result"), expected: Some(&Value::Null));
        assert!(response.get("error").is_none(), "{response}");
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
    file_system: InMemoryFileSystem,
    git: Arc<dyn GitRepository + Send + Sync>,
    remote_files: RemoteFilesForCheck,
}

impl TestHost {
    fn with_files(file_system: InMemoryFileSystem) -> Self {
        Self {
            file_system,
            git: Arc::new(NoGitRepository),
            remote_files: Box::new(no_remote_files),
        }
    }

    fn with_git_repository(git: impl GitRepository + Send + Sync + 'static) -> Self {
        Self {
            git: Arc::new(git),
            ..Self::with_files(InMemoryFileSystem::new())
        }
    }
}

impl LanguageServerHost for TestHost {
    fn check_environment(&self) -> CheckEnvironment<'_> {
        CheckEnvironment {
            file_system: &self.file_system,
            git: &*self.git,
            platform_cache_directory: Some(PathBuf::from("/cache")),
            remote_files: &*self.remote_files,
            external_rule_provider_loader: &UnavailablePluginLoader,
            repository_file_scope: RepositoryFileScope::WholeRepository,
        }
    }

    fn today(&self) -> CalendarDate {
        CalendarDate::parse("2026-12-08").unwrap()
    }
}

const WORKFLOW_WITH_A_RETIRED_RUNNER_AND_NODE_RELEASE: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: [self-hosted, linux, arm]
        steps:
          - uses: actions/setup-node@v4
            with:
              node-version: 16
"#};

#[test]
fn analysis_assesses_runner_support_and_runtimes_on_host_date_unless_settings_name_one() {
    let codes_on = |settings: &CheckSettings| {
        let mut published = Vec::new();
        let mut notes = Vec::new();
        run_server(
            TestHost::with_files(InMemoryFileSystem::new()),
            settings,
            |client| {
                client.initialize(workspace_parameters());
                client.open(
                    WORKFLOW_URI,
                    1,
                    WORKFLOW_WITH_A_RETIRED_RUNNER_AND_NODE_RELEASE,
                );
                published.push(client.receive_publication());
                notes.push(client.receive()["method"].clone());
                client.shut_down();
            },
        )
        .unwrap();
        (published, notes)
    };
    let on_github_com = |assessment_date: Option<CalendarDate>| CheckSettings {
        runner_host_inputs: RunnerHostInputs {
            assessment_date,
            service: Some(WorkflowService::GitHubCom),
            ..RunnerHostInputs::default()
        },
        ..CheckSettings::default()
    };
    similar_asserts::assert_eq!(
        actual: [
            codes_on(&on_github_com(None)),
            codes_on(&on_github_com(CalendarDate::parse("2025-01-01"))),
        ],
        expected: [
            (
                vec![publication(1, &["unsupported", "support-ends"])],
                vec![json!("window/showMessage")],
            ),
            (
                vec![publication(1, &["support-ends"])],
                vec![json!("window/showMessage")],
            ),
        ]
    );
}

fn run_server(
    host: TestHost,
    settings: &CheckSettings,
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

fn run_server_without_files(
    script: impl FnOnce(&mut Client),
) -> Result<ServerExit, LanguageServerError> {
    run_server(
        TestHost::with_files(InMemoryFileSystem::new()),
        &CheckSettings::default(),
        script,
    )
}

#[test]
fn server_answers_initialize_analyses_opened_document_on_thread_and_exits() {
    let exit = run_server_without_files(|client| {
        let result = client.initialize(workspace_parameters());
        similar_asserts::assert_eq!(
            actual: &result["serverInfo"]["name"],
            expected: &json!("actionlint")
        );
        client.open(WORKFLOW_URI, 1, WORKFLOW_WITH_SWAPPED_ARGUMENTS);
        similar_asserts::assert_eq!(
            actual: client.receive_publication(),
            expected: publication(1, &[SWAPPED_ARGUMENTS])
        );
        client.shut_down();
    });
    similar_asserts::assert_eq!(
        actual: exit.unwrap(),
        expected: ServerExit::ExitAfterShutdownRequest
    );
}

#[test]
fn host_reports_exit_without_shutdown_and_closed_connection() {
    let exit = run_server_without_files(|client| {
        client.initialize(workspace_parameters());
        client.notify("exit", Value::Null);
    });
    similar_asserts::assert_eq!(
        actual: exit.unwrap(),
        expected: ServerExit::ExitWithoutShutdownRequest
    );

    let closed = run_server_without_files(|client| {
        client.initialize(workspace_parameters());
    });
    assert!(matches!(
        closed,
        Err(LanguageServerError::ConnectionClosedBeforeExit)
    ));

    let invalid = run_server_without_files(|client| {
        client.request("initialize", json!({ "capabilities": 3 }));
    });
    assert!(matches!(
        invalid,
        Err(LanguageServerError::InvalidInitializeParameters(_))
    ));

    let never_initialized = run_server_without_files(|client| {
        let id = client.request("initialize", workspace_parameters());
        client.result_of(&id);
    });
    assert!(matches!(
        never_initialized,
        Err(LanguageServerError::Protocol(_))
    ));

    let not_initialize = run_server_without_files(|client| {
        client.notify("initialized", json!({}));
    });
    assert!(matches!(
        not_initialize,
        Err(LanguageServerError::Protocol(_))
    ));
}

#[test]
fn settings_configuration_choice_applies_to_every_check() {
    let workflow = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: $/actions/setup
                with:
                  version: 1
              - if: startsWith('refs/tags/', github.ref)
                run: echo tag
    "#};
    let files = InMemoryFileSystem::new()
        .with_file("/repository/.git/HEAD", "")
        .with_file(WORKFLOW_PATH, workflow)
        .with_file(
            "/repository/actions/setup/action.yml",
            indoc! {r#"
                name: Setup
                description: Set up
                runs:
                  using: composite
                  steps:
                    - run: echo setup
                      shell: bash
            "#},
        )
        .with_file(
            "/elsewhere/strict.yaml",
            indoc! {r#"
                lint:
                  rules:
                    disable: [unknown-input]
            "#},
        );
    let publish_with = |configuration: ConfigurationChoice| {
        let settings = CheckSettings {
            configuration,
            ..CheckSettings::default()
        };
        let mut published = Vec::new();
        let exit = run_server(TestHost::with_files(files.clone()), &settings, |client| {
            client.initialize(workspace_parameters());
            client.open(WORKFLOW_URI, 1, workflow);
            published.push(client.receive_publication());
            client.replace_text(WORKFLOW_URI, 2, workflow);
            published.push(client.receive_publication());
            client.shut_down();
        });
        similar_asserts::assert_eq!(
            actual: exit.unwrap(),
            expected: ServerExit::ExitAfterShutdownRequest
        );
        published
    };
    similar_asserts::assert_eq!(
        actual: publish_with(ConfigurationChoice::UseFile(PathBuf::from(
            "/elsewhere/strict.yaml"
        ))),
        expected: vec![
            publication(1, &[SWAPPED_ARGUMENTS]),
            publication(2, &[SWAPPED_ARGUMENTS]),
        ]
    );
    similar_asserts::assert_eq!(
        actual: publish_with(ConfigurationChoice::DiscoverInProjectRoot),
        expected: vec![
            publication(1, &["input-not-declared-by-action", SWAPPED_ARGUMENTS]),
            publication(2, &["input-not-declared-by-action", SWAPPED_ARGUMENTS]),
        ]
    );
}

#[test]
fn server_answers_requests_during_analyses_and_publishes_latest_change_only() {
    let with_a_run_step_first = WORKFLOW_WITH_A_REPOSITORY_URL_AND_SWAPPED_ARGUMENTS.replace(
        "uses: https://github.com/octo/setup@0123456789abcdef0123456789abcdef01234567",
        "run: echo first",
    );
    let (git, gate) = git_repository_with_gate();
    let exit = run_server(
        TestHost::with_git_repository(git),
        &CheckSettings::default(),
        move |client| {
            client.initialize(workspace_parameters());
            client.open(
                WORKFLOW_URI,
                1,
                WORKFLOW_WITH_A_REPOSITORY_URL_AND_SWAPPED_ARGUMENTS,
            );
            gate.wait_until_an_analysis_starts();
            similar_asserts::assert_eq!(
                actual: client.hover_at_start(WORKFLOW_URI),
                expected: Value::Null
            );
            client.replace_text(WORKFLOW_URI, 2, "on: push\n");
            gate.wait_until_an_analysis_starts();
            client.replace_text(WORKFLOW_URI, 3, &with_a_run_step_first);
            gate.wait_until_an_analysis_starts();
            similar_asserts::assert_eq!(
                actual: client.hover_at_start(WORKFLOW_URI),
                expected: Value::Null
            );
            for _ in 1..=3 {
                gate.release_analysis();
            }
            similar_asserts::assert_eq!(
                actual: client.receive_publication(),
                expected: publication(3, &[SWAPPED_ARGUMENTS])
            );

            client.replace_text(
                WORKFLOW_URI,
                4,
                WORKFLOW_WITH_A_REPOSITORY_URL_AND_SWAPPED_ARGUMENTS,
            );
            gate.wait_until_an_analysis_starts();
            similar_asserts::assert_eq!(
                actual: client.whole_document_fix_kinds(WORKFLOW_URI),
                expected: vec![json!("quickfix.needs-review")]
            );
            gate.release_analysis();
            similar_asserts::assert_eq!(
                actual: client.receive_publication(),
                expected: publication(4, &[REPOSITORY_URL, SWAPPED_ARGUMENTS])
            );
            similar_asserts::assert_eq!(
                actual: client.whole_document_fix_kinds(WORKFLOW_URI),
                expected: vec![json!("quickfix"), json!("quickfix.needs-review")]
            );
            similar_asserts::assert_eq!(
                actual: gate.started.try_recv(),
                expected: Err(mpsc::TryRecvError::Empty)
            );
            client.shut_down();
        },
    );
    similar_asserts::assert_eq!(
        actual: exit.unwrap(),
        expected: ServerExit::ExitAfterShutdownRequest
    );
}

#[test]
fn a_fifth_analysis_starts_when_one_of_four_running_analyses_completes() {
    let (git, gate) = git_repository_with_gate();
    let exit = run_server(
        TestHost::with_git_repository(git),
        &CheckSettings::default(),
        move |client| {
            client.initialize(workspace_parameters());
            for version in 1..=4 {
                client.open(WORKFLOW_URI, version, WORKFLOW_WITH_SWAPPED_ARGUMENTS);
                gate.wait_until_an_analysis_starts();
            }
            client.open(WORKFLOW_URI, 5, WORKFLOW_WITH_SWAPPED_ARGUMENTS);
            client.hover_at_start(WORKFLOW_URI);
            similar_asserts::assert_eq!(
                actual: gate.started.try_recv(),
                expected: Err(mpsc::TryRecvError::Empty)
            );
            gate.release_analysis();
            gate.wait_until_an_analysis_starts();
            for _ in 1..=4 {
                gate.release_analysis();
            }
            similar_asserts::assert_eq!(
                actual: client.receive_publication(),
                expected: publication(5, &[SWAPPED_ARGUMENTS])
            );
            client.shut_down();
        },
    );
    similar_asserts::assert_eq!(
        actual: exit.unwrap(),
        expected: ServerExit::ExitAfterShutdownRequest
    );
}

#[test]
fn rename_worker_panic_ends_session() {
    let armed = Arc::new(AtomicBool::new(false));
    let exit = run_server(
        TestHost::with_git_repository(GitRepositoryPanickingOnceArmed {
            armed: Arc::clone(&armed),
        }),
        &CheckSettings::default(),
        |client| {
            client.initialize(workspace_parameters());
            client.open(WORKFLOW_URI, 1, WORKFLOW_WITH_SWAPPED_ARGUMENTS);
            client.receive_publication();
            armed.store(true, Ordering::SeqCst);
            client.request(
                "textDocument/rename",
                json!({
                    "textDocument": { "uri": WORKFLOW_URI },
                    "position": { "line": 0, "character": 0 },
                    "newName": "compile"
                }),
            );
            assert!(client.server_closed_connection());
        },
    );
    assert!(matches!(exit, Err(LanguageServerError::WorkerStopped)));
}

#[test]
fn analysis_worker_panic_ends_session() {
    let exit = run_server(
        TestHost::with_git_repository(PanickingGitRepository),
        &CheckSettings::default(),
        |client| {
            client.initialize(workspace_parameters());
            client.open(WORKFLOW_URI, 1, WORKFLOW_WITH_SWAPPED_ARGUMENTS);
            assert!(client.server_closed_connection());
        },
    );
    assert!(matches!(exit, Err(LanguageServerError::WorkerStopped)));
}

#[test]
fn exit_returns_while_an_analysis_still_runs() {
    let (git, gate) = git_repository_with_gate();
    let exit = run_server(
        TestHost::with_git_repository(git),
        &CheckSettings::default(),
        move |client| {
            client.initialize(workspace_parameters());
            client.open(WORKFLOW_URI, 1, WORKFLOW_WITH_SWAPPED_ARGUMENTS);
            gate.wait_until_an_analysis_starts();
            client.shut_down();
            assert!(client.server_closed_connection());
            gate.release_analysis();
        },
    );
    similar_asserts::assert_eq!(
        actual: exit.unwrap(),
        expected: ServerExit::ExitAfterShutdownRequest
    );
}

#[test]
fn rename_reads_host_files_and_edits_closed_callers() {
    let called = indoc! {r#"
        on:
          workflow_call:
            inputs:
              target:
                type: string
        jobs:
          run:
            runs-on: ubuntu-latest
            steps:
              - run: echo "${{ inputs.target }}"
    "#};
    let caller = indoc! {r#"
        on: push
        jobs:
          call:
            uses: ./.github/workflows/called.yml
            with:
              target: hello
    "#};
    let called_uri = "file:///repository/.github/workflows/called.yml";
    let host = TestHost::with_files(
        InMemoryFileSystem::new()
            .with_file("/repository/.git/HEAD", "")
            .with_file("/repository/.github/workflows/called.yml", called)
            .with_file("/repository/.github/workflows/ci.yml", caller),
    );
    let mut changes = Value::Null;
    run_server(host, &CheckSettings::default(), |client| {
        client.initialize(workspace_parameters());
        client.open(called_uri, 1, called);
        client.receive_publication();
        let line_of_target = called
            .lines()
            .position(|line| line.contains("target:"))
            .unwrap();
        let id = client.request(
            "textDocument/rename",
            json!({
                "textDocument": { "uri": called_uri },
                "position": { "line": line_of_target, "character": 7 },
                "newName": "destination"
            }),
        );
        changes = client.result_of(&id)["changes"].clone();
        client.shut_down();
    })
    .unwrap();
    let mut edited_uris: Vec<&str> = changes
        .as_object()
        .into_iter()
        .flat_map(|changes| changes.keys())
        .map(String::as_str)
        .collect();
    edited_uris.sort_unstable();
    similar_asserts::assert_eq!(
        actual: edited_uris,
        expected: [called_uri, WORKFLOW_URI]
    );
}

fn is_diagnostics_publication(message: &Value) -> bool {
    message["method"] == "textDocument/publishDiagnostics"
}

#[test]
fn rename_in_one_workspace_folder_ignores_broken_configuration_of_another() {
    const CONFIGURATION_ERROR: &str =
        "/other/.github/actionlint.toml: the configuration file is not a regular file";

    fn expected_notification(message: &Value) -> bool {
        match message["method"].as_str() {
            Some("window/logMessage" | "window/showMessage") => message["params"]["message"]
                .as_str()
                .is_some_and(|text| text.contains(CONFIGURATION_ERROR)),
            _ => is_diagnostics_publication(message),
        }
    }

    let workflow = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
    "#};
    let host = TestHost::with_files(
        InMemoryFileSystem::new()
            .with_file("/repository/.git/HEAD", "")
            .with_file("/repository/.github/workflows/ci.yml", workflow)
            .with_file("/other/.git/HEAD", "")
            .with_file("/other/.github/workflows/ci.yml", workflow)
            .with_file("/other/.github/actionlint.toml/placeholder", ""),
    );
    let other_uri = "file:///other/.github/workflows/ci.yml";
    let mut preparations = Vec::new();
    let mut responses = Vec::new();
    run_server(host, &CheckSettings::default(), |client| {
        client.initialize(json!({
            "processId": null,
            "capabilities": {},
            "workspaceFolders": [
                { "uri": ROOT_URI, "name": "repository" },
                { "uri": "file:///other", "name": "other" }
            ]
        }));
        for uri in [WORKFLOW_URI, other_uri] {
            client.open(uri, 1, workflow);
            let mut params = json!({
                "textDocument": { "uri": uri },
                "position": { "line": 2, "character": 3 },
            });
            preparations.push(client.request_allowing_notifications(
                "textDocument/prepareRename",
                params.clone(),
                expected_notification,
            ));
            params["newName"] = json!("compile");
            responses.push(client.request_allowing_notifications(
                "textDocument/rename",
                params,
                expected_notification,
            ));
        }
        client.shut_down_allowing_notifications(expected_notification);
    })
    .unwrap();
    similar_asserts::assert_eq!(
        actual: preparations[0]["result"]["placeholder"],
        expected: json!("build")
    );
    similar_asserts::assert_eq!(
        actual: preparations[1]["error"]["message"],
        expected: json!(CONFIGURATION_ERROR)
    );
    similar_asserts::assert_eq!(
        actual: responses
            .iter()
            .map(|response| (
                response["result"]["changes"]
                    .as_object()
                    .map(|changes| changes.keys().cloned().collect::<Vec<_>>()),
                response["error"]["message"].clone(),
            ))
            .collect::<Vec<_>>(),
        expected: vec![
            (Some(vec![WORKFLOW_URI.to_owned()]), Value::Null),
            (
                None,
                json!(CONFIGURATION_ERROR),
            ),
        ]
    );
}

#[test]
fn server_answers_hover_while_rename_reads_host_files() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
    "#};
    let (git, gate) = git_repository_with_gate();
    let mut first_answer = None;
    let mut hover_id = Value::Null;
    run_server(
        TestHost::with_git_repository(git),
        &CheckSettings::default(),
        |client| {
            client.initialize(workspace_parameters());
            client.open(WORKFLOW_URI, 1, workflow);
            gate.wait_until_an_analysis_starts();
            gate.release_analysis();
            client.receive_publication();
            let rename = client.request(
                "textDocument/rename",
                json!({
                    "textDocument": { "uri": WORKFLOW_URI },
                    "position": { "line": 2, "character": 3 },
                    "newName": "compile"
                }),
            );
            gate.wait_until_an_analysis_starts();
            let hover = client.request(
                "textDocument/hover",
                json!({
                    "textDocument": { "uri": WORKFLOW_URI },
                    "position": { "line": 0, "character": 0 }
                }),
            );
            first_answer = client
                .connection
                .receiver
                .recv_timeout(Duration::from_secs(2))
                .ok()
                .map(|message| serde_json::to_value(message).unwrap()["id"].clone());
            for _ in 0..8 {
                gate.release_analysis();
            }
            hover_id = serde_json::to_value(&hover).unwrap();
            let mut pending = vec![serde_json::to_value(&rename).unwrap(), hover_id.clone()];
            pending.retain(|id| Some(id) != first_answer.as_ref());
            while !pending.is_empty() {
                let message = client.receive();
                if message.get("id").is_none() && is_diagnostics_publication(&message) {
                    continue;
                }
                assert!(
                    message.get("method").is_none() && pending.contains(&message["id"]),
                    "{message}"
                );
                pending.retain(|id| *id != message["id"]);
            }
            client.shut_down_allowing_notifications(is_diagnostics_publication);
        },
    )
    .unwrap();
    similar_asserts::assert_eq!(actual: first_answer, expected: Some(hover_id));
}

#[test]
fn server_answers_a_cancelled_rename_during_its_read_and_starts_the_next_one() {
    let (git, gate) = git_repository_with_gate();
    run_server(
        TestHost::with_git_repository(git),
        &CheckSettings::default(),
        |client| {
            client.initialize(workspace_parameters());
            client.open(WORKFLOW_URI, 1, WORKFLOW_WITH_SWAPPED_ARGUMENTS);
            gate.wait_until_an_analysis_starts();
            gate.release_analysis();
            client.receive_publication();
            let renames = ["first", "second", "third"].map(|new_name| {
                client.request(
                    "textDocument/rename",
                    json!({
                        "textDocument": { "uri": WORKFLOW_URI },
                        "position": { "line": 0, "character": 0 },
                        "newName": new_name
                    }),
                )
            });
            for _ in 0..2 {
                gate.wait_until_an_analysis_starts();
            }
            client.notify("$/cancelRequest", json!({ "id": renames[0] }));
            let response = client.receive();
            let cancelled = (response["id"].clone(), response["error"]["code"].clone());
            similar_asserts::assert_eq!(
                actual: gate.started.try_recv(),
                expected: Err(mpsc::TryRecvError::Empty)
            );
            gate.release_analysis();
            gate.wait_until_an_analysis_starts();
            for _ in 0..2 {
                gate.release_analysis();
            }
            let mut answered = [(); 2].map(|()| {
                let response = client.receive();
                (response["id"].clone(), response["result"].clone())
            });
            client.shut_down();
            answered.sort_by_key(|(id, _)| id.as_i64());
            let [first, second, third] = renames.map(|id| json!(id));
            similar_asserts::assert_eq!(actual: cancelled, expected: (first, json!(-32800)));
            similar_asserts::assert_eq!(
                actual: answered,
                expected: [(second, Value::Null), (third, Value::Null)]
            );
        },
    )
    .unwrap();
}
