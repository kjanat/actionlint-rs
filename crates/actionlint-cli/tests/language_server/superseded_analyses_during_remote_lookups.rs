use std::sync::Arc;
use std::sync::Condvar;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::sync::mpsc;

use actionlint::CheckSettings;
use actionlint_project_loading::host_ports::CommittedFileLocation;
use actionlint_project_loading::host_ports::RemoteFileContent;
use actionlint_project_loading::host_ports::RemoteRepositoryFiles;
use actionlint_project_loading::host_ports::RemoteRetrievalFailure;
use actionlint_project_loading::host_ports::RevisionResolution;
use actionlint_project_loading::hosts_without_effects::InMemoryFileSystem;
use actionlint_project_loading::hosts_without_effects::NoGitRepository;
use actionlint_project_model::RemoteRevision;

use crate::RECEIVE_DEADLINE;
use crate::RemoteFilesForCheck;
use crate::SWAPPED_ARGUMENTS;
use crate::ServerExit;
use crate::TestHost;
use crate::WORKFLOW_URI;
use crate::WORKFLOW_WITH_SWAPPED_ARGUMENTS;
use crate::publication;
use crate::run_server;
use crate::workspace_parameters;

const REMOTE_STEP: &str = "      - uses: actions/checkout@v4\n";

struct RemoteLookupGate {
    held: Mutex<bool>,
    changed: Condvar,
    waiting: Mutex<mpsc::Sender<()>>,
    requests: AtomicUsize,
    live_sessions: AtomicUsize,
    most_live_sessions: AtomicUsize,
    ended_sessions: Mutex<mpsc::Sender<()>>,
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

impl GatedRemoteFiles {
    fn new(gate: Arc<RemoteLookupGate>) -> Self {
        let live = gate.live_sessions.fetch_add(1, Ordering::SeqCst) + 1;
        gate.most_live_sessions.fetch_max(live, Ordering::SeqCst);
        Self(gate)
    }
}

impl Drop for GatedRemoteFiles {
    fn drop(&mut self) {
        self.0.live_sessions.fetch_sub(1, Ordering::SeqCst);
        self.0.ended_sessions.lock().unwrap().send(()).ok();
    }
}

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
    ended_sessions: mpsc::Receiver<()>,
}

impl HeldRemoteLookups {
    fn new() -> Self {
        let (sender, waiting) = mpsc::channel();
        let (ended_session, ended_sessions) = mpsc::channel();
        Self {
            gate: Arc::new(RemoteLookupGate {
                held: Mutex::new(false),
                changed: Condvar::new(),
                waiting: Mutex::new(sender),
                requests: AtomicUsize::new(0),
                live_sessions: AtomicUsize::new(0),
                most_live_sessions: AtomicUsize::new(0),
                ended_sessions: Mutex::new(ended_session),
            }),
            waiting,
            ended_sessions,
        }
    }

    fn remote_files(&self) -> RemoteFilesForCheck {
        let gate = Arc::clone(&self.gate);
        Box::new(move |_policy, _directory| Box::new(GatedRemoteFiles::new(Arc::clone(&gate))))
    }

    fn live_sessions(&self) -> usize {
        self.gate.live_sessions.load(Ordering::SeqCst)
    }

    fn most_live_sessions(&self) -> usize {
        self.gate.most_live_sessions.load(Ordering::SeqCst)
    }

    fn wait_until_every_session_ends(&self) {
        while self.live_sessions() > 0 {
            self.ended_sessions.recv_timeout(RECEIVE_DEADLINE).unwrap();
        }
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

#[test]
fn an_edit_that_drops_the_held_remote_step_publishes_before_the_lookup_returns() {
    let lookups = HeldRemoteLookups::new();
    let with_the_remote_step = format!("{WORKFLOW_WITH_SWAPPED_ARGUMENTS}{REMOTE_STEP}");
    let host = TestHost {
        file_system: InMemoryFileSystem::new().with_file("/repository/.git/HEAD", ""),
        git: Arc::new(NoGitRepository),
        remote_files: lookups.remote_files(),
    };
    let exit = run_server(host, &CheckSettings::default(), move |client| {
        client.initialize(workspace_parameters());
        client.open(WORKFLOW_URI, 1, WORKFLOW_WITH_SWAPPED_ARGUMENTS);
        similar_asserts::assert_eq!(
            actual: client.received_publication(),
            expected: publication(1, &[SWAPPED_ARGUMENTS])
        );
        lookups.wait_until_every_session_ends();
        for cycle in 0..3 {
            let version = 2 + cycle * 2;
            lookups.hold();
            client.replace_text(WORKFLOW_URI, version, &with_the_remote_step);
            lookups.wait_until_a_lookup_is_held();
            client.replace_text(WORKFLOW_URI, version + 1, WORKFLOW_WITH_SWAPPED_ARGUMENTS);
            similar_asserts::assert_eq!(
                actual: client.received_publication(),
                expected: publication(i64::from(version) + 1, &[SWAPPED_ARGUMENTS])
            );
            similar_asserts::assert_eq!(actual: lookups.live_sessions(), expected: 1);
            lookups.release();
            lookups.wait_until_every_session_ends();
        }
        let most_live_sessions = lookups.most_live_sessions();
        assert!(
            most_live_sessions <= 2,
            "{most_live_sessions} sessions lived at once"
        );
        client.replace_text(
            WORKFLOW_URI,
            8,
            &format!("{WORKFLOW_WITH_SWAPPED_ARGUMENTS}# edited\n"),
        );
        similar_asserts::assert_eq!(
            actual: client.received_publication(),
            expected: publication(8, &[SWAPPED_ARGUMENTS])
        );
        client.shut_down();
    });
    similar_asserts::assert_eq!(
        actual: exit.unwrap(),
        expected: ServerExit::ExitAfterShutdownRequest
    );
}
