use std::error::Error;
use std::fmt;
use std::iter;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use actionlint::{CheckEnvironment, CommandLineSettings, ConfigurationChoice};
use lsp_server::{Connection, Message, ProtocolError};

use crate::json_rpc_message::JsonRpcMessage;
use crate::language_server_session::{
    ClientMessageOutcome, LanguageServerSession, LanguageServerSessionError, ServerExit,
};
use crate::remote_document_files::{RemoteDocumentFiles, WithoutRemoteDocumentFiles};
use crate::remote_document_files_in_directory::RemoteDocumentFilesInDirectory;
use crate::rule_explanation::RuleListingError;
use crate::snapshot_analysis::{AnalysisSnapshot, CompletedAnalysis, analyze_snapshot};

const MOST_ANALYSES_RUNNING_AT_ONCE: usize = 4;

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

impl From<LanguageServerSessionError> for LanguageServerError {
    fn from(error: LanguageServerSessionError) -> Self {
        match error {
            LanguageServerSessionError::InvalidInitializeParameters(error) => {
                Self::InvalidInitializeParameters(error)
            }
            LanguageServerSessionError::MessageSerialization(error) => {
                Self::MessageSerialization(error)
            }
            LanguageServerSessionError::RuleListing(error) => Self::RuleListing(error),
        }
    }
}

enum ServerEvent {
    ClientMessage(Message),
    ClientConnectionClosed,
    AnalysisCompleted(Box<CompletedAnalysis>),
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

fn configuration_file_of(settings: &CommandLineSettings) -> Option<PathBuf> {
    match &settings.configuration {
        ConfigurationChoice::UseFile(path) => Some(
            std::env::current_dir().map_or_else(|_| path.clone(), |directory| directory.join(path)),
        ),
        ConfigurationChoice::DiscoverInProjectRoot | ConfigurationChoice::NoConfiguration => None,
    }
}

fn session_message_of(message: Message) -> Result<JsonRpcMessage, LanguageServerError> {
    serde_json::to_value(message)
        .and_then(serde_json::from_value)
        .map_err(LanguageServerError::MessageSerialization)
}

fn connection_message_of(message: &JsonRpcMessage) -> Result<Message, LanguageServerError> {
    serde_json::to_value(message)
        .and_then(serde_json::from_value)
        .map_err(LanguageServerError::MessageSerialization)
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

struct LanguageServer<'server> {
    connection: &'server Connection,
    session: LanguageServerSession,
    start_analysis: Box<dyn Fn(AnalysisSnapshot) + 'server>,
    running_analyses: RunningAnalyses,
}

impl LanguageServer<'_> {
    fn send_outgoing_messages(&mut self) -> Result<(), LanguageServerError> {
        for message in self.session.take_outgoing_messages() {
            self.connection
                .sender
                .send(connection_message_of(&message)?)
                .map_err(|_| LanguageServerError::ConnectionClosedBeforeExit)?;
        }
        Ok(())
    }

    fn start_scheduled_analyses(&mut self) {
        for snapshot in self.session.take_analyses_to_start() {
            if let Some(admitted) = self.running_analyses.admit(snapshot) {
                (self.start_analysis)(admitted);
            }
        }
    }

    fn client_message(
        &mut self,
        message: Message,
    ) -> Result<ClientMessageOutcome, LanguageServerError> {
        let outcome = self
            .session
            .handle_client_message(session_message_of(message)?)?;
        self.send_outgoing_messages()?;
        self.start_scheduled_analyses();
        Ok(outcome)
    }

    fn analysis_completed(
        &mut self,
        completed: CompletedAnalysis,
    ) -> Result<(), LanguageServerError> {
        if let Some(waiting) = self.running_analyses.finish_one() {
            (self.start_analysis)(waiting);
        }
        self.session.complete_analysis(completed)?;
        self.send_outgoing_messages()
    }

    fn serve_events(
        mut self,
        events: Receiver<ServerEvent>,
    ) -> Result<ServerExit, LanguageServerError> {
        for event in events {
            match event {
                ServerEvent::ClientMessage(message) => {
                    if let ClientMessageOutcome::Exit(exit) = self.client_message(message)? {
                        return Ok(exit);
                    }
                }
                ServerEvent::AnalysisCompleted(completed) => {
                    self.analysis_completed(*completed)?;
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
        let environment = host.check_environment();
        let cache_directory = settings
            .cache_directory
            .clone()
            .or_else(|| environment.platform_cache_directory.clone());
        let remote_document_files: Box<dyn RemoteDocumentFiles> = match cache_directory {
            Some(directory) => Box::new(RemoteDocumentFilesInDirectory::new(
                directory.join("remote-documents"),
            )),
            None => Box::new(WithoutRemoteDocumentFiles),
        };
        let completed = analyze_snapshot(
            &environment,
            &settings,
            &snapshot,
            &[],
            &*remote_document_files,
        );
        events
            .send(ServerEvent::AnalysisCompleted(Box::new(completed)))
            .ok();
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
    let mut session = LanguageServerSession::new(configuration_file_of(settings))?;
    let result = session.initialize(initialize_parameters)?;
    connection
        .initialize_finish(initialize_id, result)
        .map_err(LanguageServerError::Protocol)?;
    let (events, received_events) = mpsc::channel();
    let host = Arc::new(host);
    let analysis_settings = settings.clone();
    let analysis_events = events.clone();
    let mut server = LanguageServer {
        connection,
        session,
        start_analysis: Box::new(move |snapshot| {
            start_analysis_thread(
                Arc::clone(&host),
                analysis_settings.clone(),
                snapshot,
                analysis_events.clone(),
            );
        }),
        running_analyses: RunningAnalyses::default(),
    };
    server.send_outgoing_messages()?;
    forward_client_messages(connection, events);
    server.serve_events(received_events)
}

#[cfg(test)]
mod tests {
    use super::*;
    use actionlint::{AnalysisCancelled, CheckError};
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn a_change_beyond_the_running_limit_starts_when_a_running_analysis_completes() {
        let (server_connection, _client_connection) = Connection::memory();
        let started: Rc<RefCell<Vec<AnalysisSnapshot>>> = Rc::default();
        let recorded = Rc::clone(&started);
        let mut session = LanguageServerSession::new(None).unwrap();
        session
            .initialize(serde_json::json!({ "capabilities": {} }))
            .unwrap();
        let mut server = LanguageServer {
            connection: &server_connection,
            session,
            start_analysis: Box::new(move |snapshot| recorded.borrow_mut().push(snapshot)),
            running_analyses: RunningAnalyses::default(),
        };
        let opened = |version: i32| {
            Message::Notification(lsp_server::Notification {
                method: "textDocument/didOpen".to_owned(),
                params: serde_json::json!({ "textDocument": {
                    "uri": "file:///repository/a.yml",
                    "languageId": "yaml",
                    "version": version,
                    "text": "on: push\n"
                } }),
            })
        };
        for version in 0..6 {
            server.client_message(opened(version)).unwrap();
        }
        similar_asserts::assert_eq!(actual: started.borrow().len(), expected: MOST_ANALYSES_RUNNING_AT_ONCE);
        let completed = || CompletedAnalysis {
            generation: crate::snapshot_analysis::AnalysisGeneration(1),
            outcome: Err(CheckError::Cancelled(AnalysisCancelled)),
        };
        server.analysis_completed(completed()).unwrap();
        let newest = started.borrow_mut().pop().unwrap();
        similar_asserts::assert_eq!(
            actual: newest.generation,
            expected: crate::snapshot_analysis::AnalysisGeneration(6)
        );
        assert!(!newest.cancellation.is_requested());
        similar_asserts::assert_eq!(actual: started.borrow().len(), expected: MOST_ANALYSES_RUNNING_AT_ONCE);
        server.analysis_completed(completed()).unwrap();
        similar_asserts::assert_eq!(actual: started.borrow().len(), expected: MOST_ANALYSES_RUNNING_AT_ONCE);
        server.client_message(opened(7)).unwrap();
        similar_asserts::assert_eq!(actual: started.borrow().len(), expected: MOST_ANALYSES_RUNNING_AT_ONCE + 1);
    }

    #[test]
    fn an_explicit_configuration_file_is_watched_by_its_absolute_path() {
        let settings = |configuration| CommandLineSettings {
            configuration,
            ..CommandLineSettings::default()
        };
        similar_asserts::assert_eq!(
            actual: configuration_file_of(&settings(ConfigurationChoice::UseFile(PathBuf::from(
                "lint.yaml"
            )))),
            expected: std::env::current_dir()
                .ok()
                .map(|directory| directory.join("lint.yaml"))
        );
        similar_asserts::assert_eq!(
            actual: configuration_file_of(&settings(ConfigurationChoice::NoConfiguration)),
            expected: None
        );
    }
}
