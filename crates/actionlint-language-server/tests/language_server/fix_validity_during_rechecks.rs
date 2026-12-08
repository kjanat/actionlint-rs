use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};

use actionlint::{InMemoryFileSystem, RemoteRepositoryFiles};
use actionlint_host_interfaces::{
    CommitId, CommittedFileLocation, RemoteFileContent, RemoteRetrievalFailure, RemoteRevision,
    RevisionResolution, SystemClock,
};
use actionlint_reference_resolution::{
    CachedRemoteRepositoryFiles, DEFAULT_NAMED_REFERENCE_FRESHNESS, NetworkAccess,
    RemoteFileCachePolicy,
};
use serde_json::{Value, json};

use crate::{
    ACTION_WITHOUT_INPUTS, Client, GIT_DIRECTORY_ENTRY, RECEIVE_DEADLINE, RemoteFilesForCheck,
    ReplaceableFileSystem, ServerExit, WORKFLOW_URI, WORKFLOW_WITH_SWAPPED_ARGUMENTS, range,
    run_server_with_remote_files, swapped_arguments_diagnostic,
};

const OTHER_URI: &str = "file:///repository/.github/workflows/other.yml";
const SETUP_ACTION_URI: &str = "file:///repository/actions/setup/action.yml";

const OTHER_WORKFLOW: &str = "on: push
permissions: {}
jobs:
  other:
    runs-on: ubuntu-latest
    steps:
      - run: echo other
";

const SWAPPED_LINE: &str = "      - if: startsWith('refs/tags/', github.ref)\n";
const FIXED_LINE: &str = "      - if: startsWith(github.ref, 'refs/tags/')\n";
const SETUP_STEP: &str = "      - uses: ./actions/setup\n";
const NOTE_BELOW_THE_WARNING: &str = "        # note\n";
const LINE_ABOVE_THE_WORKFLOW: &str = "# top\n";
const FULL_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

struct RemoteLookupGate {
    held: Mutex<bool>,
    changed: Condvar,
    waiting: Mutex<mpsc::Sender<()>>,
    requests: AtomicUsize,
}

impl RemoteLookupGate {
    fn wait_while_held(&self) {
        self.requests.fetch_add(1, Ordering::SeqCst);
        let mut held = self.held.lock().unwrap();
        if *held {
            self.waiting.lock().unwrap().send(()).ok();
        }
        while *held {
            held = self.changed.wait(held).unwrap();
        }
    }
}

struct GatedRemoteFiles(Arc<RemoteLookupGate>);

impl RemoteRepositoryFiles for GatedRemoteFiles {
    fn resolve_revision(
        &self,
        _revision: &RemoteRevision,
    ) -> Result<RevisionResolution, RemoteRetrievalFailure> {
        self.0.wait_while_held();
        Ok(RevisionResolution::RevisionNotFound)
    }

    fn fetch_file(
        &self,
        _location: &CommittedFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
        self.0.wait_while_held();
        Ok(RemoteFileContent::NotFound)
    }
}

struct HeldRemoteLookups {
    gate: Arc<RemoteLookupGate>,
    waiting: mpsc::Receiver<()>,
}

impl HeldRemoteLookups {
    fn new() -> Self {
        let (sender, waiting) = mpsc::channel();
        Self {
            gate: Arc::new(RemoteLookupGate {
                held: Mutex::new(false),
                changed: Condvar::new(),
                waiting: Mutex::new(sender),
                requests: AtomicUsize::new(0),
            }),
            waiting,
        }
    }

    fn remote_files(&self) -> RemoteFilesForCheck {
        let gate = Arc::clone(&self.gate);
        Box::new(move |_policy, _directory| Box::new(GatedRemoteFiles(Arc::clone(&gate))))
    }

    fn hold(&self) {
        *self.gate.held.lock().unwrap() = true;
    }

    fn wait_until_a_lookup_is_held(&self) {
        self.waiting.recv_timeout(RECEIVE_DEADLINE).unwrap();
    }

    fn release(&self) {
        *self.gate.held.lock().unwrap() = false;
        self.gate.changed.notify_all();
        while self.waiting.try_recv().is_ok() {}
    }
}

fn versioned_workspace_parameters() -> Value {
    json!({
        "processId": null,
        "capabilities": { "workspace": { "workspaceEdit": { "documentChanges": true } } },
        "workspaceFolders": [{ "uri": "file:///repository", "name": "repository" }]
    })
}

fn repository() -> std::sync::Arc<ReplaceableFileSystem> {
    ReplaceableFileSystem::new(InMemoryFileSystem::new().with_file(GIT_DIRECTORY_ENTRY, ""))
}

fn offset_of(text: &str, position: &Value) -> usize {
    let line = usize::try_from(position["line"].as_u64().unwrap()).unwrap();
    let character = usize::try_from(position["character"].as_u64().unwrap()).unwrap();
    text.split_inclusive('\n')
        .take(line)
        .map(str::len)
        .sum::<usize>()
        + character
}

fn applied_edits(text: &str, edits: &[Value]) -> String {
    let mut sorted: Vec<&Value> = edits.iter().collect();
    sorted.sort_by_key(|edit| std::cmp::Reverse(offset_of(text, &edit["range"]["start"])));
    let mut applied = text.to_owned();
    for edit in sorted {
        let start = offset_of(text, &edit["range"]["start"]);
        let end = offset_of(text, &edit["range"]["end"]);
        applied.replace_range(start..end, edit["newText"].as_str().unwrap());
    }
    applied
}

impl Client {
    fn offered_fixes(&mut self, uri: &str) -> Vec<Value> {
        let id = self.request_code_actions(uri, range((0, 0), (99, 0)));
        let response = self.receive();
        assert_eq!(response["id"], serde_json::to_value(&id).unwrap());
        response["result"].as_array().unwrap().clone()
    }

    fn apply_the_offered_fix(&mut self, uri: &str, version: i32, text: &str) -> String {
        let fixes = self.offered_fixes(uri);
        assert_eq!(fixes.len(), 1, "{fixes:?}");
        assert_eq!(fixes[0]["title"], "Swap the arguments of startsWith()");
        let changes = fixes[0]["edit"]["documentChanges"].as_array().unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(
            changes[0]["textDocument"],
            json!({ "uri": uri, "version": version })
        );
        applied_edits(text, changes[0]["edits"].as_array().unwrap())
    }

    fn insert_text(&self, uri: &str, version: i32, line: u32, text: &str) {
        self.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": uri, "version": version },
                "contentChanges": [{ "range": range((line, 0), (line, 0)), "text": text }]
            }),
        );
    }

    fn publish_the_swapped_arguments_finding(
        &mut self,
        lookups: &HeldRemoteLookups,
        workflow: &str,
        others: &[(&str, &str)],
    ) {
        self.initialize(versioned_workspace_parameters());
        lookups.hold();
        self.open(WORKFLOW_URI, 1, workflow);
        for (uri, text) in others {
            self.open(uri, 1, text);
        }
        let hover = self.request_hover(WORKFLOW_URI, 7, 20);
        self.expect_response(&hover, Value::Null);
        lookups.release();
        self.expect_diagnostics(
            WORKFLOW_URI,
            Some(1),
            json!([swapped_arguments_diagnostic()]),
        );
    }
}

fn with_setup_step(workflow: &str) -> String {
    format!("{workflow}{SETUP_STEP}")
}

#[test]
fn an_edit_of_an_unrelated_document_keeps_the_fix_while_the_recheck_waits_for_a_remote_lookup() {
    let lookups = HeldRemoteLookups::new();
    let file_system = repository();
    let exit = run_server_with_remote_files(&file_system, lookups.remote_files(), move |client| {
        client.publish_the_swapped_arguments_finding(
            &lookups,
            WORKFLOW_WITH_SWAPPED_ARGUMENTS,
            &[(OTHER_URI, OTHER_WORKFLOW)],
        );
        lookups.hold();
        client.replace_text(OTHER_URI, 2, &format!("{OTHER_WORKFLOW}# edited\n"));
        lookups.wait_until_a_lookup_is_held();
        let fixed = client.apply_the_offered_fix(WORKFLOW_URI, 1, WORKFLOW_WITH_SWAPPED_ARGUMENTS);
        assert_eq!(
            fixed,
            WORKFLOW_WITH_SWAPPED_ARGUMENTS.replace(SWAPPED_LINE, FIXED_LINE)
        );
        client.replace_text(WORKFLOW_URI, 2, &fixed);
        lookups.release();
        client.expect_diagnostics(WORKFLOW_URI, None, json!([]));
        client.shut_down();
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

#[test]
fn an_edit_of_a_called_action_withholds_the_fix_until_the_recheck_offers_it_again() {
    let lookups = HeldRemoteLookups::new();
    let file_system = repository();
    let workflow = with_setup_step(WORKFLOW_WITH_SWAPPED_ARGUMENTS);
    let exit = run_server_with_remote_files(&file_system, lookups.remote_files(), move |client| {
        client.publish_the_swapped_arguments_finding(
            &lookups,
            &workflow,
            &[(SETUP_ACTION_URI, ACTION_WITHOUT_INPUTS)],
        );
        lookups.hold();
        client.insert_text(SETUP_ACTION_URI, 2, 1, "# edited\n");
        lookups.wait_until_a_lookup_is_held();
        assert_eq!(client.offered_fixes(WORKFLOW_URI), Vec::<Value>::new());
        let hover = client.request_hover(WORKFLOW_URI, 7, 20);
        client.expect_response(&hover, Value::Null);
        lookups.release();
        client.expect_diagnostics(
            WORKFLOW_URI,
            Some(1),
            json!([swapped_arguments_diagnostic()]),
        );
        let fixed = client.apply_the_offered_fix(WORKFLOW_URI, 1, &workflow);
        assert_eq!(fixed, workflow.replace(SWAPPED_LINE, FIXED_LINE));
        client.shut_down();
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

#[test]
fn a_comment_below_the_warning_keeps_the_fix_at_its_line() {
    let lookups = HeldRemoteLookups::new();
    let file_system = repository();
    let exit = run_server_with_remote_files(&file_system, lookups.remote_files(), move |client| {
        client.publish_the_swapped_arguments_finding(
            &lookups,
            WORKFLOW_WITH_SWAPPED_ARGUMENTS,
            &[],
        );
        lookups.hold();
        client.insert_text(WORKFLOW_URI, 2, 8, NOTE_BELOW_THE_WARNING);
        let commented = WORKFLOW_WITH_SWAPPED_ARGUMENTS.replace(
            SWAPPED_LINE,
            &format!("{SWAPPED_LINE}{NOTE_BELOW_THE_WARNING}"),
        );
        lookups.wait_until_a_lookup_is_held();
        let fixed = client.apply_the_offered_fix(WORKFLOW_URI, 2, &commented);
        assert_eq!(fixed, commented.replace(SWAPPED_LINE, FIXED_LINE));
        client.replace_text(WORKFLOW_URI, 3, &fixed);
        lookups.release();
        client.expect_diagnostics(WORKFLOW_URI, None, json!([]));
        client.shut_down();
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

#[test]
fn a_line_inserted_above_the_warning_moves_the_fix_to_the_new_line() {
    let lookups = HeldRemoteLookups::new();
    let file_system = repository();
    let exit = run_server_with_remote_files(&file_system, lookups.remote_files(), move |client| {
        client.publish_the_swapped_arguments_finding(
            &lookups,
            WORKFLOW_WITH_SWAPPED_ARGUMENTS,
            &[],
        );
        lookups.hold();
        let moved = format!("{LINE_ABOVE_THE_WORKFLOW}{WORKFLOW_WITH_SWAPPED_ARGUMENTS}");
        client.replace_text(WORKFLOW_URI, 2, &moved);
        lookups.wait_until_a_lookup_is_held();
        let hover = client.request_hover(WORKFLOW_URI, 8, 20);
        let response = client.receive();
        assert_eq!(response["id"], serde_json::to_value(&hover).unwrap());
        assert_eq!(response["result"]["range"], range((8, 12), (8, 48)));
        let fixed = client.apply_the_offered_fix(WORKFLOW_URI, 2, &moved);
        assert_eq!(fixed, moved.replace(SWAPPED_LINE, FIXED_LINE));
        client.replace_text(WORKFLOW_URI, 3, &fixed);
        lookups.release();
        client.expect_diagnostics(WORKFLOW_URI, None, json!([]));
        client.shut_down();
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

#[test]
fn an_edit_of_the_warned_text_withholds_the_fix_until_the_recheck() {
    let lookups = HeldRemoteLookups::new();
    let file_system = repository();
    let exit = run_server_with_remote_files(&file_system, lookups.remote_files(), move |client| {
        client.publish_the_swapped_arguments_finding(
            &lookups,
            WORKFLOW_WITH_SWAPPED_ARGUMENTS,
            &[],
        );
        lookups.hold();
        let edited = WORKFLOW_WITH_SWAPPED_ARGUMENTS.replace("'refs/tags/'", "'refs/heads/'");
        client.replace_text(WORKFLOW_URI, 2, &edited);
        lookups.wait_until_a_lookup_is_held();
        assert_eq!(client.offered_fixes(WORKFLOW_URI), Vec::<Value>::new());
        lookups.release();
        let notification = client.receive();
        assert_eq!(notification["method"], "textDocument/publishDiagnostics");
        assert_eq!(notification["params"]["version"], 2);
        assert_eq!(
            notification["params"]["diagnostics"][0]["code"],
            "literal-searched-for-computed-affix"
        );
        let fixed = client.apply_the_offered_fix(WORKFLOW_URI, 2, &edited);
        assert_eq!(
            fixed,
            edited.replace(
                "startsWith('refs/heads/', github.ref)",
                "startsWith(github.ref, 'refs/heads/')"
            )
        );
        client.shut_down();
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

struct CountingGitHub {
    requests: Arc<Mutex<Vec<String>>>,
}

impl RemoteRepositoryFiles for CountingGitHub {
    fn resolve_revision(
        &self,
        revision: &RemoteRevision,
    ) -> Result<RevisionResolution, RemoteRetrievalFailure> {
        self.requests.lock().unwrap().push(format!(
            "resolve {}/{}@{}",
            revision.repository.owner, revision.repository.name, revision.git_ref
        ));
        Ok(RevisionResolution::Commit(
            CommitId::parse(&"c".repeat(40)).unwrap(),
        ))
    }

    fn fetch_file(
        &self,
        location: &CommittedFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
        self.requests
            .lock()
            .unwrap()
            .push(format!("fetch {location}"));
        Ok(if location.path == "action.yml" {
            RemoteFileContent::Found(
                "name: remote\ndescription: remote\nruns:\n  using: node24\n  main: index.js\n"
                    .to_owned(),
            )
        } else {
            RemoteFileContent::NotFound
        })
    }
}

#[test]
fn repeated_edits_with_a_warm_cache_send_no_remote_requests() {
    let cache_directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "language-server-remote-request-count-{}",
        std::process::id()
    ));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let counted = Arc::clone(&requests);
    let directory = cache_directory.clone();
    let remote_files: RemoteFilesForCheck = Box::new(move |_policy, _directory| {
        Box::new(CachedRemoteRepositoryFiles::new(
            CountingGitHub {
                requests: Arc::clone(&counted),
            },
            SystemClock,
            &directory,
            RemoteFileCachePolicy {
                network_access: NetworkAccess::Online,
                named_reference_freshness: DEFAULT_NAMED_REFERENCE_FRESHNESS,
            },
        ))
    });
    let workflow = format!(
        "{WORKFLOW_WITH_SWAPPED_ARGUMENTS}      - uses: actions/setup-node@{FULL_COMMIT}\n"
    );
    let file_system = repository();
    let exit = run_server_with_remote_files(&file_system, remote_files, |client| {
        client.initialize(versioned_workspace_parameters());
        client.open(WORKFLOW_URI, 1, &workflow);
        client.expect_diagnostics(
            WORKFLOW_URI,
            Some(1),
            json!([swapped_arguments_diagnostic()]),
        );
        assert_eq!(
            *requests.lock().unwrap(),
            [
                "resolve actions/checkout@v4".to_owned(),
                format!(
                    "fetch github.com/actions/checkout/action.yml@{}",
                    "c".repeat(40)
                ),
                format!("fetch github.com/actions/setup-node/action.yml@{FULL_COMMIT}"),
            ]
        );
        for version in 2..=6 {
            client.replace_text(
                WORKFLOW_URI,
                version,
                &format!("{workflow}# edit {version}\n"),
            );
            client.expect_diagnostics(
                WORKFLOW_URI,
                Some(version),
                json!([swapped_arguments_diagnostic()]),
            );
        }
        assert_eq!(requests.lock().unwrap().len(), 3);
        client.shut_down();
    });
    std::fs::remove_dir_all(&cache_directory).unwrap();
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}

const BUILD_WORKFLOW: &str = "name: Build
on: push
permissions: {}
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
";

const THIRD_URI: &str = "file:///repository/.github/workflows/third.yml";

impl Client {
    fn expect_duplicate_name_finding(&self, uri: &str) {
        let notification = self.receive();
        assert_eq!(notification["method"], "textDocument/publishDiagnostics");
        assert_eq!(notification["params"]["uri"], uri);
        assert_eq!(
            notification["params"]["diagnostics"][0]["code"],
            "workflow-name-used-twice"
        );
    }

    fn hovered_range(&mut self, uri: &str, line: u32, character: u32) -> Value {
        let hover = self.request_hover(uri, line, character);
        let response = self.receive();
        assert_eq!(response["id"], serde_json::to_value(&hover).unwrap());
        response["result"]["range"].clone()
    }
}

#[test]
fn an_edit_of_a_workflow_that_shares_the_name_withholds_the_duplicate_name_finding() {
    let lookups = HeldRemoteLookups::new();
    let file_system = repository();
    let other_build_workflow = format!("name: Build\n{OTHER_WORKFLOW}");
    let exit = run_server_with_remote_files(&file_system, lookups.remote_files(), move |client| {
        client.initialize(versioned_workspace_parameters());
        lookups.hold();
        client.open(WORKFLOW_URI, 1, BUILD_WORKFLOW);
        client.open(OTHER_URI, 1, &other_build_workflow);
        client.open(THIRD_URI, 1, OTHER_WORKFLOW);
        let hover = client.request_hover(WORKFLOW_URI, 0, 7);
        client.expect_response(&hover, Value::Null);
        lookups.release();
        client.expect_duplicate_name_finding(WORKFLOW_URI);
        client.expect_duplicate_name_finding(OTHER_URI);
        let name_range = range((0, 6), (0, 11));
        assert_eq!(client.hovered_range(WORKFLOW_URI, 0, 7), name_range);

        lookups.hold();
        client.replace_text(THIRD_URI, 2, &format!("{OTHER_WORKFLOW}# edited\n"));
        lookups.wait_until_a_lookup_is_held();
        assert_eq!(client.hovered_range(WORKFLOW_URI, 0, 7), name_range);
        client.replace_text(
            OTHER_URI,
            2,
            &other_build_workflow.replace("name: Build", "name: Deploy"),
        );
        assert_eq!(client.hovered_range(WORKFLOW_URI, 0, 7), Value::Null);
        lookups.release();
        client.expect_diagnostics(WORKFLOW_URI, None, json!([]));
        client.expect_diagnostics(OTHER_URI, None, json!([]));
        client.shut_down();
    });
    assert_eq!(exit.unwrap(), ServerExit::ExitAfterShutdownRequest);
}
