mod changes;
mod fix_all;
mod fix_validity;
mod hovers;
mod navigation;
mod notes;
mod plugins;
mod publication;
mod refused;
mod remote_file_cache;
mod rename_requests;
mod unanswered_renames;
mod uses_rewrites;

use std::path::Path;
use std::path::PathBuf;

use actionlint::CheckEnvironment;
use actionlint::CheckSettings;
use actionlint::host::FileSystem;
use actionlint::host::GitRepository;
use actionlint::host::RemoteFileCachePolicy;
use actionlint::host::RemoteRepositoryFiles;
use actionlint::in_memory_check::RemoteDataFromCaller;
use actionlint::memory::InMemoryFileSystem;
use actionlint::memory::InMemoryRemoteRepositoryFiles;
use actionlint::memory::NoGitRepository;
use actionlint_linter::external::ExternalRuleProviderLoader;
use actionlint_linter::external::UnavailablePluginLoader;
use actionlint_lsp::AnalysisNote;
use actionlint_lsp::AnalysisSnapshot;
use actionlint_lsp::ClientMessageOutcome;
use actionlint_lsp::JsonRpcMessage;
use actionlint_lsp::LanguageServerSession;
use actionlint_lsp::OpenDocumentsAlone;
use actionlint_lsp::PathConvention;
use actionlint_lsp::RemoteDocumentFiles;
use actionlint_lsp::ServerExit;
use actionlint_lsp::WithoutRemoteDocumentFiles;
use actionlint_lsp::analyze_snapshot;
use actionlint_lsp::answer_rename;
use actionlint_semantic::RepositoryFileScope;
use serde_json::Value;
use serde_json::json;

pub(crate) const WORKSPACE_URI: &str = "file:///workspace";

pub(crate) fn uri_of(path_in_workspace: &str) -> String {
    format!("{WORKSPACE_URI}/{path_in_workspace}")
}

pub(crate) fn disk(files: &[(&str, &str)]) -> InMemoryFileSystem {
    files
        .iter()
        .fold(InMemoryFileSystem::new(), |disk, (path, text)| {
            disk.with_file(&format!("/workspace/{path}"), *text)
        })
}

pub(crate) fn no_remote_files(
    _policy: RemoteFileCachePolicy,
    _cache_directory: &Path,
) -> Box<dyn RemoteRepositoryFiles> {
    Box::new(InMemoryRemoteRepositoryFiles::new())
}

pub(crate) fn offline(
    _policy: RemoteFileCachePolicy,
    _cache_directory: &Path,
) -> Box<dyn RemoteRepositoryFiles> {
    Box::new(RemoteDataFromCaller::new(
        Default::default(),
        Default::default(),
        "offline",
    ))
}

pub(crate) type HostRemoteFiles =
    Box<dyn Fn(RemoteFileCachePolicy, &Path) -> Box<dyn RemoteRepositoryFiles>>;

pub(crate) struct Editor {
    pub(crate) session: LanguageServerSession,
    pub(crate) disk: InMemoryFileSystem,
    pub(crate) git: Box<dyn GitRepository>,
    pub(crate) settings: CheckSettings,
    pub(crate) external_rule_provider_loader: Box<dyn ExternalRuleProviderLoader>,
    pub(crate) remote_files: HostRemoteFiles,
    pub(crate) host_notes: Vec<AnalysisNote>,
    pub(crate) remote_document_files: Box<dyn RemoteDocumentFiles>,
    last_request: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Publication {
    pub(crate) uri: String,
    pub(crate) version: Option<i64>,
    pub(crate) codes: Vec<String>,
}

pub(crate) fn publication(
    path_in_workspace: &str,
    version: Option<i64>,
    codes: &[&str],
) -> Publication {
    Publication {
        uri: uri_of(path_in_workspace),
        version,
        codes: codes.iter().map(|code| (*code).to_owned()).collect(),
    }
}

pub(crate) fn codes_of(diagnostics: &Value) -> Vec<String> {
    diagnostics
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|diagnostic| diagnostic["code"].as_str())
        .map(str::to_owned)
        .collect()
}

pub(crate) fn publications(messages: &[Value]) -> Vec<Publication> {
    messages
        .iter()
        .filter(|message| message["method"] == "textDocument/publishDiagnostics")
        .map(|message| Publication {
            uri: message["params"]["uri"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            version: message["params"]["version"].as_i64(),
            codes: codes_of(&message["params"]["diagnostics"]),
        })
        .collect()
}

pub(crate) fn methods(messages: &[Value]) -> Vec<String> {
    messages
        .iter()
        .map(|message| message["method"].as_str().unwrap_or("response").to_owned())
        .collect()
}

pub(crate) fn position_at(text: &str, offset: usize) -> Value {
    let before = &text[..offset];
    let line_start = before.rfind('\n').map_or(0, |index| index + 1);
    json!({
        "line": before.matches('\n').count(),
        "character": before[line_start..].encode_utf16().count()
    })
}

pub(crate) fn offset_of(text: &str, needle: &str) -> usize {
    text.find(needle)
        .unwrap_or_else(|| panic!("{needle:?} is in the text"))
}

pub(crate) fn position_of(text: &str, needle: &str) -> Value {
    position_at(text, offset_of(text, needle))
}

pub(crate) fn range_of(text: &str, needle: &str) -> Value {
    let start = offset_of(text, needle);
    json!({ "start": position_at(text, start), "end": position_at(text, start + needle.len()) })
}

pub(crate) fn whole_document(text: &str) -> Value {
    json!({ "start": position_at(text, 0), "end": position_at(text, text.len()) })
}

pub(crate) fn byte_offset_at(text: &str, position: &Value) -> usize {
    let line = usize::try_from(position["line"].as_u64().unwrap_or_default()).unwrap_or_default();
    let character =
        usize::try_from(position["character"].as_u64().unwrap_or_default()).unwrap_or_default();
    let line_start: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
    let mut units = 0;
    for (offset, character_in_line) in text[line_start..].char_indices() {
        if units >= character {
            return line_start + offset;
        }
        units += character_in_line.len_utf16();
    }
    text.len()
}

pub(crate) fn text_with_edits_applied(text: &str, edits: &Value) -> String {
    let mut replacements: Vec<(usize, usize, &str)> = edits
        .as_array()
        .into_iter()
        .flatten()
        .map(|edit| {
            (
                byte_offset_at(text, &edit["range"]["start"]),
                byte_offset_at(text, &edit["range"]["end"]),
                edit["newText"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    replacements.sort_by_key(|(start, _, _)| std::cmp::Reverse(*start));
    let mut changed = text.to_owned();
    for (start, end, new_text) in replacements {
        changed.replace_range(start..end, new_text);
    }
    changed
}

impl Editor {
    pub(crate) fn before_initialize() -> Self {
        Self {
            session: LanguageServerSession::new(None, PathConvention::Posix),
            disk: InMemoryFileSystem::new(),
            git: Box::new(NoGitRepository),
            settings: CheckSettings::default(),
            external_rule_provider_loader: Box::new(UnavailablePluginLoader),
            remote_files: Box::new(no_remote_files),
            host_notes: Vec::new(),
            remote_document_files: Box::new(WithoutRemoteDocumentFiles),
            last_request: 0,
        }
    }

    pub(crate) fn with_capabilities(capabilities: Value) -> Self {
        let mut editor = Self::before_initialize();
        editor.initialize(json!({
            "processId": null,
            "workspaceFolders": [{ "uri": WORKSPACE_URI, "name": "workspace" }],
            "capabilities": capabilities
        }));
        editor
    }

    pub(crate) fn in_workspace() -> Self {
        Self::with_capabilities(json!({}))
    }

    pub(crate) fn without_workspace_folders() -> Self {
        let mut editor = Self::before_initialize();
        editor.initialize(json!({ "processId": null, "capabilities": {} }));
        editor
    }

    pub(crate) fn initialize(&mut self, parameters: Value) -> Vec<Value> {
        self.last_request += 1;
        let sent = self.send(json!({
            "jsonrpc": "2.0", "id": self.last_request, "method": "initialize", "params": parameters
        }));
        self.notify("initialized", json!({}));
        sent
    }

    pub(crate) fn send(&mut self, message: Value) -> Vec<Value> {
        let message = JsonRpcMessage::from_json_text(&message.to_string()).unwrap();
        similar_asserts::assert_eq!(
            actual: self.session.handle_client_message(message).unwrap(),
            expected: ClientMessageOutcome::KeepServing
        );
        for snapshot in self.session.take_renames_to_start() {
            self.session
                .complete_rename(answer_rename(snapshot, &OpenDocumentsAlone))
                .unwrap();
        }
        self.take_outgoing()
    }

    pub(crate) fn notify_without_renames(&mut self, method: &str, parameters: Value) {
        let message = json!({ "jsonrpc": "2.0", "method": method, "params": parameters });
        self.session
            .handle_client_message(JsonRpcMessage::from_json_text(&message.to_string()).unwrap())
            .unwrap();
    }

    pub(crate) fn take_outgoing(&mut self) -> Vec<Value> {
        self.session
            .take_outgoing_messages()
            .iter()
            .map(|message| serde_json::from_str(&message.to_json_text().unwrap()).unwrap())
            .collect()
    }

    pub(crate) fn notify(&mut self, method: &str, parameters: Value) -> Vec<Value> {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": parameters }))
    }

    pub(crate) fn request(&mut self, method: &str, parameters: Value) -> Value {
        self.last_request += 1;
        let id = self.last_request;
        let sent = self
            .send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": parameters }));
        let mut responses: Vec<Value> = sent
            .into_iter()
            .filter(|message| message["id"] == id && message.get("method").is_none())
            .collect();
        similar_asserts::assert_eq!(actual: responses.len(), expected: 1);
        responses.remove(0)
    }

    pub(crate) fn open(&mut self, path: &str, version: i64, text: &str) -> Vec<Value> {
        self.notify(
            "textDocument/didOpen",
            json!({ "textDocument": {
                "uri": uri_of(path), "languageId": "yaml", "version": version, "text": text
            } }),
        )
    }

    pub(crate) fn replace_text(&mut self, path: &str, version: i64, text: &str) -> Vec<Value> {
        self.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": uri_of(path), "version": version },
                "contentChanges": [{ "text": text }]
            }),
        )
    }

    pub(crate) fn change_ranges(
        &mut self,
        path: &str,
        version: i64,
        changes: &[(Value, &str)],
    ) -> Vec<Value> {
        let content_changes: Vec<Value> = changes
            .iter()
            .map(|(range, text)| json!({ "range": range, "text": text }))
            .collect();
        self.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": uri_of(path), "version": version },
                "contentChanges": content_changes
            }),
        )
    }

    pub(crate) fn close(&mut self, path: &str) -> Vec<Value> {
        self.notify(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": uri_of(path) } }),
        )
    }

    pub(crate) fn save(&mut self, path: &str) -> Vec<Value> {
        self.notify(
            "textDocument/didSave",
            json!({ "textDocument": { "uri": uri_of(path) } }),
        )
    }

    pub(crate) fn file_changed_on_disk(&mut self, path: &str) -> Vec<Value> {
        self.notify(
            "workspace/didChangeWatchedFiles",
            json!({ "changes": [{ "uri": uri_of(path), "type": 2 }] }),
        )
    }

    pub(crate) fn snapshots(&mut self) -> Vec<AnalysisSnapshot> {
        self.session.take_analyses_to_start()
    }

    pub(crate) fn complete_on(
        &mut self,
        snapshot: &AnalysisSnapshot,
        file_system: &dyn FileSystem,
    ) -> Vec<Value> {
        let environment = CheckEnvironment {
            file_system,
            git: &*self.git,
            platform_cache_directory: Some(PathBuf::from("/cache")),
            remote_files: &*self.remote_files,
            external_rule_provider_loader: &*self.external_rule_provider_loader,
            repository_file_scope: RepositoryFileScope::WholeRepository,
        };
        let completed = analyze_snapshot(
            &environment,
            &self.settings,
            snapshot,
            &self.host_notes,
            &*self.remote_document_files,
        );
        self.session.complete_analysis(completed).unwrap();
        self.take_outgoing()
    }

    pub(crate) fn complete(&mut self, snapshot: &AnalysisSnapshot) -> Vec<Value> {
        let disk = self.disk.clone();
        self.complete_on(snapshot, &disk)
    }

    pub(crate) fn analyze(&mut self) -> Vec<Value> {
        let mut sent = Vec::new();
        for snapshot in self.snapshots() {
            sent.extend(self.complete(&snapshot));
        }
        sent
    }

    pub(crate) fn code_actions(&mut self, path: &str, range: Value) -> Value {
        self.request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": uri_of(path) },
                "range": range,
                "context": { "diagnostics": [] }
            }),
        )["result"]
            .clone()
    }

    pub(crate) fn hover(&mut self, path: &str, position: Value) -> Value {
        self.request(
            "textDocument/hover",
            json!({ "textDocument": { "uri": uri_of(path) }, "position": position }),
        )["result"]
            .clone()
    }

    pub(crate) fn exit(&mut self) -> ClientMessageOutcome {
        let exit = JsonRpcMessage::from_json_text(r#"{"jsonrpc":"2.0","method":"exit"}"#).unwrap();
        self.session.handle_client_message(exit).unwrap()
    }
}

#[test]
fn initialize_result_declares_server_capabilities() {
    let mut editor = Editor::before_initialize();
    let sent = editor.initialize(json!({ "processId": null, "capabilities": {} }));
    similar_asserts::assert_eq!(
        actual: sent,
        expected: vec![json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {
                "capabilities": {
                    "positionEncoding": "utf-16",
                    "textDocumentSync": { "openClose": true, "change": 2, "save": true },
                    "hoverProvider": true,
                    "definitionProvider": true,
                    "referencesProvider": true,
                    "documentHighlightProvider": true,
                    "codeActionProvider": {
                        "codeActionKinds": ["quickfix", "quickfix.needs-review", "source.fixAll.actionlint", "refactor.rewrite"]
                    },
                    "renameProvider": { "prepareProvider": true }
                },
                "serverInfo": { "name": "actionlint", "version": env!("CARGO_PKG_VERSION") }
            }
        })]
    );
}

#[test]
fn exit_after_shutdown_reports_orderly_exit() {
    let mut editor = Editor::in_workspace();
    similar_asserts::assert_eq!(
        actual: editor.request("shutdown", Value::Null),
        expected: json!({ "jsonrpc": "2.0", "id": 2, "result": null })
    );
    similar_asserts::assert_eq!(
        actual: editor.exit(),
        expected: ClientMessageOutcome::Exit(ServerExit::ExitAfterShutdownRequest)
    );
}
