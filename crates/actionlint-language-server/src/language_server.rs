use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use actionlint::source_text::{SourceId, SourceText};
use actionlint::{CheckEnvironment, CommandLineSettings, check_paths_with_configuration};
use lsp_server::{
    Connection, ErrorCode, Message, Notification, ProtocolError, Request, RequestId, Response,
    ResponseError,
};
use lsp_types::notification::{
    DidChangeTextDocument, DidChangeWatchedFiles, DidCloseTextDocument, DidOpenTextDocument, Exit,
    LogMessage, Notification as _, PublishDiagnostics,
};
use lsp_types::request::{
    CodeActionRequest, HoverRequest, RegisterCapability, Request as _, Shutdown,
};
use lsp_types::{
    CodeAction, CodeActionKind, CodeActionOptions, CodeActionOrCommand, CodeActionParams,
    CodeActionProviderCapability, DidChangeTextDocumentParams, DidChangeWatchedFilesParams,
    DidChangeWatchedFilesRegistrationOptions, DidCloseTextDocumentParams,
    DidOpenTextDocumentParams, FileSystemWatcher, GlobPattern, Hover, HoverContents, HoverParams,
    HoverProviderCapability, InitializeParams, InitializeResult, LogMessageParams, MarkupContent,
    MarkupKind, MessageType, Position, PositionEncodingKind, PublishDiagnosticsParams, Range,
    Registration, RegistrationParams, ServerCapabilities, ServerInfo,
    TextDocumentContentChangeEvent, TextDocumentSyncCapability, TextDocumentSyncKind,
    TextDocumentSyncOptions, Uri, WorkspaceEdit,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::file_uri::{FileUriProblem, file_uri_of_path, path_of_file_uri};
use crate::open_document_overlay::OpenDocumentOverlay;
use crate::position_conversion::byte_span_of;
use crate::published_diagnostics::{
    FixPreference, NEEDS_REVIEW_FIX_KIND, PublishedAnalysis, PublishedDiagnostic,
    UnplacedDiagnostic, UnplacedLocationReason, published_analysis,
};
use crate::rule_explanation::{
    RuleListingError, RulesListing, builtin_rule_listings, rule_explanation,
};

pub const SERVER_NAME: &str = "actionlint";
pub const WATCHED_FILES_REGISTRATION_ID: &str = "actionlint-watched-files";

// The configuration file candidates follow upstream/actionlint docs/config.md:22.
pub const WATCHED_FILE_GLOBS: [&str; 4] = [
    "**/.github/actionlint.{yaml,yml,json,jsonc,toml}",
    "**/.github/workflows/*.{yml,yaml}",
    "**/action.{yml,yaml}",
    "**/Dockerfile",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerExit {
    ExitAfterShutdownRequest,
    ExitWithoutShutdownRequest,
}

#[derive(Debug)]
pub enum LanguageServerError {
    Protocol(ProtocolError),
    InvalidInitializeParameters(serde_json::Error),
    MessageSerialization(serde_json::Error),
    RuleListing(RuleListingError),
    ConnectionClosedBeforeExit,
}

impl fmt::Display for LanguageServerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Protocol(error) => write!(formatter, "the protocol failed: {error}"),
            Self::InvalidInitializeParameters(error) => {
                write!(formatter, "the initialize parameters are invalid: {error}")
            }
            Self::MessageSerialization(error) => {
                write!(formatter, "a message could not be serialized: {error}")
            }
            Self::RuleListing(error) => write!(formatter, "the rules are invalid: {error}"),
            Self::ConnectionClosedBeforeExit => {
                formatter.write_str("the client closed the connection before the exit notification")
            }
        }
    }
}

impl Error for LanguageServerError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ServerPhase {
    Running,
    ShutdownRequested,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchedFileRegistration {
    ClientRegistersDynamically,
    ClientCannotRegisterDynamically,
}

struct OpenDocument {
    uri: Uri,
    version: i32,
    text: String,
}

struct LanguageServer<'server> {
    connection: &'server Connection,
    environment: &'server CheckEnvironment<'server>,
    settings: &'server CommandLineSettings,
    workspace_roots: Vec<PathBuf>,
    open_documents: BTreeMap<PathBuf, OpenDocument>,
    published: PublishedAnalysis,
    rules: RulesListing,
    phase: ServerPhase,
}

fn server_capabilities() -> ServerCapabilities {
    ServerCapabilities {
        position_encoding: Some(PositionEncodingKind::UTF16),
        text_document_sync: Some(TextDocumentSyncCapability::Options(
            TextDocumentSyncOptions {
                open_close: Some(true),
                change: Some(TextDocumentSyncKind::INCREMENTAL),
                ..TextDocumentSyncOptions::default()
            },
        )),
        hover_provider: Some(HoverProviderCapability::Simple(true)),
        code_action_provider: Some(CodeActionProviderCapability::Options(CodeActionOptions {
            code_action_kinds: Some(vec![
                CodeActionKind::QUICKFIX,
                CodeActionKind::new(NEEDS_REVIEW_FIX_KIND),
            ]),
            ..CodeActionOptions::default()
        })),
        ..ServerCapabilities::default()
    }
}

fn workspace_roots(parameters: &InitializeParams) -> Vec<PathBuf> {
    parameters
        .workspace_folders
        .iter()
        .flatten()
        .filter_map(|folder| path_of_file_uri(&folder.uri).ok())
        .collect()
}

fn watched_file_registration(parameters: &InitializeParams) -> WatchedFileRegistration {
    let dynamic = parameters
        .capabilities
        .workspace
        .as_ref()
        .and_then(|workspace| workspace.did_change_watched_files)
        .and_then(|watched| watched.dynamic_registration);
    if dynamic == Some(true) {
        WatchedFileRegistration::ClientRegistersDynamically
    } else {
        WatchedFileRegistration::ClientCannotRegisterDynamically
    }
}

fn parameters_of<P: DeserializeOwned>(value: serde_json::Value) -> Result<P, serde_json::Error> {
    serde_json::from_value(value)
}

fn position_is_within(position: Position, range: Range) -> bool {
    let key = |position: Position| (position.line, position.character);
    key(range.start) <= key(position) && key(position) <= key(range.end)
}

fn ranges_touch(left: Range, right: Range) -> bool {
    let key = |position: Position| (position.line, position.character);
    key(left.start) <= key(right.end) && key(right.start) <= key(left.end)
}

fn hover_section(rules: &RulesListing, published: &PublishedDiagnostic) -> String {
    let mut section = format!(
        "**{}** `{}`\n\n{}",
        published.rule, published.code, published.diagnostic.message
    );
    if let Some(explanation) = rule_explanation(rules, &published.rule) {
        section.push_str("\n\n```text\n");
        section.push_str(&explanation);
        section.push_str("```");
    }
    section
}

fn unplaced_log_message(unplaced: &UnplacedDiagnostic) -> String {
    let reason = match &unplaced.reason {
        UnplacedLocationReason::SourceIsMissing => {
            "its source is missing from the project".to_owned()
        }
        UnplacedLocationReason::PathHasNoFileUri(path) => {
            format!("{} has no file URI", path.display())
        }
        UnplacedLocationReason::SpanIsNotOnCharacterBoundaries => {
            "its span does not start and end on character boundaries".to_owned()
        }
    };
    format!(
        "a {} finding has no place in the editor because {reason}: {}",
        unplaced.rule, unplaced.message
    )
}

fn uri_problem(problem: &FileUriProblem) -> &'static str {
    match problem {
        FileUriProblem::NotAFileUri => "it is not a file URI",
        FileUriProblem::NamesAnotherHost => "it names a host other than this machine",
        FileUriProblem::InvalidPercentEncoding => "it holds an invalid percent encoding",
        FileUriProblem::PathIsNotUtf8 => "its path is not UTF-8",
        FileUriProblem::PathIsNotAbsolute => "its path is not absolute",
    }
}

enum ContentChangeFailure {
    RangeOutsideTheDocument(Range),
}

fn applied_change(
    text: &str,
    change: &TextDocumentContentChangeEvent,
) -> Result<String, ContentChangeFailure> {
    let Some(range) = change.range else {
        return Ok(change.text.clone());
    };
    let failure = || ContentChangeFailure::RangeOutsideTheDocument(range);
    let source = SourceText::new(SourceId::new(0), "", text).map_err(|_| failure())?;
    let span = byte_span_of(&source, range).ok_or_else(failure)?;
    let mut changed = text.to_owned();
    changed.replace_range(span.start().to_usize()..span.end().to_usize(), &change.text);
    Ok(changed)
}

impl<'server> LanguageServer<'server> {
    fn send(&self, message: Message) -> Result<(), LanguageServerError> {
        self.connection
            .sender
            .send(message)
            .map_err(|_| LanguageServerError::ConnectionClosedBeforeExit)
    }

    fn notify(&self, method: &str, parameters: impl Serialize) -> Result<(), LanguageServerError> {
        let params =
            serde_json::to_value(parameters).map_err(LanguageServerError::MessageSerialization)?;
        self.send(Message::Notification(Notification {
            method: method.to_owned(),
            params,
        }))
    }

    fn respond(
        &self,
        id: RequestId,
        result: Result<serde_json::Value, ResponseError>,
    ) -> Result<(), LanguageServerError> {
        self.send(Message::Response(Response {
            id,
            response_result: result,
        }))
    }

    fn respond_with(
        &self,
        id: RequestId,
        result: impl Serialize,
    ) -> Result<(), LanguageServerError> {
        let value =
            serde_json::to_value(result).map_err(LanguageServerError::MessageSerialization)?;
        self.respond(id, Ok(value))
    }

    fn respond_with_error(
        &self,
        id: RequestId,
        code: ErrorCode,
        message: String,
    ) -> Result<(), LanguageServerError> {
        self.respond(
            id,
            Err(ResponseError {
                code: code as i32,
                message,
                data: None,
            }),
        )
    }

    fn log(&self, kind: MessageType, message: String) -> Result<(), LanguageServerError> {
        self.notify(LogMessage::METHOD, LogMessageParams { typ: kind, message })
    }

    fn uri_of(&self, path: &Path) -> Option<Uri> {
        match self.open_documents.get(path) {
            Some(document) => Some(document.uri.clone()),
            None => file_uri_of_path(path),
        }
    }

    fn register_watched_files(&self) -> Result<(), LanguageServerError> {
        let options = DidChangeWatchedFilesRegistrationOptions {
            watchers: WATCHED_FILE_GLOBS
                .iter()
                .map(|glob| FileSystemWatcher {
                    glob_pattern: GlobPattern::String((*glob).to_owned()),
                    kind: None,
                })
                .collect(),
        };
        let registration = Registration {
            id: WATCHED_FILES_REGISTRATION_ID.to_owned(),
            method: DidChangeWatchedFiles::METHOD.to_owned(),
            register_options: Some(
                serde_json::to_value(options).map_err(LanguageServerError::MessageSerialization)?,
            ),
        };
        let params = serde_json::to_value(RegistrationParams {
            registrations: vec![registration],
        })
        .map_err(LanguageServerError::MessageSerialization)?;
        self.send(Message::Request(Request {
            id: RequestId::from(WATCHED_FILES_REGISTRATION_ID.to_owned()),
            method: RegisterCapability::METHOD.to_owned(),
            params,
        }))
    }

    fn analyze_and_publish(&mut self) -> Result<(), LanguageServerError> {
        let paths: Vec<PathBuf> = if self.workspace_roots.is_empty() {
            self.open_documents.keys().cloned().collect()
        } else {
            self.workspace_roots.clone()
        };
        let analysis = if paths.is_empty() {
            PublishedAnalysis::default()
        } else {
            let open_texts: BTreeMap<PathBuf, String> = self
                .open_documents
                .iter()
                .map(|(path, document)| (path.clone(), document.text.clone()))
                .collect();
            let overlay = OpenDocumentOverlay {
                base: self.environment.file_system,
                open_documents: &open_texts,
            };
            let environment = CheckEnvironment {
                file_system: &overlay,
                git: self.environment.git,
                platform_cache_directory: self.environment.platform_cache_directory.clone(),
                remote_files: self.environment.remote_files,
                plugins: self.environment.plugins,
            };
            match check_paths_with_configuration(&environment, &paths, self.settings) {
                Ok(projects) => published_analysis(&projects, &|path| self.uri_of(path)),
                Err(error) => {
                    return self.log(MessageType::ERROR, format!("the check failed: {error}"));
                }
            }
        };
        for unplaced in &analysis.unplaced {
            self.log(MessageType::WARNING, unplaced_log_message(unplaced))?;
        }
        let current: BTreeSet<&str> = analysis
            .files
            .iter()
            .map(|file| file.uri.as_str())
            .collect();
        for previous in &self.published.files {
            if !current.contains(previous.uri.as_str()) {
                self.notify(
                    PublishDiagnostics::METHOD,
                    PublishDiagnosticsParams {
                        uri: previous.uri.clone(),
                        diagnostics: Vec::new(),
                        version: None,
                    },
                )?;
            }
        }
        for file in &analysis.files {
            self.notify(
                PublishDiagnostics::METHOD,
                PublishDiagnosticsParams {
                    uri: file.uri.clone(),
                    diagnostics: file
                        .diagnostics
                        .iter()
                        .map(|published| published.diagnostic.clone())
                        .collect(),
                    version: self
                        .open_documents
                        .get(&file.path)
                        .map(|document| document.version),
                },
            )?;
        }
        self.published = analysis;
        Ok(())
    }

    fn document_path(&self, uri: &Uri) -> Result<Option<PathBuf>, LanguageServerError> {
        match path_of_file_uri(uri) {
            Ok(path) => Ok(Some(path)),
            Err(problem) => {
                self.log(
                    MessageType::INFO,
                    format!(
                        "{} is not checked because {}",
                        uri.as_str(),
                        uri_problem(&problem)
                    ),
                )?;
                Ok(None)
            }
        }
    }

    fn did_open(
        &mut self,
        parameters: DidOpenTextDocumentParams,
    ) -> Result<(), LanguageServerError> {
        let document = parameters.text_document;
        let Some(path) = self.document_path(&document.uri)? else {
            return Ok(());
        };
        self.open_documents.insert(
            path,
            OpenDocument {
                uri: document.uri,
                version: document.version,
                text: document.text,
            },
        );
        self.analyze_and_publish()
    }

    fn did_change(
        &mut self,
        parameters: DidChangeTextDocumentParams,
    ) -> Result<(), LanguageServerError> {
        let Some(path) = self.document_path(&parameters.text_document.uri)? else {
            return Ok(());
        };
        let Some(document) = self.open_documents.get(&path) else {
            return self.log(
                MessageType::ERROR,
                format!(
                    "{} changed without being opened first",
                    parameters.text_document.uri.as_str()
                ),
            );
        };
        let mut text = document.text.clone();
        for change in &parameters.content_changes {
            match applied_change(&text, change) {
                Ok(changed) => text = changed,
                Err(ContentChangeFailure::RangeOutsideTheDocument(range)) => {
                    return self.log(
                        MessageType::ERROR,
                        format!(
                            "a change of {} names range {}:{}-{}:{}, which lies outside the document; the server keeps the earlier text",
                            parameters.text_document.uri.as_str(),
                            range.start.line,
                            range.start.character,
                            range.end.line,
                            range.end.character
                        ),
                    );
                }
            }
        }
        let uri = document.uri.clone();
        self.open_documents.insert(
            path,
            OpenDocument {
                uri,
                version: parameters.text_document.version,
                text,
            },
        );
        self.analyze_and_publish()
    }

    fn did_close(
        &mut self,
        parameters: DidCloseTextDocumentParams,
    ) -> Result<(), LanguageServerError> {
        let Some(path) = self.document_path(&parameters.text_document.uri)? else {
            return Ok(());
        };
        self.open_documents.remove(&path);
        self.analyze_and_publish()
    }

    fn hover(&self, parameters: &HoverParams) -> Option<Hover> {
        let position = &parameters.text_document_position_params;
        let path = path_of_file_uri(&position.text_document.uri).ok()?;
        let file = self.published.files.iter().find(|file| file.path == path)?;
        let matching: Vec<&PublishedDiagnostic> = file
            .diagnostics
            .iter()
            .filter(|published| position_is_within(position.position, published.diagnostic.range))
            .collect();
        let first = matching.first()?;
        let sections: Vec<String> = matching
            .iter()
            .map(|published| hover_section(&self.rules, published))
            .collect();
        Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value: sections.join("\n\n---\n\n"),
            }),
            range: Some(first.diagnostic.range),
        })
    }

    fn code_actions(&self, parameters: &CodeActionParams) -> Vec<CodeActionOrCommand> {
        let Ok(path) = path_of_file_uri(&parameters.text_document.uri) else {
            return Vec::new();
        };
        let Some(file) = self.published.files.iter().find(|file| file.path == path) else {
            return Vec::new();
        };
        file.diagnostics
            .iter()
            .filter(|published| ranges_touch(published.diagnostic.range, parameters.range))
            .flat_map(|published| {
                published.fixes.iter().map(|fix| {
                    CodeActionOrCommand::CodeAction(CodeAction {
                        title: fix.title.clone(),
                        kind: Some(fix.kind.clone()),
                        diagnostics: Some(vec![published.diagnostic.clone()]),
                        edit: Some(WorkspaceEdit {
                            changes: Some(
                                fix.edits
                                    .iter()
                                    .map(|file| (file.uri.clone(), file.edits.clone()))
                                    .collect(),
                            ),
                            ..WorkspaceEdit::default()
                        }),
                        command: None,
                        is_preferred: Some(fix.preferred == FixPreference::PreferredSafeFix),
                        disabled: None,
                        data: None,
                    })
                })
            })
            .collect()
    }

    fn handle_request(&mut self, request: Request) -> Result<(), LanguageServerError> {
        if self.phase == ServerPhase::ShutdownRequested {
            return self.respond_with_error(
                request.id,
                ErrorCode::InvalidRequest,
                format!("{} arrived after the shutdown request", request.method),
            );
        }
        let invalid = |error: serde_json::Error| format!("the parameters are invalid: {error}");
        match request.method.as_str() {
            Shutdown::METHOD => {
                self.phase = ServerPhase::ShutdownRequested;
                self.respond(request.id, Ok(serde_json::Value::Null))
            }
            HoverRequest::METHOD => match parameters_of::<HoverParams>(request.params) {
                Ok(parameters) => self.respond_with(request.id, self.hover(&parameters)),
                Err(error) => {
                    self.respond_with_error(request.id, ErrorCode::InvalidParams, invalid(error))
                }
            },
            CodeActionRequest::METHOD => match parameters_of::<CodeActionParams>(request.params) {
                Ok(parameters) => self.respond_with(request.id, self.code_actions(&parameters)),
                Err(error) => {
                    self.respond_with_error(request.id, ErrorCode::InvalidParams, invalid(error))
                }
            },
            _ => self.respond_with_error(
                request.id,
                ErrorCode::MethodNotFound,
                format!("the server does not handle {}", request.method),
            ),
        }
    }

    fn handle_notification(
        &mut self,
        notification: Notification,
    ) -> Result<(), LanguageServerError> {
        let method = notification.method.clone();
        let outcome = match method.as_str() {
            DidOpenTextDocument::METHOD => {
                parameters_of(notification.params).map(|parameters| self.did_open(parameters))
            }
            DidChangeTextDocument::METHOD => {
                parameters_of(notification.params).map(|parameters| self.did_change(parameters))
            }
            DidCloseTextDocument::METHOD => {
                parameters_of(notification.params).map(|parameters| self.did_close(parameters))
            }
            DidChangeWatchedFiles::METHOD => {
                parameters_of::<DidChangeWatchedFilesParams>(notification.params)
                    .map(|_| self.analyze_and_publish())
            }
            _ => Ok(Ok(())),
        };
        match outcome {
            Ok(result) => result,
            Err(error) => self.log(
                MessageType::ERROR,
                format!("the parameters of {method} are invalid: {error}"),
            ),
        }
    }
}

pub fn serve(
    connection: &Connection,
    environment: &CheckEnvironment<'_>,
    settings: &CommandLineSettings,
) -> Result<ServerExit, LanguageServerError> {
    let (initialize_id, initialize_parameters) = connection
        .initialize_start()
        .map_err(LanguageServerError::Protocol)?;
    let parameters: InitializeParams = parameters_of(initialize_parameters)
        .map_err(LanguageServerError::InvalidInitializeParameters)?;
    let result = InitializeResult {
        capabilities: server_capabilities(),
        server_info: Some(ServerInfo {
            name: SERVER_NAME.to_owned(),
            version: Some(env!("CARGO_PKG_VERSION").to_owned()),
        }),
    };
    connection
        .initialize_finish(
            initialize_id,
            serde_json::to_value(result).map_err(LanguageServerError::MessageSerialization)?,
        )
        .map_err(LanguageServerError::Protocol)?;
    let mut server = LanguageServer {
        connection,
        environment,
        settings,
        workspace_roots: workspace_roots(&parameters),
        open_documents: BTreeMap::new(),
        published: PublishedAnalysis::default(),
        rules: builtin_rule_listings().map_err(LanguageServerError::RuleListing)?,
        phase: ServerPhase::Running,
    };
    if watched_file_registration(&parameters) == WatchedFileRegistration::ClientRegistersDynamically
    {
        server.register_watched_files()?;
    }
    for message in &connection.receiver {
        match message {
            Message::Request(request) => server.handle_request(request)?,
            Message::Notification(notification) if notification.method == Exit::METHOD => {
                return Ok(match server.phase {
                    ServerPhase::ShutdownRequested => ServerExit::ExitAfterShutdownRequest,
                    ServerPhase::Running => ServerExit::ExitWithoutShutdownRequest,
                });
            }
            Message::Notification(notification) => server.handle_notification(notification)?,
            Message::Response(_) => {}
        }
    }
    Err(LanguageServerError::ConnectionClosedBeforeExit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unplaced_findings_and_unchecked_uris_are_described() {
        let unplaced = |reason| UnplacedDiagnostic {
            rule: "job-id".to_owned(),
            message: "job id is invalid".to_owned(),
            reason,
        };
        assert_eq!(
            unplaced_log_message(&unplaced(UnplacedLocationReason::SourceIsMissing)),
            "a job-id finding has no place in the editor because its source is missing from the project: job id is invalid"
        );
        assert_eq!(
            unplaced_log_message(&unplaced(UnplacedLocationReason::PathHasNoFileUri(
                PathBuf::from("/a")
            ))),
            "a job-id finding has no place in the editor because /a has no file URI: job id is invalid"
        );
        assert_eq!(
            unplaced_log_message(&unplaced(
                UnplacedLocationReason::SpanIsNotOnCharacterBoundaries
            )),
            "a job-id finding has no place in the editor because its span does not start and end on character boundaries: job id is invalid"
        );
        assert_eq!(
            [
                FileUriProblem::NotAFileUri,
                FileUriProblem::NamesAnotherHost,
                FileUriProblem::InvalidPercentEncoding,
                FileUriProblem::PathIsNotUtf8,
                FileUriProblem::PathIsNotAbsolute,
            ]
            .map(|problem| uri_problem(&problem)),
            [
                "it is not a file URI",
                "it names a host other than this machine",
                "it holds an invalid percent encoding",
                "its path is not UTF-8",
                "its path is not absolute",
            ]
        );
    }
}
