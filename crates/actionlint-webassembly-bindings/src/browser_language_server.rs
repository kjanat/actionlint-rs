use std::cell::RefCell;
use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use actionlint::{
    CalendarDate, CheckEnvironment, CheckSettings, RemoteFileCachePolicy, RemoteRepositoryFiles,
    RepositoryFileScope, RunnerHostInputs,
};
use actionlint_language_server::{
    AnalysisNote, AnalysisSnapshot, ClientMessageOutcome, JsonRpcMessage, JsonRpcNotification,
    JsonRpcRequest, JsonRpcResponse, LanguageServerSession, LanguageServerSessionError,
    PathConvention, RequestId, ResponseOutcome, WithoutRemoteDocumentFiles, analyze_snapshot,
};
use actionlint_project_model::host_ports::{
    DirectoryEntry, EntryKindAfterFollowingLinks, FileSystem, FileSystemError, FileSystemFailure,
};
use actionlint_project_model::hosts_without_effects::NoGitRepository;
use actionlint_rule_analysis::external_rule_providers::LoaderThatReportsEachPluginAsUnavailable;
use serde::{Deserialize, Serialize};

use crate::lint_result::{
    RemoteRequest, RetrievedCommitOfRevision, RetrievedRemoteData, RetrievedTextOfFile,
};
use crate::project_file_linting::{RemoteDataRetrievedByTheCaller, RetrievedRemoteDataByRequest};

pub const RETRIEVE_REMOTE_DATA_METHOD: &str = "actionlint/retrieveRemoteData";
const RETRIEVE_REMOTE_DATA_REQUEST_ID_PREFIX: &str = "actionlint/retrieveRemoteData/";
const NOT_RETRIEVED_BY_THE_CLIENT: &str = "the client has not retrieved it";
const IN_MEMORY_CACHE_DIRECTORY: &str = "/in-memory-cache";
const LOG_MESSAGE_METHOD: &str = "window/logMessage";
const ERROR_MESSAGE_TYPE: i32 = 1;

#[derive(Debug)]
pub enum BrowserLanguageServerError {
    Session(LanguageServerSessionError),
    MessageSerialization(serde_json::Error),
}

impl fmt::Display for BrowserLanguageServerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Session(error) => error.fmt(formatter),
            Self::MessageSerialization(error) => {
                write!(formatter, "a message could not be serialized: {error}")
            }
        }
    }
}

impl Error for BrowserLanguageServerError {}

impl From<LanguageServerSessionError> for BrowserLanguageServerError {
    fn from(error: LanguageServerSessionError) -> Self {
        Self::Session(error)
    }
}

#[derive(Serialize)]
struct RetrieveRemoteDataParams<'requests> {
    requests: &'requests [RemoteRequest],
}

#[derive(Deserialize)]
struct RetrievedRemoteDataResult {
    retrieved: Vec<RetrievedRemoteData>,
}

#[derive(Serialize)]
struct LogMessageParams {
    #[serde(rename = "type")]
    kind: i32,
    message: String,
}

struct EmptyWorkspaceFolders<'roots> {
    roots: &'roots [PathBuf],
}

impl EmptyWorkspaceFolders<'_> {
    fn is_root(&self, path: &Path) -> bool {
        self.roots.iter().any(|root| root == path)
    }

    fn failure_of_a_file_read(&self, path: &Path) -> io::ErrorKind {
        if self.is_root(path) {
            io::ErrorKind::IsADirectory
        } else {
            io::ErrorKind::NotFound
        }
    }
}

impl FileSystem for EmptyWorkspaceFolders<'_> {
    fn entry_kind(
        &self,
        path: &Path,
    ) -> Result<Option<EntryKindAfterFollowingLinks>, FileSystemError> {
        Ok(self
            .is_root(path)
            .then_some(EntryKindAfterFollowingLinks::Directory))
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError> {
        if self.is_root(path) {
            Ok(Vec::new())
        } else {
            Err(FileSystemError::new(
                path,
                FileSystemFailure::Io(io::ErrorKind::NotFound),
            ))
        }
    }

    fn read_text_file(&self, path: &Path) -> Result<String, FileSystemError> {
        Err(FileSystemError::new(
            path,
            FileSystemFailure::Io(self.failure_of_a_file_read(path)),
        ))
    }

    fn read_file_bytes(&self, path: &Path) -> io::Result<Vec<u8>> {
        Err(self.failure_of_a_file_read(path).into())
    }

    fn working_directory(&self) -> Option<PathBuf> {
        None
    }

    fn path_with_symbolic_links_resolved(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
        Ok(path.to_path_buf())
    }
}

fn retrieval_failed(data: &RetrievedRemoteData) -> bool {
    matches!(
        data,
        RetrievedRemoteData::CommitOfRevision {
            retrieved: RetrievedCommitOfRevision::RetrievalFailed { .. },
            ..
        } | RetrievedRemoteData::TextOfFile {
            retrieved: RetrievedTextOfFile::RetrievalFailed { .. },
            ..
        }
    )
}

fn is_retrieval_request_id(id: &RequestId) -> bool {
    matches!(id, RequestId::Text(text) if text.starts_with(RETRIEVE_REMOTE_DATA_REQUEST_ID_PREFIX))
}

fn log_message(message: String) -> Result<JsonRpcMessage, BrowserLanguageServerError> {
    Ok(JsonRpcMessage::Notification(JsonRpcNotification {
        method: LOG_MESSAGE_METHOD.to_owned(),
        params: serde_json::to_value(LogMessageParams {
            kind: ERROR_MESSAGE_TYPE,
            message,
        })
        .map_err(BrowserLanguageServerError::MessageSerialization)?,
    }))
}

pub struct BrowserLanguageServer {
    session: LanguageServerSession,
    notes_of_the_host: Vec<AnalysisNote>,
    scheduled_analysis: Option<AnalysisSnapshot>,
    retrieved: Rc<RetrievedRemoteDataByRequest>,
    asked: BTreeSet<RemoteRequest>,
    sent_retrieval_requests: u64,
    outgoing_messages: Vec<JsonRpcMessage>,
}

impl BrowserLanguageServer {
    pub fn new() -> Result<Self, BrowserLanguageServerError> {
        Ok(Self {
            session: LanguageServerSession::new(None, PathConvention::Posix),
            notes_of_the_host: Vec::new(),
            scheduled_analysis: None,
            retrieved: Rc::default(),
            asked: BTreeSet::new(),
            sent_retrieval_requests: 0,
            outgoing_messages: Vec::new(),
        })
    }

    pub fn has_scheduled_analysis(&self) -> bool {
        self.scheduled_analysis.is_some()
    }

    pub fn handle_message(
        &mut self,
        text: &str,
    ) -> Result<Vec<String>, BrowserLanguageServerError> {
        match JsonRpcMessage::from_json_text(text) {
            Err(error) => {
                let logged = log_message(format!("a message is not JSON-RPC: {error}"))?;
                self.outgoing_messages.push(logged);
            }
            Ok(JsonRpcMessage::Response(response)) if is_retrieval_request_id(&response.id) => {
                self.remote_data_retrieved(response)?;
            }
            Ok(message) => {
                if let ClientMessageOutcome::Exit(_) =
                    self.session.handle_client_message(message)?
                {
                    self.replace_the_scheduled_analysis(None);
                }
                if let Some(newest) = self.newest_analysis_to_start() {
                    Rc::make_mut(&mut self.retrieved).retain(|_, data| !retrieval_failed(data));
                    self.asked.clear();
                    self.replace_the_scheduled_analysis(Some(newest));
                }
            }
        }
        self.outgoing_texts()
    }

    fn newest_analysis_to_start(&mut self) -> Option<AnalysisSnapshot> {
        let mut snapshots = self.session.take_analyses_to_start();
        let newest = snapshots.pop();
        for superseded in snapshots {
            self.session.discard_snapshot(superseded);
        }
        newest
    }

    fn replace_the_scheduled_analysis(&mut self, next: Option<AnalysisSnapshot>) {
        if let Some(superseded) = std::mem::replace(&mut self.scheduled_analysis, next) {
            self.session.discard_snapshot(superseded);
        }
    }

    pub fn run_scheduled_analysis(
        &mut self,
        assessment_date: Option<CalendarDate>,
    ) -> Result<Vec<String>, BrowserLanguageServerError> {
        let Some(snapshot) = self.scheduled_analysis.take() else {
            return Ok(Vec::new());
        };
        let unanswered = Rc::new(RefCell::new(BTreeSet::new()));
        let remote_files = |_policy: RemoteFileCachePolicy,
                            _cache_directory: &Path|
         -> Box<dyn RemoteRepositoryFiles> {
            Box::new(RemoteDataRetrievedByTheCaller::new(
                Rc::clone(&self.retrieved),
                Rc::clone(&unanswered),
                NOT_RETRIEVED_BY_THE_CLIENT,
            ))
        };
        let file_system = EmptyWorkspaceFolders {
            roots: self.session.workspace_roots(),
        };
        let environment = CheckEnvironment {
            file_system: &file_system,
            git: &NoGitRepository,
            platform_cache_directory: Some(PathBuf::from(IN_MEMORY_CACHE_DIRECTORY)),
            remote_files: &remote_files,
            external_rule_provider_loader: &LoaderThatReportsEachPluginAsUnavailable,
            repository_file_scope: RepositoryFileScope::WholeRepository,
        };
        let completed = analyze_snapshot(
            &environment,
            &CheckSettings {
                runner_host_inputs: RunnerHostInputs {
                    assessment_date,
                    ..RunnerHostInputs::default()
                },
                ..CheckSettings::default()
            },
            &snapshot,
            &self.notes_of_the_host,
            &WithoutRemoteDocumentFiles,
        );
        self.session.complete_analysis(completed)?;
        let requests: Vec<RemoteRequest> = unanswered
            .take()
            .into_iter()
            .filter(|request| !self.asked.contains(request))
            .collect();
        if !requests.is_empty() {
            self.sent_retrieval_requests += 1;
            let params = serde_json::to_value(RetrieveRemoteDataParams {
                requests: &requests,
            })
            .map_err(BrowserLanguageServerError::MessageSerialization)?;
            self.asked.extend(requests);
            self.outgoing_messages
                .push(JsonRpcMessage::Request(JsonRpcRequest {
                    id: RequestId::Text(format!(
                        "{RETRIEVE_REMOTE_DATA_REQUEST_ID_PREFIX}{}",
                        self.sent_retrieval_requests
                    )),
                    method: RETRIEVE_REMOTE_DATA_METHOD.to_owned(),
                    params,
                }));
        }
        self.outgoing_texts()
    }

    fn remote_data_retrieved(
        &mut self,
        response: JsonRpcResponse,
    ) -> Result<(), BrowserLanguageServerError> {
        let retrieved = match response.outcome {
            ResponseOutcome::Result(result) => {
                serde_json::from_value::<RetrievedRemoteDataResult>(result)
                    .map_err(|error| format!("the retrieved remote data is invalid: {error}"))
            }
            ResponseOutcome::Error(error) => Err(format!(
                "the client did not retrieve the remote data: {}",
                error.message
            )),
        };
        match retrieved {
            Ok(retrieved) => {
                Rc::make_mut(&mut self.retrieved).extend(
                    retrieved
                        .retrieved
                        .into_iter()
                        .map(|data| (data.request(), data)),
                );
                self.session.schedule_recheck_of_unchanged_documents();
                if let Some(newest) = self.newest_analysis_to_start() {
                    self.replace_the_scheduled_analysis(Some(newest));
                }
            }
            Err(message) => {
                let logged = log_message(message)?;
                self.outgoing_messages.push(logged);
            }
        }
        Ok(())
    }

    fn outgoing_texts(&mut self) -> Result<Vec<String>, BrowserLanguageServerError> {
        self.session
            .take_outgoing_messages()
            .into_iter()
            .chain(std::mem::take(&mut self.outgoing_messages))
            .map(|message| {
                message
                    .to_json_text()
                    .map_err(BrowserLanguageServerError::MessageSerialization)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actionlint_language_server as language_server;
    use indoc::indoc;
    use serde_json::{Value, json};

    const WORKFLOW_WITHOUT_JOBS: &str = indoc! {r#"
        on: push
        jobs: {}
    "#};

    const WORKFLOW_URI: &str = "file:///workspace/.github/workflows/ci.yml";
    const SETUP_NODE_COMMIT: &str = "49933ea5288caeca8642d1e84afbd3f7d6820020";

    const WORKFLOW_THAT_CALLS_SETUP_NODE: &str = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/setup-node@v4
                with:
                  node_version: 24
    "#};

    const SETUP_NODE_MANIFEST: &str = indoc! {r#"
        name: Setup Node.js environment
        description: Set up Node.js
        inputs:
          node-version:
            description: Version spec of the version to use
        runs:
          using: node24
          main: dist/setup/index.js
    "#};

    fn handled(server: &mut BrowserLanguageServer, message: &Value) -> Vec<Value> {
        parsed(server.handle_message(&message.to_string()).unwrap())
    }

    fn analyzed(server: &mut BrowserLanguageServer) -> Vec<Value> {
        parsed(server.run_scheduled_analysis(None).unwrap())
    }

    fn parsed(texts: Vec<String>) -> Vec<Value> {
        texts
            .iter()
            .map(|text| serde_json::from_str(text).unwrap())
            .collect()
    }

    fn methods(messages: &[Value]) -> Vec<&str> {
        messages
            .iter()
            .map(|message| message["method"].as_str().unwrap_or("response"))
            .collect()
    }

    fn with_method<'messages>(messages: &'messages [Value], method: &str) -> Vec<&'messages Value> {
        messages
            .iter()
            .filter(|message| message["method"] == method)
            .collect()
    }

    fn requested_remote_data(messages: &[Value]) -> Vec<Value> {
        with_method(messages, RETRIEVE_REMOTE_DATA_METHOD)
            .into_iter()
            .map(|request| request["params"]["requests"].clone())
            .collect()
    }

    fn retrieval_request(messages: &[Value]) -> Value {
        with_method(messages, RETRIEVE_REMOTE_DATA_METHOD)[0].clone()
    }

    fn detail_of_the_incomplete_analysis(messages: &[Value]) -> Vec<String> {
        with_method(messages, language_server::ANALYSIS_NOTES_METHOD)
            .into_iter()
            .flat_map(|notification| {
                notification["params"]["notes"]
                    .as_array()
                    .into_iter()
                    .flatten()
            })
            .filter(|note| note["kind"] == "analysis-incomplete")
            .filter_map(|note| note["reason"].as_str())
            .filter_map(|reason| reason.rsplit_once(": "))
            .map(|(_, detail)| detail.trim_end_matches(')').to_owned())
            .collect()
    }

    fn published_codes(messages: &[Value]) -> Vec<Vec<&str>> {
        with_method(messages, "textDocument/publishDiagnostics")
            .into_iter()
            .map(|publication| {
                publication["params"]["diagnostics"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|diagnostic| diagnostic["code"].as_str())
                    .collect()
            })
            .collect()
    }

    fn server_with_the_workflow_open() -> BrowserLanguageServer {
        let mut server = BrowserLanguageServer::new().unwrap();
        handled(
            &mut server,
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "processId": null,
                    "workspaceFolders": [{ "uri": "file:///workspace", "name": "workspace" }],
                    "capabilities": { "experimental": { "actionlint/analysisNotes": true } }
                }
            }),
        );
        handled(
            &mut server,
            &json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didOpen",
                "params": { "textDocument": {
                    "uri": WORKFLOW_URI,
                    "languageId": "yaml",
                    "version": 1,
                    "text": WORKFLOW_THAT_CALLS_SETUP_NODE
                } }
            }),
        );
        server
    }

    fn commit_of_setup_node() -> Value {
        json!({ "kind": "commit-of-revision", "owner": "actions", "repository": "setup-node", "gitRef": "v4" })
    }

    fn manifest_of_setup_node() -> Value {
        json!({
            "kind": "text-of-file",
            "owner": "actions",
            "repository": "setup-node",
            "commit": SETUP_NODE_COMMIT,
            "path": "action.yml"
        })
    }

    fn answer(request: &Value, retrieved: Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": request["id"], "result": { "retrieved": [retrieved] } })
    }

    fn with_retrieved(request: Value, retrieved: Value) -> Value {
        let mut data = request;
        data["retrieved"] = retrieved;
        data
    }

    #[test]
    fn an_analysis_is_scheduled_by_a_document_and_runs_once() {
        let mut server = BrowserLanguageServer::new().unwrap();
        let scheduled_before_a_document = server.has_scheduled_analysis();
        let mut server_with_a_document = server_with_the_workflow_open();
        let scheduled_by_the_document = server_with_a_document.has_scheduled_analysis();
        analyzed(&mut server_with_a_document);
        similar_asserts::assert_eq!(
            actual: [
                scheduled_before_a_document,
                scheduled_by_the_document,
                server_with_a_document.has_scheduled_analysis()
            ],
            expected: [false, true, false]
        );
        similar_asserts::assert_eq!(
            actual: analyzed(&mut server_with_a_document),
            expected: Vec::<Value>::new()
        );
        similar_asserts::assert_eq!(actual: analyzed(&mut server), expected: Vec::<Value>::new());
    }

    #[test]
    fn the_newest_of_many_changes_without_an_analysis_between_them_is_analysed() {
        let mut server = server_with_the_workflow_open();
        for version in 2..=9 {
            handled(
                &mut server,
                &json!({
                    "jsonrpc": "2.0",
                    "method": "textDocument/didChange",
                    "params": {
                        "textDocument": { "uri": WORKFLOW_URI, "version": version },
                        "contentChanges": [{ "text": WORKFLOW_WITHOUT_JOBS }]
                    }
                }),
            );
        }
        let published_versions: Vec<Value> =
            with_method(&analyzed(&mut server), "textDocument/publishDiagnostics")
                .into_iter()
                .map(|publication| publication["params"]["version"].clone())
                .collect();
        similar_asserts::assert_eq!(actual: published_versions, expected: [json!(9)]);
    }

    #[test]
    fn the_server_asks_the_client_for_remote_data_and_checks_again_with_each_answer() {
        let mut server = server_with_the_workflow_open();
        let first = analyzed(&mut server);
        similar_asserts::assert_eq!(
            actual: methods(&first),
            expected: ["actionlint/analysisNotes", RETRIEVE_REMOTE_DATA_METHOD]
        );
        similar_asserts::assert_eq!(
            actual: detail_of_the_incomplete_analysis(&first),
            expected: [NOT_RETRIEVED_BY_THE_CLIENT]
        );
        similar_asserts::assert_eq!(
            actual: requested_remote_data(&first),
            expected: [json!([commit_of_setup_node()])]
        );

        let commit = with_retrieved(
            commit_of_setup_node(),
            json!({ "kind": "commit", "commit": SETUP_NODE_COMMIT }),
        );
        similar_asserts::assert_eq!(
            actual: handled(&mut server, &answer(&retrieval_request(&first), commit)),
            expected: Vec::<Value>::new()
        );
        let second = analyzed(&mut server);
        similar_asserts::assert_eq!(
            actual: requested_remote_data(&second),
            expected: [json!([manifest_of_setup_node()])]
        );
        similar_asserts::assert_eq!(
            actual: [&retrieval_request(&first)["id"], &retrieval_request(&second)["id"]],
            expected: [
                &json!("actionlint/retrieveRemoteData/1"),
                &json!("actionlint/retrieveRemoteData/2")
            ]
        );

        let manifest = with_retrieved(
            manifest_of_setup_node(),
            json!({ "kind": "text", "text": SETUP_NODE_MANIFEST }),
        );
        handled(&mut server, &answer(&retrieval_request(&second), manifest));
        let complete = analyzed(&mut server);
        similar_asserts::assert_eq!(
            actual: methods(&complete),
            expected: ["textDocument/publishDiagnostics", "actionlint/analysisNotes"]
        );
        similar_asserts::assert_eq!(
            actual: published_codes(&complete),
            expected: [["input-not-declared-by-action"]]
        );
        similar_asserts::assert_eq!(
            actual: &complete[1]["params"]["notes"],
            expected: &json!([])
        );
    }

    #[test]
    fn a_failed_retrieval_is_asked_for_again_after_an_edit_and_not_before() {
        let mut server = server_with_the_workflow_open();
        let first = analyzed(&mut server);
        let failed = with_retrieved(
            commit_of_setup_node(),
            json!({ "kind": "retrieval-failed", "detail": "GitHub answered with status 403" }),
        );
        handled(&mut server, &answer(&retrieval_request(&first), failed));
        let after_the_failure = analyzed(&mut server);
        similar_asserts::assert_eq!(
            actual: methods(&after_the_failure),
            expected: ["actionlint/analysisNotes"]
        );
        similar_asserts::assert_eq!(
            actual: detail_of_the_incomplete_analysis(&after_the_failure),
            expected: ["GitHub answered with status 403"]
        );
        handled(
            &mut server,
            &json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didChange",
                "params": {
                    "textDocument": { "uri": WORKFLOW_URI, "version": 2 },
                    "contentChanges": [{ "text": WORKFLOW_THAT_CALLS_SETUP_NODE }]
                }
            }),
        );
        similar_asserts::assert_eq!(
            actual: requested_remote_data(&analyzed(&mut server)),
            expected: [json!([commit_of_setup_node()])]
        );
    }

    #[test]
    fn a_change_before_the_analysis_runs_replaces_it() {
        let mut server = server_with_the_workflow_open();
        handled(
            &mut server,
            &json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didChange",
                "params": {
                    "textDocument": { "uri": WORKFLOW_URI, "version": 2 },
                    "contentChanges": [{ "text": WORKFLOW_WITHOUT_JOBS }]
                }
            }),
        );
        let published = analyzed(&mut server);
        similar_asserts::assert_eq!(
            actual: with_method(&published, "textDocument/publishDiagnostics")
                .into_iter()
                .map(|publication| &publication["params"]["version"])
                .collect::<Vec<_>>(),
            expected: [&json!(2)]
        );
        similar_asserts::assert_eq!(
            actual: requested_remote_data(&published),
            expected: Vec::<Value>::new()
        );
    }

    fn logged(messages: &[Value], prefix: &str) -> Vec<Value> {
        messages
            .iter()
            .map(|message| {
                json!([
                    message["method"],
                    message["params"]["type"],
                    message["params"]["message"]
                        .as_str()
                        .and_then(|text| text.get(..prefix.len()))
                ])
            })
            .collect()
    }

    #[test]
    fn an_unreadable_message_and_a_refused_retrieval_are_logged() {
        let mut server = server_with_the_workflow_open();
        let request = retrieval_request(&analyzed(&mut server));
        let not_json_rpc = "a message is not JSON-RPC: ";
        similar_asserts::assert_eq!(
            actual: logged(&parsed(server.handle_message("{").unwrap()), not_json_rpc),
            expected: vec![json!([LOG_MESSAGE_METHOD, 1, not_json_rpc])]
        );
        let refused = handled(
            &mut server,
            &json!({
                "jsonrpc": "2.0",
                "id": request["id"],
                "error": { "code": -32603, "message": "the page closed" }
            }),
        );
        similar_asserts::assert_eq!(
            actual: refused,
            expected: vec![json!({
                "jsonrpc": "2.0",
                "method": LOG_MESSAGE_METHOD,
                "params": {
                    "type": 1,
                    "message": "the client did not retrieve the remote data: the page closed"
                }
            })]
        );
        let invalid_data = "the retrieved remote data is invalid: ";
        let invalid = handled(
            &mut server,
            &json!({ "jsonrpc": "2.0", "id": request["id"], "result": { "retrieved": 3 } }),
        );
        similar_asserts::assert_eq!(
            actual: logged(&invalid, invalid_data),
            expected: vec![json!([LOG_MESSAGE_METHOD, 1, invalid_data])]
        );
        similar_asserts::assert_eq!(actual: server.has_scheduled_analysis(), expected: false);
    }
}
#[cfg(test)]
mod workspace_shapes {
    use super::*;
    use indoc::indoc;
    use serde_json::{Value, json};

    const WORKFLOW_WITHOUT_JOBS: &str = indoc! {r#"
        on: push
        jobs: {}
    "#};

    fn handled(server: &mut BrowserLanguageServer, message: &Value) -> Vec<Value> {
        parsed(server.handle_message(&message.to_string()).unwrap())
    }

    fn analyzed(server: &mut BrowserLanguageServer) -> Vec<Value> {
        parsed(server.run_scheduled_analysis(None).unwrap())
    }

    fn parsed(texts: Vec<String>) -> Vec<Value> {
        texts
            .iter()
            .map(|text| serde_json::from_str(text).unwrap())
            .collect()
    }

    fn initialized() -> BrowserLanguageServer {
        let mut server = BrowserLanguageServer::new().unwrap();
        handled(
            &mut server,
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "workspaceFolders": [{ "uri": "file:///workspace", "name": "workspace" }],
                    "capabilities": { "experimental": { "actionlint/analysisNotes": true } }
                }
            }),
        );
        server
    }

    fn uri_of(path: &str) -> String {
        format!("file:///workspace/{path}")
    }

    fn open(server: &mut BrowserLanguageServer, path: &str, text: &str) {
        handled(
            server,
            &json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didOpen",
                "params": { "textDocument": {
                    "uri": uri_of(path), "languageId": "yaml", "version": 1, "text": text
                } }
            }),
        );
    }

    fn close(server: &mut BrowserLanguageServer, path: &str) {
        handled(
            server,
            &json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didClose",
                "params": { "textDocument": { "uri": uri_of(path) } }
            }),
        );
    }

    fn methods(messages: &[Value]) -> Vec<&str> {
        messages
            .iter()
            .map(|message| message["method"].as_str().unwrap_or("response"))
            .collect()
    }

    fn publications(messages: &[Value]) -> Vec<Value> {
        messages
            .iter()
            .filter(|message| message["method"] == "textDocument/publishDiagnostics")
            .map(|message| {
                let codes: Vec<&Value> = message["params"]["diagnostics"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|diagnostic| &diagnostic["code"])
                    .collect();
                json!([message["params"]["uri"], codes])
            })
            .collect()
    }

    #[test]
    fn an_emptied_workspace_withdraws_its_findings_and_a_workspace_without_github_is_checked() {
        let mut server = initialized();
        open(
            &mut server,
            ".github/workflows/ci.yml",
            WORKFLOW_WITHOUT_JOBS,
        );
        let opened = analyzed(&mut server);
        similar_asserts::assert_eq!(
            actual: methods(&opened),
            expected: ["textDocument/publishDiagnostics", "actionlint/analysisNotes"]
        );
        close(&mut server, ".github/workflows/ci.yml");
        similar_asserts::assert_eq!(
            actual: analyzed(&mut server),
            expected: vec![json!({
                "jsonrpc": "2.0",
                "method": "textDocument/publishDiagnostics",
                "params": { "uri": uri_of(".github/workflows/ci.yml"), "diagnostics": [] }
            })]
        );
        open(
            &mut server,
            "actions/setup/action.yml",
            indoc! {r#"
                name: Setup
                description: Set up
                runs:
                  using: composite
                  steps:
                    - run: echo setup
            "#},
        );
        similar_asserts::assert_eq!(
            actual: publications(&analyzed(&mut server)),
            expected: vec![json!([
                uri_of("actions/setup/action.yml"),
                ["missing-required-key"]
            ])]
        );
    }

    #[test]
    fn the_date_of_the_host_lets_runner_support_and_runtime_lifecycle_report() {
        let codes_on = |assessment_date: Option<CalendarDate>| {
            let mut server = initialized();
            open(
                &mut server,
                ".github/actionlint.yaml",
                "repository: { service: github.com }\n",
            );
            open(
                &mut server,
                ".github/workflows/ci.yml",
                indoc! {r#"
                    on: push
                    permissions: {}
                    jobs:
                      build:
                        runs-on: [self-hosted, linux, arm]
                        steps:
                          - uses: actions/setup-node@v4
                            with:
                              node-version: 16
                "#},
            );
            publications(&parsed(
                server.run_scheduled_analysis(assessment_date).unwrap(),
            ))
            .into_iter()
            .filter(|publication| publication[0] == json!(uri_of(".github/workflows/ci.yml")))
            .collect::<Vec<_>>()
        };
        similar_asserts::assert_eq!(
            actual: [codes_on(CalendarDate::parse("2026-12-08")), codes_on(None)],
            expected: [
                vec![json!([
                    uri_of(".github/workflows/ci.yml"),
                    ["unsupported", "support-ends"]
                ])],
                Vec::new(),
            ]
        );
    }

    #[test]
    fn a_workspace_folder_is_an_empty_directory_and_nothing_else_exists() {
        let roots = [PathBuf::from("/workspace")];
        let folders = EmptyWorkspaceFolders { roots: &roots };
        let root = Path::new("/workspace");
        let inside = Path::new("/workspace/action.yml");
        similar_asserts::assert_eq!(
            actual: folders.entry_kind(root),
            expected: Ok(Some(EntryKindAfterFollowingLinks::Directory))
        );
        similar_asserts::assert_eq!(actual: folders.entry_kind(inside), expected: Ok(None));
        similar_asserts::assert_eq!(actual: folders.read_directory(root), expected: Ok(Vec::new()));
        assert!(folders.read_directory(inside).unwrap_err().is_not_found());
        similar_asserts::assert_eq!(
            actual: folders.read_text_file(root).unwrap_err().failure,
            expected: FileSystemFailure::Io(io::ErrorKind::IsADirectory)
        );
        assert!(folders.read_text_file(inside).unwrap_err().is_not_found());
        similar_asserts::assert_eq!(actual: folders.working_directory(), expected: None);
        similar_asserts::assert_eq!(
            actual: folders.path_with_symbolic_links_resolved(inside),
            expected: Ok(inside.to_path_buf())
        );
    }
}
