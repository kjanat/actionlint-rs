mod remote_documents;

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::iter;
use std::path::MAIN_SEPARATOR;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::Sender;
use std::sync::mpsc::{self};
use std::thread;

use crate::AnalysisSnapshot;
use crate::AnsweredRename;
use crate::ClientMessageOutcome;
use crate::CompletedAnalysis;
use crate::EditorProjectReader;
use crate::JsonRpcMessage;
use crate::LanguageServerSession;
use crate::LanguageServerSessionError;
use crate::PathConvention;
use crate::RenameSnapshot;
use crate::ServerExit;
use crate::analyze_snapshot;
use crate::answer_rename;
use crate::read_projects_with_open_documents;
use actionlint::CheckEnvironment;
use actionlint::CheckError;
use actionlint::CheckSettings;
use actionlint::ConfigurationChoice;
use actionlint_github::runners::CalendarDate;
use actionlint_semantic::Project;
use lsp_server::Connection;
use lsp_server::Message;
use lsp_server::Notification;
use lsp_server::ProtocolError;

use crate::stdio::remote_documents::RemoteDocumentFilesBelowProjectCache;

#[derive(Debug)]
pub enum LanguageServerError {
    Protocol(ProtocolError),
    InvalidInitializeParameters(serde_json::Error),
    MessageSerialization(serde_json::Error),
    ConnectionClosedBeforeExit,
    WorkerStopped,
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
            Self::ConnectionClosedBeforeExit => {
                formatter.write_str("the client closed the connection before the exit notification")
            }
            Self::WorkerStopped => {
                formatter.write_str("a worker thread stopped before the exit notification")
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
        }
    }
}

enum ServerEvent {
    ClientMessage(Message),
    ClientConnectionClosed,
    AnalysisCompleted(Box<CompletedAnalysis>),
    RenameAnswered(Box<AnsweredRename>),
    WorkerStopped,
}

struct WorkerPanicNotice {
    events: Sender<ServerEvent>,
}

impl Drop for WorkerPanicNotice {
    fn drop(&mut self) {
        if thread::panicking() {
            self.events.send(ServerEvent::WorkerStopped).ok();
        }
    }
}

fn path_convention_of_this_platform() -> PathConvention {
    if MAIN_SEPARATOR == '\\' {
        PathConvention::Windows
    } else {
        PathConvention::Posix
    }
}

fn configuration_file_of(settings: &CheckSettings) -> Option<PathBuf> {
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

/// The parameters of a notification can hold every finding of a file, so they move uncopied.
fn connection_message_of(message: JsonRpcMessage) -> Result<Message, LanguageServerError> {
    match message {
        JsonRpcMessage::Notification(notification) => Ok(Message::Notification(Notification {
            method: notification.method,
            params: notification.params,
        })),
        JsonRpcMessage::Request(_) | JsonRpcMessage::Response(_) => serde_json::to_value(message)
            .and_then(serde_json::from_value)
            .map_err(LanguageServerError::MessageSerialization),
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

struct LanguageServer<'server> {
    connection: &'server Connection,
    session: LanguageServerSession,
    start_analysis: Box<dyn Fn(AnalysisSnapshot) + 'server>,
    start_rename: Box<dyn Fn(RenameSnapshot) + 'server>,
}

impl LanguageServer<'_> {
    fn send_outgoing_messages(&mut self) -> Result<(), LanguageServerError> {
        for message in self.session.take_outgoing_messages() {
            self.connection
                .sender
                .send(connection_message_of(message)?)
                .map_err(|_| LanguageServerError::ConnectionClosedBeforeExit)?;
        }
        Ok(())
    }

    fn start_scheduled_work(&mut self) {
        for snapshot in self.session.take_analyses_to_start() {
            (self.start_analysis)(snapshot);
        }
        for snapshot in self.session.take_renames_to_start() {
            (self.start_rename)(snapshot);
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
        self.start_scheduled_work();
        Ok(outcome)
    }

    fn analysis_completed(
        &mut self,
        completed: CompletedAnalysis,
    ) -> Result<(), LanguageServerError> {
        self.session.complete_analysis(completed)?;
        self.start_scheduled_work();
        self.send_outgoing_messages()
    }

    fn rename_answered(&mut self, answered: AnsweredRename) -> Result<(), LanguageServerError> {
        self.session.complete_rename(answered)?;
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
                ServerEvent::RenameAnswered(answered) => self.rename_answered(*answered)?,
                ServerEvent::WorkerStopped => return Err(LanguageServerError::WorkerStopped),
                ServerEvent::ClientConnectionClosed => break,
            }
        }
        Err(LanguageServerError::ConnectionClosedBeforeExit)
    }
}

struct HostFilesAndOpenDocuments<Host> {
    host: Arc<Host>,
    settings: CheckSettings,
}

impl<Host: LanguageServerHost> EditorProjectReader for HostFilesAndOpenDocuments<Host> {
    fn read_projects(
        &self,
        paths: &[PathBuf],
        open_documents: &BTreeMap<PathBuf, String>,
    ) -> Result<Vec<Project>, CheckError> {
        let environment = self.host.check_environment();
        read_projects_with_open_documents(
            environment.file_system,
            environment.git,
            &self.settings,
            paths,
            open_documents,
        )
    }
}

pub trait LanguageServerHost: Send + Sync + 'static {
    fn check_environment(&self) -> CheckEnvironment<'_>;

    fn check_error_help(_error: &CheckError) -> Option<&'static str> {
        None
    }

    /// The date of the host clock, which each analysis takes as its assessment date unless the
    /// settings name one.
    fn today(&self) -> CalendarDate;
}

fn start_analysis_thread<Host: LanguageServerHost>(
    host: Arc<Host>,
    mut settings: CheckSettings,
    snapshot: AnalysisSnapshot,
    events: Sender<ServerEvent>,
) {
    thread::spawn(move || {
        settings
            .runner_host_inputs
            .assessment_date
            .get_or_insert_with(|| host.today());
        let _panic_notice = WorkerPanicNotice {
            events: events.clone(),
        };
        let environment = host.check_environment();
        let completed = analyze_snapshot(
            &environment,
            &settings,
            &snapshot,
            &[],
            &RemoteDocumentFilesBelowProjectCache,
        );
        events
            .send(ServerEvent::AnalysisCompleted(Box::new(completed)))
            .ok();
    });
}

fn start_rename_thread<Host: LanguageServerHost>(
    reader: Arc<HostFilesAndOpenDocuments<Host>>,
    snapshot: RenameSnapshot,
    events: Sender<ServerEvent>,
) {
    thread::spawn(move || {
        let _panic_notice = WorkerPanicNotice {
            events: events.clone(),
        };
        let answered = answer_rename(snapshot, &*reader);
        events
            .send(ServerEvent::RenameAnswered(Box::new(answered)))
            .ok();
    });
}

/// LSP 3.17 "exit": the server exits with code 0 after a shutdown request and with code 1
/// otherwise.
fn exit_status_of(exit: ServerExit) -> i32 {
    match exit {
        ServerExit::ExitAfterShutdownRequest => 0,
        ServerExit::ExitWithoutShutdownRequest => 1,
    }
}

pub fn serve_stdio<Host: LanguageServerHost>(
    host: Host,
    settings: &CheckSettings,
) -> Result<i32, Box<dyn Error>> {
    let (connection, input_output_threads) = Connection::stdio();
    let exit = serve(&connection, host, settings)?;
    drop(connection);
    input_output_threads.join()?;
    Ok(exit_status_of(exit))
}

pub fn serve<Host: LanguageServerHost>(
    connection: &Connection,
    host: Host,
    settings: &CheckSettings,
) -> Result<ServerExit, LanguageServerError> {
    let (initialize_id, initialize_parameters) = connection
        .initialize_start()
        .map_err(LanguageServerError::Protocol)?;
    let host = Arc::new(host);
    let mut session = LanguageServerSession::new(
        configuration_file_of(settings),
        path_convention_of_this_platform(),
    )
    .with_help_for_check_errors(Host::check_error_help);
    let reader = Arc::new(HostFilesAndOpenDocuments {
        host: Arc::clone(&host),
        settings: settings.clone(),
    });
    let result = session.initialize(initialize_parameters)?;
    connection
        .initialize_finish(initialize_id, result)
        .map_err(LanguageServerError::Protocol)?;
    let (events, received_events) = mpsc::channel();
    let analysis_settings = settings.clone();
    let analysis_events = events.clone();
    let rename_events = events.clone();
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
        start_rename: Box::new(move |snapshot| {
            start_rename_thread(Arc::clone(&reader), snapshot, rename_events.clone());
        }),
    };
    server.send_outgoing_messages()?;
    forward_client_messages(connection, events);
    server.serve_events(received_events)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_uri_of_path;
    use crate::path_of_file_uri;

    #[test]
    fn exit_status_tells_whether_shutdown_came_first() {
        similar_asserts::assert_eq!(actual: exit_status_of(ServerExit::ExitAfterShutdownRequest), expected: 0);
        similar_asserts::assert_eq!(actual: exit_status_of(ServerExit::ExitWithoutShutdownRequest), expected: 1);
    }

    #[test]
    fn an_absolute_path_of_this_platform_and_its_file_uri_convert_both_ways() {
        let directory = std::env::current_dir().unwrap();
        let convention = path_convention_of_this_platform();
        let uri = file_uri_of_path(&directory, convention).unwrap();
        similar_asserts::assert_eq!(actual: path_of_file_uri(&uri, convention), expected: Ok(directory));
    }

    #[test]
    fn explicit_configuration_file_resolves_to_absolute_path() {
        let settings = |configuration| CheckSettings {
            configuration,
            ..CheckSettings::default()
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
