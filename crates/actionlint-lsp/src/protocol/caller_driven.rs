use std::cell::RefCell;
use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;
use std::path::Path;
use std::path::PathBuf;
use std::rc::Rc;

use actionlint::CheckEnvironment;
use actionlint::CheckSettings;
use actionlint::RunnerHostInputs;
use actionlint::host::RemoteFileCachePolicy;
use actionlint::host::RemoteRepositoryFiles;
use actionlint::in_memory_check::RemoteDataFromCaller;
use actionlint::in_memory_check::RemoteRequest;
use actionlint::in_memory_check::RetrievedRemoteData;
use actionlint::in_memory_check::RetrievedRemoteDataByRequest;
use actionlint::in_memory_check::RetrievedTextOfFile;
use actionlint::memory::EmptyWorkspaceFolders;
use actionlint::memory::NoGitRepository;
use actionlint_github::runners::CalendarDate;
use actionlint_linter::external::UnavailablePluginLoader;
use actionlint_semantic::RepositoryFileScope;
use serde::Deserialize;
use serde::Serialize;

use crate::protocol::analysis_notes::AnalysisNote;
use crate::protocol::editor_projects::OpenDocumentsAlone;
use crate::protocol::file_uri::PathConvention;
use crate::protocol::json_rpc_message::JsonRpcMessage;
use crate::protocol::json_rpc_message::JsonRpcNotification;
use crate::protocol::json_rpc_message::JsonRpcRequest;
use crate::protocol::json_rpc_message::JsonRpcResponse;
use crate::protocol::json_rpc_message::RequestId;
use crate::protocol::json_rpc_message::ResponseOutcome;
use crate::protocol::remote_documents::WithoutRemoteDocumentFiles;
use crate::protocol::rename_requests::answer_rename;
use crate::protocol::session::ClientMessageOutcome;
use crate::protocol::session::LanguageServerSession;
use crate::protocol::session::LanguageServerSessionError;
use crate::protocol::snapshot_analysis::AnalysisSnapshot;
use crate::protocol::snapshot_analysis::analyze_snapshot;

pub const RETRIEVE_REMOTE_DATA_METHOD: &str = "actionlint/retrieveRemoteData";
const RETRIEVE_REMOTE_DATA_REQUEST_ID_PREFIX: &str = "actionlint/retrieveRemoteData/";
const CLIENT_HAS_NOT_RETRIEVED: &str = "the client has not retrieved it";
const IN_MEMORY_CACHE_DIRECTORY: &str = "/in-memory-cache";
const LOG_MESSAGE_METHOD: &str = "window/logMessage";
const ERROR_MESSAGE_TYPE: i32 = 1;

#[derive(Debug)]
pub enum CallerDrivenLanguageServerError {
    Session(LanguageServerSessionError),
    MessageSerialization(serde_json::Error),
}

impl fmt::Display for CallerDrivenLanguageServerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Session(error) => error.fmt(formatter),
            Self::MessageSerialization(error) => {
                write!(formatter, "a message could not be serialized: {error}")
            }
        }
    }
}

impl Error for CallerDrivenLanguageServerError {}

impl From<LanguageServerSessionError> for CallerDrivenLanguageServerError {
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

fn immutable_file(data: &RetrievedRemoteData) -> bool {
    matches!(
        data,
        RetrievedRemoteData::TextOfFile {
            retrieved: RetrievedTextOfFile::Text { .. },
            ..
        }
    )
}

fn is_retrieval_request_id(id: &RequestId) -> bool {
    matches!(id, RequestId::Text(text) if text.starts_with(RETRIEVE_REMOTE_DATA_REQUEST_ID_PREFIX))
}

fn log_message(message: String) -> Result<JsonRpcMessage, CallerDrivenLanguageServerError> {
    Ok(JsonRpcMessage::Notification(JsonRpcNotification {
        method: LOG_MESSAGE_METHOD.to_owned(),
        params: serde_json::to_value(LogMessageParams {
            kind: ERROR_MESSAGE_TYPE,
            message,
        })
        .map_err(CallerDrivenLanguageServerError::MessageSerialization)?,
    }))
}

/// A language server for a caller without threads, files or synchronous network access.
///
/// The caller passes each message of the client to the server, sends the returned texts to the
/// client, and runs the scheduled analysis when it has time. The server asks the client for the
/// remote data that a check lacks and checks again with each answer.
pub struct CallerDrivenLanguageServer {
    session: LanguageServerSession,
    host_notes: Vec<AnalysisNote>,
    scheduled_analysis: Option<AnalysisSnapshot>,
    retrieved: Rc<RetrievedRemoteDataByRequest>,
    asked: BTreeSet<RemoteRequest>,
    settled_requests: BTreeSet<RemoteRequest>,
    pending_retrieval: Option<RequestId>,
    sent_retrieval_requests: u64,
    outgoing_messages: Vec<JsonRpcMessage>,
}

impl CallerDrivenLanguageServer {
    pub fn new() -> Result<Self, CallerDrivenLanguageServerError> {
        Ok(Self {
            session: LanguageServerSession::new(None, PathConvention::Posix),
            host_notes: Vec::new(),
            scheduled_analysis: None,
            retrieved: Rc::default(),
            asked: BTreeSet::new(),
            settled_requests: BTreeSet::new(),
            pending_retrieval: None,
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
    ) -> Result<Vec<String>, CallerDrivenLanguageServerError> {
        match JsonRpcMessage::from_json_text(text) {
            Err(error) => {
                let logged = log_message(format!("a message is not JSON-RPC: {error}"))?;
                self.outgoing_messages.push(logged);
            }
            Ok(JsonRpcMessage::Response(response)) if is_retrieval_request_id(&response.id) => {
                self.receive_remote_data(response)?;
            }
            Ok(message) => {
                if let ClientMessageOutcome::Exit(_) =
                    self.session.handle_client_message(message)?
                {
                    self.replace_scheduled_analysis(None);
                    self.pending_retrieval = None;
                }
                for snapshot in self.session.take_renames_to_start() {
                    self.session
                        .complete_rename(answer_rename(snapshot, &OpenDocumentsAlone))?;
                }
                if let Some(newest) = self.newest_analysis_to_start() {
                    // The client owns cache expiry. Rechecks of this snapshot share one set of answers.
                    Rc::make_mut(&mut self.retrieved).retain(|_, data| immutable_file(data));
                    self.asked.clear();
                    self.pending_retrieval = None;
                    self.replace_scheduled_analysis(Some(newest));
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

    fn replace_scheduled_analysis(&mut self, next: Option<AnalysisSnapshot>) {
        if let Some(superseded) = std::mem::replace(&mut self.scheduled_analysis, next) {
            self.session.discard_snapshot(superseded);
        }
    }

    pub fn run_scheduled_analysis(
        &mut self,
        assessment_date: Option<CalendarDate>,
    ) -> Result<Vec<String>, CallerDrivenLanguageServerError> {
        let Some(snapshot) = self.scheduled_analysis.take() else {
            return Ok(Vec::new());
        };
        let unanswered = Rc::new(RefCell::new(BTreeSet::new()));
        let remote_files = |_policy: RemoteFileCachePolicy,
                            _cache_directory: &Path|
         -> Box<dyn RemoteRepositoryFiles> {
            Box::new(RemoteDataFromCaller::new(
                Rc::clone(&self.retrieved),
                Rc::clone(&unanswered),
                CLIENT_HAS_NOT_RETRIEVED,
            ))
        };
        let file_system = EmptyWorkspaceFolders::new(self.session.workspace_roots());
        let environment = CheckEnvironment {
            file_system: &file_system,
            git: &NoGitRepository,
            platform_cache_directory: Some(PathBuf::from(IN_MEMORY_CACHE_DIRECTORY)),
            remote_files: &remote_files,
            external_rule_provider_loader: &UnavailablePluginLoader,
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
            &self.host_notes,
            &WithoutRemoteDocumentFiles,
        );
        let requests: Vec<RemoteRequest> = unanswered
            .take()
            .into_iter()
            .filter(|request| !self.asked.contains(request))
            .collect();
        // A refresh would briefly replace a known answer with "the client has not retrieved it".
        if requests
            .iter()
            .any(|request| self.settled_requests.contains(request))
        {
            self.session.discard_snapshot(snapshot);
        } else {
            self.session.complete_analysis(completed)?;
        }
        if requests.is_empty() {
            self.settled_requests = std::mem::take(&mut self.asked);
        } else {
            self.sent_retrieval_requests += 1;
            let params = serde_json::to_value(RetrieveRemoteDataParams {
                requests: &requests,
            })
            .map_err(CallerDrivenLanguageServerError::MessageSerialization)?;
            self.asked.extend(requests);
            let id = RequestId::Text(format!(
                "{RETRIEVE_REMOTE_DATA_REQUEST_ID_PREFIX}{}",
                self.sent_retrieval_requests
            ));
            self.pending_retrieval = Some(id.clone());
            self.session.resend_analysis_notes_on_completion();
            self.outgoing_messages
                .push(JsonRpcMessage::Request(JsonRpcRequest {
                    id,
                    method: RETRIEVE_REMOTE_DATA_METHOD.to_owned(),
                    params,
                }));
        }
        self.outgoing_texts()
    }

    fn receive_remote_data(
        &mut self,
        response: JsonRpcResponse,
    ) -> Result<(), CallerDrivenLanguageServerError> {
        if self.pending_retrieval.as_ref() != Some(&response.id) {
            return Ok(());
        }
        self.pending_retrieval = None;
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
            }
            Err(message) => {
                let logged = log_message(message)?;
                self.outgoing_messages.push(logged);
            }
        }
        self.session.schedule_recheck_of_unchanged_documents();
        if let Some(newest) = self.newest_analysis_to_start() {
            self.replace_scheduled_analysis(Some(newest));
        }
        Ok(())
    }

    fn outgoing_texts(&mut self) -> Result<Vec<String>, CallerDrivenLanguageServerError> {
        self.session
            .take_outgoing_messages()
            .into_iter()
            .chain(std::mem::take(&mut self.outgoing_messages))
            .map(|message| {
                message
                    .to_json_text()
                    .map_err(CallerDrivenLanguageServerError::MessageSerialization)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::session::ANALYSIS_NOTES_METHOD;
    use indoc::indoc;
    use serde_json::Value;
    use serde_json::json;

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

    fn handle(server: &mut CallerDrivenLanguageServer, message: &Value) -> Vec<Value> {
        parse_messages(server.handle_message(&message.to_string()).unwrap())
    }

    fn analyze(server: &mut CallerDrivenLanguageServer) -> Vec<Value> {
        parse_messages(server.run_scheduled_analysis(None).unwrap())
    }

    fn parse_messages(texts: Vec<String>) -> Vec<Value> {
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

    fn remote_data_requests(messages: &[Value]) -> Vec<Value> {
        with_method(messages, RETRIEVE_REMOTE_DATA_METHOD)
            .into_iter()
            .map(|request| request["params"]["requests"].clone())
            .collect()
    }

    fn retrieval_request(messages: &[Value]) -> Value {
        with_method(messages, RETRIEVE_REMOTE_DATA_METHOD)[0].clone()
    }

    fn incomplete_analysis_details(messages: &[Value]) -> Vec<String> {
        with_method(messages, ANALYSIS_NOTES_METHOD)
            .into_iter()
            .flat_map(|notification| {
                notification["params"]["notes"]
                    .as_array()
                    .into_iter()
                    .flatten()
            })
            .filter(|note| note["kind"] == "reason")
            .filter_map(|note| note["reason"].as_str())
            .filter_map(|reason| reason.rsplit_once(": "))
            .map(|(_, detail)| detail.trim_end_matches(')').to_owned())
            .collect()
    }

    fn publication_codes(messages: &[Value]) -> Vec<Vec<&str>> {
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

    fn server_with_open_workflow() -> CallerDrivenLanguageServer {
        let mut server = CallerDrivenLanguageServer::new().unwrap();
        handle(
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
        handle(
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

    fn edit(server: &mut CallerDrivenLanguageServer, version: i32) -> Vec<Value> {
        handle(
            server,
            &json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didChange",
                "params": {
                    "textDocument": { "uri": WORKFLOW_URI, "version": version },
                    "contentChanges": [{ "text": WORKFLOW_THAT_CALLS_SETUP_NODE }]
                }
            }),
        );
        analyze(server)
    }

    fn with_retrieved(request: Value, retrieved: Value) -> Value {
        let mut data = request;
        data["retrieved"] = retrieved;
        data
    }

    #[test]
    fn document_schedules_analysis_that_runs_once() {
        let mut server = CallerDrivenLanguageServer::new().unwrap();
        let scheduled_before_a_document = server.has_scheduled_analysis();
        let mut server_with_a_document = server_with_open_workflow();
        let scheduled_by_the_document = server_with_a_document.has_scheduled_analysis();
        analyze(&mut server_with_a_document);
        similar_asserts::assert_eq!(
            actual: [
                scheduled_before_a_document,
                scheduled_by_the_document,
                server_with_a_document.has_scheduled_analysis()
            ],
            expected: [false, true, false]
        );
        similar_asserts::assert_eq!(
            actual: analyze(&mut server_with_a_document),
            expected: Vec::<Value>::new()
        );
        similar_asserts::assert_eq!(actual: analyze(&mut server), expected: Vec::<Value>::new());
    }

    #[test]
    fn server_analyses_newest_of_many_unanalysed_changes() {
        let mut server = server_with_open_workflow();
        for version in 2..=9 {
            handle(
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
            with_method(&analyze(&mut server), "textDocument/publishDiagnostics")
                .into_iter()
                .map(|publication| publication["params"]["version"].clone())
                .collect();
        similar_asserts::assert_eq!(actual: published_versions, expected: [json!(9)]);
    }

    #[test]
    fn server_asks_client_for_remote_data_and_rechecks_with_each_answer() {
        let mut server = server_with_open_workflow();
        let first = analyze(&mut server);
        similar_asserts::assert_eq!(
            actual: methods(&first),
            expected: ["actionlint/analysisNotes", RETRIEVE_REMOTE_DATA_METHOD]
        );
        similar_asserts::assert_eq!(
            actual: incomplete_analysis_details(&first),
            expected: [CLIENT_HAS_NOT_RETRIEVED]
        );
        similar_asserts::assert_eq!(
            actual: remote_data_requests(&first),
            expected: [json!([commit_of_setup_node()])]
        );

        let commit = with_retrieved(
            commit_of_setup_node(),
            json!({ "kind": "commit", "commit": SETUP_NODE_COMMIT }),
        );
        similar_asserts::assert_eq!(
            actual: handle(&mut server, &answer(&retrieval_request(&first), commit)),
            expected: Vec::<Value>::new()
        );
        let second = analyze(&mut server);
        similar_asserts::assert_eq!(
            actual: remote_data_requests(&second),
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
        handle(&mut server, &answer(&retrieval_request(&second), manifest));
        let complete = analyze(&mut server);
        similar_asserts::assert_eq!(
            actual: methods(&complete),
            expected: ["textDocument/publishDiagnostics", "actionlint/analysisNotes"]
        );
        similar_asserts::assert_eq!(
            actual: publication_codes(&complete),
            expected: [["input-not-declared-by-action"]]
        );
        similar_asserts::assert_eq!(
            actual: &complete[1]["params"]["notes"],
            expected: &json!([])
        );

        let refresh = edit(&mut server, 2);
        similar_asserts::assert_eq!(actual: methods(&refresh), expected: [RETRIEVE_REMOTE_DATA_METHOD]);
        let revision = retrieval_request(&refresh);
        similar_asserts::assert_eq!(actual: &revision["params"]["requests"], expected: &json!([commit_of_setup_node()]));
        let commit = with_retrieved(
            commit_of_setup_node(),
            json!({ "kind": "commit", "commit": SETUP_NODE_COMMIT }),
        );
        handle(&mut server, &answer(&revision, commit));
        let cached = analyze(&mut server);
        assert!(remote_data_requests(&cached).is_empty());
        similar_asserts::assert_eq!(actual: methods(&cached), expected: ["textDocument/publishDiagnostics", ANALYSIS_NOTES_METHOD]);
        similar_asserts::assert_eq!(actual: &cached[1]["params"]["notes"], expected: &json!([]));
        similar_asserts::assert_eq!(actual: publication_codes(&cached), expected: [["input-not-declared-by-action"]]);
    }

    #[test]
    fn refreshing_a_missing_revision_never_publishes_an_intermediate_clear() {
        let mut server = server_with_open_workflow();
        let mut first = analyze(&mut server);
        let missing = with_retrieved(
            commit_of_setup_node(),
            json!({ "kind": "revision-not-found" }),
        );
        let mut head = commit_of_setup_node();
        head["gitRef"] = json!("HEAD");
        let found = with_retrieved(
            head,
            json!({ "kind": "commit", "commit": SETUP_NODE_COMMIT }),
        );
        for version in 1..=2 {
            if version == 2 {
                first = edit(&mut server, version);
                similar_asserts::assert_eq!(actual: methods(&first), expected: [RETRIEVE_REMOTE_DATA_METHOD]);
            }
            handle(
                &mut server,
                &answer(&retrieval_request(&first), missing.clone()),
            );
            let second = analyze(&mut server);
            if version == 2 {
                similar_asserts::assert_eq!(actual: methods(&second), expected: [RETRIEVE_REMOTE_DATA_METHOD]);
            }
            handle(
                &mut server,
                &answer(&retrieval_request(&second), found.clone()),
            );
            let complete = analyze(&mut server);
            similar_asserts::assert_eq!(actual: methods(&complete), expected: ["textDocument/publishDiagnostics", ANALYSIS_NOTES_METHOD]);
            assert!(!publication_codes(&complete)[0].is_empty());
        }
    }

    #[test]
    fn edits_refresh_missing_refs_and_access_and_ignore_superseded_replies() {
        let mut server = server_with_open_workflow();
        let mut first = analyze(&mut server);
        let mut head = commit_of_setup_node();
        head["gitRef"] = json!("HEAD");
        let found = with_retrieved(
            head.clone(),
            json!({ "kind": "commit", "commit": SETUP_NODE_COMMIT }),
        );
        let missing = json!({ "kind": "revision-not-found" });
        for version in 2..=3 {
            similar_asserts::assert_eq!(actual: remote_data_requests(&first), expected: [json!([commit_of_setup_node()])]);
            let reply = with_retrieved(commit_of_setup_node(), missing.clone());
            handle(&mut server, &answer(&retrieval_request(&first), reply));
            let second = analyze(&mut server);
            assert!(publication_codes(&second).iter().all(Vec::is_empty));
            similar_asserts::assert_eq!(actual: remote_data_requests(&second), expected: [json!([head])]);
            let pending = retrieval_request(&second);
            first = edit(&mut server, version);
            handle(&mut server, &answer(&pending, found.clone()));
            assert!(!server.has_scheduled_analysis());
        }
        let reply = with_retrieved(commit_of_setup_node(), missing.clone());
        handle(&mut server, &answer(&retrieval_request(&first), reply));
        let pending = retrieval_request(&analyze(&mut server));
        handle(
            &mut server,
            &answer(&pending, with_retrieved(head, missing)),
        );
        let finished = analyze(&mut server);
        assert!(remote_data_requests(&finished).is_empty());
        assert!(publication_codes(&finished).iter().all(Vec::is_empty));
        handle(&mut server, &answer(&pending, found));
        assert!(!server.has_scheduled_analysis());
        let again = edit(&mut server, 4);
        let reply = with_retrieved(
            commit_of_setup_node(),
            json!({ "kind": "revision-not-found" }),
        );
        handle(&mut server, &answer(&retrieval_request(&again), reply));
        assert!(!remote_data_requests(&analyze(&mut server)).is_empty());
    }

    #[test]
    fn a_missing_manifest_is_checked_again_after_an_edit() {
        let mut server = server_with_open_workflow();
        let mut first = analyze(&mut server);
        for version in 2..=3 {
            let commit = with_retrieved(
                commit_of_setup_node(),
                json!({ "kind": "commit", "commit": SETUP_NODE_COMMIT }),
            );
            handle(&mut server, &answer(&retrieval_request(&first), commit));
            let lookup = analyze(&mut server);
            similar_asserts::assert_eq!(actual: remote_data_requests(&lookup), expected: [json!([manifest_of_setup_node()])]);
            let missing = with_retrieved(
                manifest_of_setup_node(),
                json!({ "kind": "file-not-found" }),
            );
            handle(&mut server, &answer(&retrieval_request(&lookup), missing));
            let mut alternate = manifest_of_setup_node();
            alternate["path"] = json!("action.yaml");
            similar_asserts::assert_eq!(actual: remote_data_requests(&analyze(&mut server)), expected: [json!([alternate])]);
            first = edit(&mut server, version);
        }
    }

    #[test]
    fn server_retries_failed_retrieval_only_after_edit() {
        let mut server = server_with_open_workflow();
        let first = analyze(&mut server);
        let failed = with_retrieved(
            commit_of_setup_node(),
            json!({ "kind": "retrieval-failed", "detail": "GitHub answered with status 403" }),
        );
        handle(&mut server, &answer(&retrieval_request(&first), failed));
        let after_the_failure = analyze(&mut server);
        similar_asserts::assert_eq!(
            actual: methods(&after_the_failure),
            expected: ["actionlint/analysisNotes"]
        );
        similar_asserts::assert_eq!(
            actual: incomplete_analysis_details(&after_the_failure),
            expected: ["GitHub answered with status 403"]
        );
        similar_asserts::assert_eq!(
            actual: remote_data_requests(&edit(&mut server, 2)),
            expected: [json!([commit_of_setup_node()])]
        );
    }

    #[test]
    fn change_replaces_pending_analysis() {
        let mut server = server_with_open_workflow();
        handle(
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
        let published = analyze(&mut server);
        similar_asserts::assert_eq!(
            actual: with_method(&published, "textDocument/publishDiagnostics")
                .into_iter()
                .map(|publication| &publication["params"]["version"])
                .collect::<Vec<_>>(),
            expected: [&json!(2)]
        );
        similar_asserts::assert_eq!(
            actual: remote_data_requests(&published),
            expected: Vec::<Value>::new()
        );
    }

    fn log_summaries(messages: &[Value], prefix: &str) -> Vec<Value> {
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
    fn server_logs_unreadable_message_and_refused_retrieval() {
        let mut server = server_with_open_workflow();
        let request = retrieval_request(&analyze(&mut server));
        let not_json_rpc = "a message is not JSON-RPC: ";
        similar_asserts::assert_eq!(
            actual: log_summaries(&parse_messages(server.handle_message("{").unwrap()), not_json_rpc),
            expected: vec![json!([LOG_MESSAGE_METHOD, 1, not_json_rpc])]
        );
        let refused = handle(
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
        let request = retrieval_request(&edit(&mut server, 2));
        let invalid = handle(
            &mut server,
            &json!({ "jsonrpc": "2.0", "id": request["id"], "result": { "retrieved": 3 } }),
        );
        similar_asserts::assert_eq!(
            actual: log_summaries(&invalid, invalid_data),
            expected: vec![json!([LOG_MESSAGE_METHOD, 1, invalid_data])]
        );
        let settled = analyze(&mut server);
        similar_asserts::assert_eq!(actual: methods(&settled), expected: [ANALYSIS_NOTES_METHOD]);
        assert!(!server.has_scheduled_analysis());
    }
}

#[cfg(test)]
mod workspace_shapes {
    use super::*;
    use indoc::indoc;
    use serde_json::Value;
    use serde_json::json;

    const WORKFLOW_WITHOUT_JOBS: &str = indoc! {r#"
        on: push
        jobs: {}
    "#};

    fn handle(server: &mut CallerDrivenLanguageServer, message: &Value) -> Vec<Value> {
        parse_messages(server.handle_message(&message.to_string()).unwrap())
    }

    fn analyze(server: &mut CallerDrivenLanguageServer) -> Vec<Value> {
        parse_messages(server.run_scheduled_analysis(None).unwrap())
    }

    fn parse_messages(texts: Vec<String>) -> Vec<Value> {
        texts
            .iter()
            .map(|text| serde_json::from_str(text).unwrap())
            .collect()
    }

    fn initialize_server() -> CallerDrivenLanguageServer {
        let mut server = CallerDrivenLanguageServer::new().unwrap();
        handle(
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

    fn open(server: &mut CallerDrivenLanguageServer, path: &str, text: &str) {
        handle(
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

    fn close(server: &mut CallerDrivenLanguageServer, path: &str) {
        handle(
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
    fn server_withdraws_emptied_workspace_findings_and_checks_workspace_without_github() {
        let mut server = initialize_server();
        open(
            &mut server,
            ".github/workflows/ci.yml",
            WORKFLOW_WITHOUT_JOBS,
        );
        let opened = analyze(&mut server);
        similar_asserts::assert_eq!(
            actual: methods(&opened),
            expected: ["textDocument/publishDiagnostics", "actionlint/analysisNotes"]
        );
        close(&mut server, ".github/workflows/ci.yml");
        similar_asserts::assert_eq!(
            actual: analyze(&mut server),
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
            actual: publications(&analyze(&mut server)),
            expected: vec![json!([
                uri_of("actions/setup/action.yml"),
                ["missing-required-key"]
            ])]
        );
    }

    #[test]
    fn host_date_lets_runner_support_and_runtime_lifecycle_report() {
        let codes_on = |assessment_date: Option<CalendarDate>| {
            let mut server = initialize_server();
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
            publications(&parse_messages(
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
}
