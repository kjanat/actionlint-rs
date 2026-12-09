use indoc::{formatdoc, indoc};
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::iter;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use actionlint::source_text::{SourceId, SourceText};
use actionlint::{
    AnalysisCancellation, AnalysisCancellationRequester, CheckEnvironment, CheckError,
    CommandLineSettings, ConfigurationChoice, check_paths_with_configuration_until_cancelled,
};
use lsp_server::{
    Connection, ErrorCode, Message, Notification, ProtocolError, Request, RequestId, Response,
    ResponseError,
};
use lsp_types::notification::{
    DidChangeTextDocument, DidChangeWatchedFiles, DidCloseTextDocument, DidOpenTextDocument, Exit,
    LogMessage, Notification as _, PublishDiagnostics, ShowMessage,
};
use lsp_types::request::{
    CodeActionRequest, HoverRequest, PrepareRenameRequest, RegisterCapability, Rename,
    Request as _, Shutdown,
};
use lsp_types::{
    CodeAction, CodeActionKind, CodeActionOptions, CodeActionOrCommand, CodeActionParams,
    CodeActionProviderCapability, DidChangeTextDocumentParams, DidChangeWatchedFilesParams,
    DidChangeWatchedFilesRegistrationOptions, DidCloseTextDocumentParams,
    DidOpenTextDocumentParams, DocumentChanges, FileSystemWatcher, GlobPattern, Hover,
    HoverContents, HoverParams, HoverProviderCapability, InitializeParams, InitializeResult,
    LogMessageParams, MarkupContent, MarkupKind, MessageType, OneOf,
    OptionalVersionedTextDocumentIdentifier, Position, PositionEncodingKind, PrepareRenameResponse,
    PublishDiagnosticsParams, Range, Registration, RegistrationParams, RenameOptions, RenameParams,
    ServerCapabilities, ServerInfo, ShowMessageParams, TextDocumentContentChangeEvent,
    TextDocumentEdit, TextDocumentPositionParams, TextDocumentSyncCapability, TextDocumentSyncKind,
    TextDocumentSyncOptions, TextEdit, Uri, WorkDoneProgressOptions, WorkspaceEdit,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::environment_variable_rename::{
    EnvironmentVariableRename, RenameRefusal, environment_variable_rename, refusal_message,
};
use crate::file_uri::{FileUriProblem, file_uri_of_path, path_of_file_uri};
use crate::open_document_overlay::{OpenDocumentGitOverlay, OpenDocumentOverlay};
use crate::position_conversion::{byte_offset_at, byte_span_of, lsp_range};
use crate::published_diagnostics::{
    FileEdits, FixPreference, NEEDS_REVIEW_FIX_KIND, PublishedAnalysis, PublishedDiagnostic,
    PublishedFix, PublishedValidity, UnplacedDiagnostic, UnplacedLocationReason,
    published_analysis,
};
use crate::rule_explanation::{
    RuleListingError, RulesListing, builtin_rule_listings, rule_explanation,
};

pub const SERVER_NAME: &str = "actionlint";
pub const WATCHED_FILES_REGISTRATION_ID: &str = "actionlint-watched-files";
const MOST_ANALYSES_RUNNING_AT_ONCE: usize = 4;

/// The configuration file candidates follow the Go configuration documentation.
///
/// - [`docs/config.md`, lines 22 to 24][configuration-file-candidates]
///
/// [configuration-file-candidates]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/config.md#L22-L24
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
    AnalysisWorkerStopped,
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
            Self::AnalysisWorkerStopped => {
                formatter.write_str("the analysis worker stopped before the exit notification")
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkspaceEditForm {
    VersionedDocumentChanges,
    UnversionedChanges,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct AnalysisGeneration(u64);

impl AnalysisGeneration {
    fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

#[derive(Clone)]
struct OpenDocument {
    uri: Uri,
    version: i32,
    text: String,
}

struct AnalysisSnapshot {
    generation: AnalysisGeneration,
    paths: Vec<PathBuf>,
    open_documents: BTreeMap<PathBuf, OpenDocument>,
    cancellation: AnalysisCancellation,
}

struct CompletedAnalysis {
    generation: AnalysisGeneration,
    outcome: Result<PublishedAnalysis, CheckError>,
}

enum ServerEvent {
    ClientMessage(Message),
    ClientConnectionClosed,
    AnalysisCompleted(CompletedAnalysis),
    AnalysisWorkerStopped,
}

struct AnalysisThreadPanicNotice {
    events: Sender<ServerEvent>,
}

impl Drop for AnalysisThreadPanicNotice {
    fn drop(&mut self) {
        if thread::panicking() {
            self.events.send(ServerEvent::AnalysisWorkerStopped).ok();
        }
    }
}

#[derive(Default)]
struct RunningAnalyses {
    running: usize,
    waiting: Option<AnalysisSnapshot>,
}

impl RunningAnalyses {
    fn admit(&mut self, snapshot: AnalysisSnapshot) -> Option<AnalysisSnapshot> {
        if self.running < MOST_ANALYSES_RUNNING_AT_ONCE {
            self.running += 1;
            Some(snapshot)
        } else {
            self.waiting = Some(snapshot);
            None
        }
    }

    fn finish_one(&mut self) -> Option<AnalysisSnapshot> {
        self.running = self.running.saturating_sub(1);
        let waiting = self.waiting.take()?;
        self.running += 1;
        Some(waiting)
    }
}

struct LanguageServer<'server> {
    connection: &'server Connection,
    start_analysis: Box<dyn Fn(AnalysisSnapshot) + 'server>,
    running_analyses: RunningAnalyses,
    workspace_roots: Vec<PathBuf>,
    workspace_edit_form: WorkspaceEditForm,
    open_documents: BTreeMap<PathBuf, OpenDocument>,
    scheduled_generation: AnalysisGeneration,
    scheduled_analysis_cancellation: AnalysisCancellationRequester,
    published: PublishedAnalysis,
    configuration_file: Option<PathBuf>,
    rules: RulesListing,
    phase: ServerPhase,
    shown_check_failure: Option<String>,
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
        rename_provider: Some(OneOf::Right(RenameOptions {
            prepare_provider: Some(true),
            work_done_progress_options: WorkDoneProgressOptions::default(),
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

fn workspace_edit_form(parameters: &InitializeParams) -> WorkspaceEditForm {
    let document_changes = parameters
        .capabilities
        .workspace
        .as_ref()
        .and_then(|workspace| workspace.workspace_edit.as_ref())
        .and_then(|workspace_edit| workspace_edit.document_changes);
    if document_changes == Some(true) {
        WorkspaceEditForm::VersionedDocumentChanges
    } else {
        WorkspaceEditForm::UnversionedChanges
    }
}

fn uri_of(open_documents: &BTreeMap<PathBuf, OpenDocument>, path: &Path) -> Option<Uri> {
    match open_documents.get(path) {
        Some(document) => Some(document.uri.clone()),
        None => file_uri_of_path(path),
    }
}

fn text_edits_of(file: &FileEdits) -> Vec<TextEdit> {
    file.edits
        .iter()
        .map(|tracked| tracked.edit.clone())
        .collect()
}

fn configuration_file_of(settings: &CommandLineSettings) -> Option<PathBuf> {
    match &settings.configuration {
        ConfigurationChoice::UseFile(path) => Some(
            std::env::current_dir().map_or_else(|_| path.clone(), |directory| directory.join(path)),
        ),
        ConfigurationChoice::DiscoverInProjectRoot | ConfigurationChoice::NoConfiguration => None,
    }
}

fn analyze_snapshot(
    environment: &CheckEnvironment<'_>,
    settings: &CommandLineSettings,
    snapshot: &AnalysisSnapshot,
) -> CompletedAnalysis {
    let outcome = if snapshot.paths.is_empty() {
        Ok(PublishedAnalysis::default())
    } else {
        let open_texts: BTreeMap<PathBuf, String> = snapshot
            .open_documents
            .iter()
            .map(|(path, document)| (path.clone(), document.text.clone()))
            .collect();
        let file_system = OpenDocumentOverlay {
            base: environment.file_system,
            open_documents: &open_texts,
        };
        let git = OpenDocumentGitOverlay {
            base: environment.git,
            open_documents: &open_texts,
        };
        let environment = CheckEnvironment {
            file_system: &file_system,
            git: &git,
            platform_cache_directory: environment.platform_cache_directory.clone(),
            remote_files: environment.remote_files,
            plugins: environment.plugins.clone(),
            repository_file_scope: environment.repository_file_scope,
        };
        check_paths_with_configuration_until_cancelled(
            &environment,
            &snapshot.paths,
            settings,
            &snapshot.cancellation,
        )
        .map(|projects| {
            published_analysis(&projects, &|path| uri_of(&snapshot.open_documents, path))
        })
    };
    CompletedAnalysis {
        generation: snapshot.generation,
        outcome,
    }
}

fn forward_client_messages(connection: &Connection, events: Sender<ServerEvent>) {
    let messages = connection.receiver.clone();
    thread::spawn(move || {
        messages
            .into_iter()
            .map(ServerEvent::ClientMessage)
            .chain(iter::once(ServerEvent::ClientConnectionClosed))
            .try_for_each(|event| events.send(event))
            .ok();
    });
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
    let mut section = formatdoc!(
        r#"
            **{}** `{}`

            {}"#,
        published.rule,
        published.code,
        published.diagnostic.message
    );
    if let Some(explanation) = rule_explanation(rules, &published.rule) {
        section.push_str(indoc! {r#"


            ```text
        "#});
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

fn check_failure_message(error: &CheckError) -> String {
    match error.help() {
        Some(help) => formatdoc! {r#"
            the check failed: {error}

            help: {help}"#},
        None => format!("the check failed: {error}"),
    }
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

    fn schedule_analysis(&mut self) {
        self.scheduled_generation = self.scheduled_generation.next();
        std::mem::replace(
            &mut self.scheduled_analysis_cancellation,
            AnalysisCancellationRequester::new(),
        )
        .request_cancellation();
        let paths: Vec<PathBuf> = if self.workspace_roots.is_empty() {
            self.open_documents.keys().cloned().collect()
        } else {
            self.workspace_roots.clone()
        };
        let snapshot = AnalysisSnapshot {
            generation: self.scheduled_generation,
            paths,
            open_documents: self.open_documents.clone(),
            cancellation: self.scheduled_analysis_cancellation.cancellation(),
        };
        if let Some(admitted) = self.running_analyses.admit(snapshot) {
            (self.start_analysis)(admitted);
        }
    }

    fn analysis_completed(
        &mut self,
        completed: CompletedAnalysis,
    ) -> Result<(), LanguageServerError> {
        if let Some(waiting) = self.running_analyses.finish_one() {
            (self.start_analysis)(waiting);
        }
        self.publish_completed_analysis(completed)
    }

    fn publish_completed_analysis(
        &mut self,
        completed: CompletedAnalysis,
    ) -> Result<(), LanguageServerError> {
        if matches!(completed.outcome, Err(CheckError::Cancelled(_)))
            || completed.generation != self.scheduled_generation
            || self.phase == ServerPhase::ShutdownRequested
        {
            return Ok(());
        }
        let analysis = match completed.outcome {
            Ok(analysis) => analysis,
            Err(error) => return self.report_check_failure(&error),
        };
        self.shown_check_failure = None;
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

    fn report_check_failure(&mut self, error: &CheckError) -> Result<(), LanguageServerError> {
        self.log(MessageType::ERROR, format!("the check failed: {error}"))?;
        let message = check_failure_message(error);
        if self.shown_check_failure.as_deref() == Some(message.as_str()) {
            return Ok(());
        }
        self.notify(
            ShowMessage::METHOD,
            ShowMessageParams {
                typ: MessageType::ERROR,
                message: message.clone(),
            },
        )?;
        self.shown_check_failure = Some(message);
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
        self.published
            .withhold_findings_that_read(&path, self.configuration_file.as_deref());
        self.published
            .verify_against_opened_text(&path, &document.text);
        self.open_documents.insert(
            path,
            OpenDocument {
                uri: document.uri,
                version: document.version,
                text: document.text,
            },
        );
        self.schedule_analysis();
        Ok(())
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
        let mut texts = vec![document.text.clone()];
        for change in &parameters.content_changes {
            let latest = texts.last().map_or("", String::as_str);
            match applied_change(latest, change) {
                Ok(changed) => texts.push(changed),
                Err(ContentChangeFailure::RangeOutsideTheDocument(range)) => {
                    return self.log(
                        MessageType::ERROR,
                        format!(
                            "a change of {} names range {}:{}-{}:{}, which lies outside the document, so the server keeps the earlier text",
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
        self.published.follow_text_changes(&path, &texts);
        self.published
            .withhold_findings_that_read(&path, self.configuration_file.as_deref());
        self.open_documents.insert(
            path,
            OpenDocument {
                uri,
                version: parameters.text_document.version,
                text: texts.pop().unwrap_or_default(),
            },
        );
        self.schedule_analysis();
        Ok(())
    }

    fn did_close(
        &mut self,
        parameters: DidCloseTextDocumentParams,
    ) -> Result<(), LanguageServerError> {
        let Some(path) = self.document_path(&parameters.text_document.uri)? else {
            return Ok(());
        };
        self.open_documents.remove(&path);
        self.withhold_findings_after_a_change_outside_the_editor(&path);
        self.schedule_analysis();
        Ok(())
    }

    fn withhold_findings_after_a_change_outside_the_editor(&mut self, path: &Path) {
        self.published.withhold_findings_in(path);
        self.published
            .withhold_findings_that_read(path, self.configuration_file.as_deref());
    }

    fn did_change_watched_files(&mut self, parameters: &DidChangeWatchedFilesParams) {
        for change in &parameters.changes {
            if let Ok(path) = path_of_file_uri(&change.uri)
                && !self.open_documents.contains_key(&path)
            {
                self.withhold_findings_after_a_change_outside_the_editor(&path);
            }
        }
        self.schedule_analysis();
    }

    fn hover(&self, parameters: &HoverParams) -> Option<Hover> {
        let position = &parameters.text_document_position_params;
        let path = path_of_file_uri(&position.text_document.uri).ok()?;
        let file = self.published.files.iter().find(|file| file.path == path)?;
        let matching: Vec<&PublishedDiagnostic> = file
            .diagnostics
            .iter()
            .filter(|published| {
                published.validity == PublishedValidity::MatchesTheCurrentText
                    && position_is_within(position.position, published.diagnostic.range)
            })
            .collect();
        let first = matching.first()?;
        let sections: Vec<String> = matching
            .iter()
            .map(|published| hover_section(&self.rules, published))
            .collect();
        Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value: sections.join(indoc! {r#"


                    ---

                "#}),
            }),
            range: Some(first.diagnostic.range),
        })
    }

    fn workspace_edit(&self, fix: &PublishedFix) -> WorkspaceEdit {
        match self.workspace_edit_form {
            WorkspaceEditForm::UnversionedChanges => WorkspaceEdit {
                changes: Some(
                    fix.edits
                        .iter()
                        .map(|file| (file.uri.clone(), text_edits_of(file)))
                        .collect(),
                ),
                ..WorkspaceEdit::default()
            },
            WorkspaceEditForm::VersionedDocumentChanges => WorkspaceEdit {
                document_changes: Some(DocumentChanges::Edits(
                    fix.edits
                        .iter()
                        .map(|file| TextDocumentEdit {
                            text_document: OptionalVersionedTextDocumentIdentifier {
                                uri: file.uri.clone(),
                                version: self
                                    .open_documents
                                    .get(&file.path)
                                    .map(|document| document.version),
                            },
                            edits: text_edits_of(file).into_iter().map(OneOf::Left).collect(),
                        })
                        .collect(),
                )),
                ..WorkspaceEdit::default()
            },
        }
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
            .filter(|published| {
                published.validity == PublishedValidity::MatchesTheCurrentText
                    && ranges_touch(published.diagnostic.range, parameters.range)
            })
            .flat_map(|published| {
                published
                    .fixes
                    .iter()
                    .filter(|fix| fix.validity == PublishedValidity::MatchesTheCurrentText)
                    .map(|fix| {
                        CodeActionOrCommand::CodeAction(CodeAction {
                            title: fix.title.clone(),
                            kind: Some(fix.kind.clone()),
                            diagnostics: Some(vec![published.diagnostic.clone()]),
                            edit: Some(self.workspace_edit(fix)),
                            command: None,
                            is_preferred: Some(fix.preferred == FixPreference::PreferredSafeFix),
                            disabled: None,
                            data: None,
                        })
                    })
            })
            .collect()
    }

    fn environment_variable_rename_at(
        &self,
        position: &TextDocumentPositionParams,
        new_name: Option<&str>,
    ) -> Result<Option<(SourceText, &OpenDocument, EnvironmentVariableRename)>, RenameRefusal> {
        let Some((path, document)) = path_of_file_uri(&position.text_document.uri)
            .ok()
            .and_then(|path| self.open_documents.get_key_value(&path))
        else {
            return Ok(None);
        };
        let Some((source, cursor)) = SourceText::new(SourceId::new(0), "", document.text.as_str())
            .ok()
            .and_then(|source| {
                let cursor = byte_offset_at(&source, position.position)?;
                Some((source, cursor))
            })
        else {
            return Ok(None);
        };
        let rename = environment_variable_rename(path, &document.text, cursor, new_name)?;
        Ok(rename.map(|rename| (source, document, rename)))
    }

    fn prepare_rename(
        &self,
        position: &TextDocumentPositionParams,
    ) -> Result<Option<PrepareRenameResponse>, RenameRefusal> {
        let found = self.environment_variable_rename_at(position, None)?;
        Ok(found.and_then(|(source, _, rename)| {
            Some(PrepareRenameResponse::RangeWithPlaceholder {
                range: lsp_range(&source, rename.span_at_cursor)?,
                placeholder: rename.variable,
            })
        }))
    }

    fn rename(&self, parameters: &RenameParams) -> Result<Option<WorkspaceEdit>, RenameRefusal> {
        let found = self.environment_variable_rename_at(
            &parameters.text_document_position,
            Some(&parameters.new_name),
        )?;
        let Some((source, document, rename)) = found else {
            return Ok(None);
        };
        let edits: Vec<TextEdit> = rename
            .edits
            .iter()
            .filter_map(|span| {
                Some(TextEdit {
                    range: lsp_range(&source, *span)?,
                    new_text: parameters.new_name.clone(),
                })
            })
            .collect();
        let uri = document.uri.clone();
        Ok(Some(match self.workspace_edit_form {
            WorkspaceEditForm::UnversionedChanges => WorkspaceEdit {
                changes: Some([(uri, edits)].into_iter().collect()),
                ..WorkspaceEdit::default()
            },
            WorkspaceEditForm::VersionedDocumentChanges => WorkspaceEdit {
                document_changes: Some(DocumentChanges::Edits(vec![TextDocumentEdit {
                    text_document: OptionalVersionedTextDocumentIdentifier {
                        uri,
                        version: Some(document.version),
                    },
                    edits: edits.into_iter().map(OneOf::Left).collect(),
                }])),
                ..WorkspaceEdit::default()
            },
        }))
    }

    fn respond_with_rename_outcome(
        &self,
        id: RequestId,
        outcome: Result<impl Serialize, RenameRefusal>,
    ) -> Result<(), LanguageServerError> {
        match outcome {
            Ok(result) => self.respond_with(id, result),
            Err(refusal) => {
                self.respond_with_error(id, ErrorCode::RequestFailed, refusal_message(&refusal))
            }
        }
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
                self.scheduled_analysis_cancellation.request_cancellation();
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
            PrepareRenameRequest::METHOD => {
                match parameters_of::<TextDocumentPositionParams>(request.params) {
                    Ok(parameters) => self
                        .respond_with_rename_outcome(request.id, self.prepare_rename(&parameters)),
                    Err(error) => self.respond_with_error(
                        request.id,
                        ErrorCode::InvalidParams,
                        invalid(error),
                    ),
                }
            }
            Rename::METHOD => match parameters_of::<RenameParams>(request.params) {
                Ok(parameters) => {
                    self.respond_with_rename_outcome(request.id, self.rename(&parameters))
                }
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
            DidChangeWatchedFiles::METHOD => parameters_of::<DidChangeWatchedFilesParams>(
                notification.params,
            )
            .map(|parameters| {
                self.did_change_watched_files(&parameters);
                Ok(())
            }),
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

    fn serve_events(
        mut self,
        events: Receiver<ServerEvent>,
    ) -> Result<ServerExit, LanguageServerError> {
        for event in events {
            match event {
                ServerEvent::ClientMessage(Message::Request(request)) => {
                    self.handle_request(request)?;
                }
                ServerEvent::ClientMessage(Message::Notification(notification))
                    if notification.method == Exit::METHOD =>
                {
                    return Ok(match self.phase {
                        ServerPhase::ShutdownRequested => ServerExit::ExitAfterShutdownRequest,
                        ServerPhase::Running => ServerExit::ExitWithoutShutdownRequest,
                    });
                }
                ServerEvent::ClientMessage(Message::Notification(notification)) => {
                    self.handle_notification(notification)?;
                }
                ServerEvent::ClientMessage(Message::Response(_)) => {}
                ServerEvent::AnalysisCompleted(completed) => {
                    self.analysis_completed(completed)?;
                }
                ServerEvent::AnalysisWorkerStopped => {
                    return Err(LanguageServerError::AnalysisWorkerStopped);
                }
                ServerEvent::ClientConnectionClosed => break,
            }
        }
        Err(LanguageServerError::ConnectionClosedBeforeExit)
    }
}

pub trait LanguageServerHost: Send + Sync + 'static {
    fn check_environment(&self) -> CheckEnvironment<'_>;
}

fn start_analysis_thread<Host: LanguageServerHost>(
    host: Arc<Host>,
    settings: CommandLineSettings,
    snapshot: AnalysisSnapshot,
    events: Sender<ServerEvent>,
) {
    thread::spawn(move || {
        let _panic_notice = AnalysisThreadPanicNotice {
            events: events.clone(),
        };
        let completed = analyze_snapshot(&host.check_environment(), &settings, &snapshot);
        events.send(ServerEvent::AnalysisCompleted(completed)).ok();
    });
}

pub fn serve(
    connection: &Connection,
    host: impl LanguageServerHost,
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
    let (events, received_events) = mpsc::channel();
    let host = Arc::new(host);
    let analysis_settings = settings.clone();
    let analysis_events = events.clone();
    let server = LanguageServer {
        connection,
        start_analysis: Box::new(move |snapshot| {
            start_analysis_thread(
                Arc::clone(&host),
                analysis_settings.clone(),
                snapshot,
                analysis_events.clone(),
            );
        }),
        running_analyses: RunningAnalyses::default(),
        workspace_roots: workspace_roots(&parameters),
        workspace_edit_form: workspace_edit_form(&parameters),
        open_documents: BTreeMap::new(),
        scheduled_generation: AnalysisGeneration::default(),
        scheduled_analysis_cancellation: AnalysisCancellationRequester::new(),
        published: PublishedAnalysis::default(),
        configuration_file: configuration_file_of(settings),
        rules: builtin_rule_listings().map_err(LanguageServerError::RuleListing)?,
        phase: ServerPhase::Running,
        shown_check_failure: None,
    };
    if watched_file_registration(&parameters) == WatchedFileRegistration::ClientRegistersDynamically
    {
        server.register_watched_files()?;
    }
    forward_client_messages(connection, events);
    server.serve_events(received_events)
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;
    use crate::published_diagnostics::PublishedFile;
    use actionlint::AnalysisCancelled;
    use std::collections::BTreeSet;

    fn server_without_worker(
        connection: &Connection,
        analysis_requests: Sender<AnalysisSnapshot>,
    ) -> LanguageServer<'_> {
        LanguageServer {
            connection,
            start_analysis: Box::new(move |snapshot| {
                analysis_requests.send(snapshot).ok();
            }),
            running_analyses: RunningAnalyses::default(),
            workspace_roots: Vec::new(),
            workspace_edit_form: WorkspaceEditForm::UnversionedChanges,
            open_documents: BTreeMap::new(),
            scheduled_generation: AnalysisGeneration::default(),
            scheduled_analysis_cancellation: AnalysisCancellationRequester::new(),
            published: PublishedAnalysis::default(),
            configuration_file: None,
            rules: builtin_rule_listings().unwrap(),
            phase: ServerPhase::Running,
            shown_check_failure: None,
        }
    }

    fn shutdown_request() -> Request {
        Request {
            id: RequestId::from(1),
            method: Shutdown::METHOD.to_owned(),
            params: serde_json::Value::Null,
        }
    }

    #[test]
    fn a_newer_generation_and_the_shutdown_request_cancel_the_scheduled_analysis() {
        let (server_connection, _client_connection) = Connection::memory();
        let (analysis_requests, snapshots) = mpsc::channel();
        let mut server = server_without_worker(&server_connection, analysis_requests);
        server.schedule_analysis();
        server.schedule_analysis();
        let superseded = snapshots.try_recv().unwrap();
        let newest = snapshots.try_recv().unwrap();
        assert!(superseded.cancellation.is_requested());
        assert!(!newest.cancellation.is_requested());
        server.handle_request(shutdown_request()).unwrap();
        assert!(newest.cancellation.is_requested());
    }

    #[test]
    fn a_change_beyond_the_running_limit_starts_when_a_running_analysis_completes() {
        let (server_connection, _client_connection) = Connection::memory();
        let (analysis_requests, snapshots) = mpsc::channel();
        let mut server = server_without_worker(&server_connection, analysis_requests);
        for _ in 0..MOST_ANALYSES_RUNNING_AT_ONCE + 2 {
            server.schedule_analysis();
        }
        assert_eq!(snapshots.try_iter().count(), MOST_ANALYSES_RUNNING_AT_ONCE);
        let completed = || CompletedAnalysis {
            generation: AnalysisGeneration(1),
            outcome: Err(CheckError::Cancelled(AnalysisCancelled)),
        };
        server.analysis_completed(completed()).unwrap();
        let newest = snapshots.try_recv().unwrap();
        assert_eq!(newest.generation, server.scheduled_generation);
        assert!(!newest.cancellation.is_requested());
        assert!(snapshots.try_recv().is_err());
        server.analysis_completed(completed()).unwrap();
        assert!(snapshots.try_recv().is_err());
        server.schedule_analysis();
        assert!(snapshots.try_recv().is_ok());
    }

    #[test]
    fn a_cancelled_analysis_of_the_scheduled_generation_publishes_nothing() {
        let (server_connection, client_connection) = Connection::memory();
        let (analysis_requests, _snapshots) = mpsc::channel();
        let mut server = server_without_worker(&server_connection, analysis_requests);
        server
            .publish_completed_analysis(CompletedAnalysis {
                generation: AnalysisGeneration::default(),
                outcome: Err(CheckError::Cancelled(AnalysisCancelled)),
            })
            .unwrap();
        assert!(client_connection.receiver.try_recv().is_err());
    }

    fn notification(method: &str, params: serde_json::Value) -> Notification {
        Notification {
            method: method.to_owned(),
            params,
        }
    }

    fn opened(uri: &str, text: &str) -> Notification {
        notification(
            DidOpenTextDocument::METHOD,
            serde_json::json!({ "textDocument": { "uri": uri, "languageId": "yaml", "version": 1, "text": text } }),
        )
    }

    fn offered_fix_titles(
        server: &mut LanguageServer<'_>,
        client_connection: &Connection,
    ) -> Vec<serde_json::Value> {
        let request = Request {
            id: RequestId::from(7),
            method: CodeActionRequest::METHOD.to_owned(),
            params: serde_json::json!({
                "textDocument": { "uri": "file:///repository/a.yml" },
                "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 9, "character": 0 } },
                "context": { "diagnostics": [] }
            }),
        };
        server.handle_request(request).unwrap();
        let Ok(Message::Response(Response {
            response_result: Ok(serde_json::Value::Array(actions)),
            ..
        })) = client_connection.receiver.try_recv()
        else {
            panic!("the server answers a code action request with a list");
        };
        actions
            .into_iter()
            .map(|action| action["title"].clone())
            .collect()
    }

    fn tracked_edit(path: &str, line: u32, replaced_text: &str) -> FileEdits {
        let range = Range {
            start: Position { line, character: 0 },
            end: Position {
                line,
                character: u32::try_from(replaced_text.len()).unwrap(),
            },
        };
        FileEdits {
            path: PathBuf::from(path),
            uri: Uri::from_str(&format!("file://{path}")).unwrap(),
            edits: vec![crate::published_diagnostics::TrackedTextEdit {
                edit: TextEdit {
                    range,
                    new_text: "renamed".to_owned(),
                },
                replaced_text: replaced_text.to_owned(),
            }],
        }
    }

    #[test]
    fn an_edit_of_a_second_file_a_fix_modifies_withholds_that_fix() {
        let (server_connection, client_connection) = Connection::memory();
        let (analysis_requests, _snapshots) = mpsc::channel();
        let mut server = server_without_worker(&server_connection, analysis_requests);
        for (uri, text) in [
            ("file:///repository/a.yml", "name: a\n"),
            ("file:///repository/b.yml", "name: b\n"),
            ("file:///repository/c.yml", "name: c\n"),
        ] {
            server.handle_notification(opened(uri, text)).unwrap();
        }
        server.published = PublishedAnalysis {
            files: vec![PublishedFile {
                path: PathBuf::from("/repository/a.yml"),
                uri: Uri::from_str("file:///repository/a.yml").unwrap(),
                diagnostics: vec![PublishedDiagnostic {
                    rule: "rule".to_owned(),
                    code: "code".to_owned(),
                    diagnostic: lsp_types::Diagnostic {
                        range: tracked_edit("/repository/a.yml", 0, "name: a").edits[0]
                            .edit
                            .range,
                        message: "rename both".to_owned(),
                        ..lsp_types::Diagnostic::default()
                    },
                    fixes: vec![PublishedFix {
                        title: "Rename both".to_owned(),
                        kind: CodeActionKind::QUICKFIX,
                        preferred: FixPreference::PreferredSafeFix,
                        edits: vec![
                            tracked_edit("/repository/a.yml", 0, "name: a"),
                            tracked_edit("/repository/b.yml", 0, "name: b"),
                        ],
                        validity: PublishedValidity::MatchesTheCurrentText,
                    }],
                    origin_text: "name: a".to_owned(),
                    syntax_context:
                        crate::finding_syntax_context::FindingSyntaxContext::OriginIsNotAWorkflowOrActionManifest,
                    depends_on: BTreeSet::new(),
                    validity: PublishedValidity::MatchesTheCurrentText,
                }],
            }],
            unplaced: Vec::new(),
        };
        let rename_both = vec![serde_json::json!("Rename both")];
        let changed = |uri: &str| {
            notification(
                DidChangeTextDocument::METHOD,
                serde_json::json!({
                    "textDocument": { "uri": uri, "version": 2 },
                    "contentChanges": [{ "text": "name: changed\n" }]
                }),
            )
        };
        let changed_on_disk = |uri: &str| {
            notification(
                DidChangeWatchedFiles::METHOD,
                serde_json::json!({ "changes": [{ "uri": uri, "type": 2 }] }),
            )
        };
        server
            .handle_notification(changed("file:///repository/c.yml"))
            .unwrap();
        server
            .handle_notification(changed_on_disk("file:///repository/b.yml"))
            .unwrap();
        assert_eq!(
            offered_fix_titles(&mut server, &client_connection),
            rename_both
        );
        server
            .handle_notification(changed("file:///repository/b.yml"))
            .unwrap();
        assert!(offered_fix_titles(&mut server, &client_connection).is_empty());
    }

    #[test]
    fn an_explicit_configuration_file_is_watched_by_its_absolute_path() {
        let settings = |configuration| CommandLineSettings {
            configuration,
            ..CommandLineSettings::default()
        };
        assert_eq!(
            configuration_file_of(&settings(ConfigurationChoice::UseFile(PathBuf::from(
                "lint.yaml"
            )))),
            std::env::current_dir()
                .ok()
                .map(|directory| directory.join("lint.yaml"))
        );
        assert_eq!(
            configuration_file_of(&settings(ConfigurationChoice::NoConfiguration)),
            None
        );
    }

    #[test]
    fn a_failed_check_shows_its_message_with_help_once_until_a_check_succeeds() {
        let (server_connection, client_connection) = Connection::memory();
        let (analysis_requests, _snapshots) = mpsc::channel();
        let mut server = server_without_worker(&server_connection, analysis_requests);
        let mut complete = |outcome| {
            server
                .publish_completed_analysis(CompletedAnalysis {
                    generation: AnalysisGeneration::default(),
                    outcome,
                })
                .unwrap();
        };
        complete(Err(CheckError::NoCacheDirectory));
        complete(Err(CheckError::NoCacheDirectory));
        complete(Ok(PublishedAnalysis::default()));
        complete(Err(CheckError::NoCacheDirectory));
        let methods: Vec<String> = client_connection
            .receiver
            .try_iter()
            .map(|message| match message {
                Message::Notification(notification) => {
                    format!("{} {}", notification.method, notification.params["message"])
                }
                Message::Request(request) => request.method,
                Message::Response(response) => format!("response {:?}", response.id),
            })
            .collect();
        let log = format!(
            "window/logMessage {}",
            serde_json::json!(format!(
                "the check failed: {}",
                CheckError::NoCacheDirectory
            ))
        );
        let shown = format!(
            "window/showMessage {}",
            serde_json::json!(formatdoc! {r#"
                the check failed: {}

                help: pass --cache-directory or set network.cache-directory"#,
                CheckError::NoCacheDirectory
            })
        );
        assert_eq!(
            methods,
            [&log, &shown, &log, &log, &shown].map(String::clone)
        );
    }

    #[test]
    fn analyses_that_complete_after_the_shutdown_request_are_dropped() {
        let (server_connection, client_connection) = Connection::memory();
        let (analysis_requests, _snapshots) = mpsc::channel();
        let mut server = server_without_worker(&server_connection, analysis_requests);
        server.handle_request(shutdown_request()).unwrap();
        let published = PublishedAnalysis {
            files: vec![PublishedFile {
                path: PathBuf::from("/repository/.github/workflows/ci.yml"),
                uri: Uri::from_str("file:///repository/.github/workflows/ci.yml").unwrap(),
                diagnostics: Vec::new(),
            }],
            unplaced: Vec::new(),
        };
        server
            .publish_completed_analysis(CompletedAnalysis {
                generation: AnalysisGeneration::default(),
                outcome: Ok(published),
            })
            .unwrap();
        server
            .publish_completed_analysis(CompletedAnalysis {
                generation: AnalysisGeneration::default(),
                outcome: Err(CheckError::NoCacheDirectory),
            })
            .unwrap();
        assert!(matches!(
            client_connection.receiver.try_recv(),
            Ok(Message::Response(Response { id, response_result: Ok(serde_json::Value::Null) }))
                if id == RequestId::from(1)
        ));
        assert!(client_connection.receiver.try_recv().is_err());
    }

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
