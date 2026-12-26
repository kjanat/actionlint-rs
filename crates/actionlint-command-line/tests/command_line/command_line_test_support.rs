use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;
use std::process::Stdio;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use actionlint_native_host_implementations::clock::SystemClock;
use actionlint_native_host_implementations::remote_file_disk_cache::CachedRemoteRepositoryFiles;
use actionlint_project_model::host_ports::CommitId;
use actionlint_project_model::host_ports::CommittedFileLocation;
use actionlint_project_model::host_ports::DEFAULT_NAMED_REFERENCE_FRESHNESS;
use actionlint_project_model::host_ports::NetworkAccess;
use actionlint_project_model::host_ports::RemoteCommit;
use actionlint_project_model::host_ports::RemoteFileCachePolicy;
use actionlint_project_model::host_ports::RemoteFileContent;
use actionlint_project_model::host_ports::RemoteFileLocation;
use actionlint_project_model::host_ports::RemoteRepository;
use actionlint_project_model::host_ports::RemoteRepositoryFiles;
use actionlint_project_model::host_ports::RemoteRepositoryHost;
use actionlint_project_model::host_ports::RemoteRevision;
use actionlint_project_model::host_ports::RevisionResolution;
use actionlint_project_model::hosts_without_effects::InMemoryRemoteRepositoryFiles;
use serde_json::Value;

use crate::binary_under_test::actionlint_command;

pub struct ScratchTree {
    directory: PathBuf,
}

impl ScratchTree {
    fn below(parent: &Path, name: &str) -> Self {
        static TREES: AtomicUsize = AtomicUsize::new(0);
        let number = TREES.fetch_add(1, Ordering::Relaxed);
        let directory = parent.join(format!("{name}-{}-{number}", std::process::id()));
        match fs::remove_dir_all(&directory) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => panic!("{error}"),
            _ => {}
        }
        fs::create_dir_all(&directory).unwrap();
        Self { directory }
    }

    pub fn in_target_directory(name: &str) -> Self {
        Self::below(Path::new(env!("CARGO_TARGET_TMPDIR")), name)
    }

    pub fn git_repository_in_target_directory(name: &str) -> Self {
        let tree = Self::in_target_directory(name);
        tree.git_init("");
        tree
    }

    pub fn outside_every_repository(name: &str) -> Self {
        let tree = Self::below(&std::env::temp_dir(), name);
        let inside_a_project: Vec<&Path> = tree
            .directory
            .ancestors()
            .filter(|ancestor| ancestor.join(".git").exists() || ancestor.join(".github").exists())
            .collect();
        similar_asserts::assert_eq!(actual: inside_a_project, expected: Vec::<&Path>::new());
        tree
    }

    pub fn root(&self) -> &Path {
        &self.directory
    }

    pub fn path(&self, relative: &str) -> PathBuf {
        self.directory.join(relative)
    }

    pub fn write(&self, relative: &str, text: &str) {
        let path = self.directory.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    pub fn read(&self, relative: &str) -> String {
        fs::read_to_string(self.directory.join(relative)).unwrap()
    }

    pub fn git_init(&self, relative: &str) {
        let directory = self.directory.join(relative);
        fs::create_dir_all(&directory).unwrap();
        let initialized = Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(directory)
            .status()
            .unwrap();
        similar_asserts::assert_eq!(actual: initialized.code(), expected: Some(0));
    }

    pub fn cache_directory(&self) -> PathBuf {
        self.directory.join("remote-file-cache")
    }

    pub fn warming_cache(
        &self,
        remote: InMemoryRemoteRepositoryFiles,
    ) -> CachedRemoteRepositoryFiles<InMemoryRemoteRepositoryFiles, SystemClock> {
        CachedRemoteRepositoryFiles::new(
            remote,
            SystemClock,
            &self.cache_directory(),
            RemoteFileCachePolicy {
                network_access: NetworkAccess::Online,
                named_reference_freshness: DEFAULT_NAMED_REFERENCE_FRESHNESS,
            },
        )
    }

    pub fn warm_cache_with_file_at_commit(&self, location: &CommittedFileLocation, text: &str) {
        let warming = self.warming_cache(
            InMemoryRemoteRepositoryFiles::new().with_file_at_commit(location, text),
        );
        similar_asserts::assert_eq!(
            actual: warming.fetch_file(location),
            expected: Ok(RemoteFileContent::Found(text.to_owned())),
        );
    }

    pub fn warm_cache_with_file_at_named_reference(
        &self,
        location: &RemoteFileLocation,
        text: &str,
    ) {
        let warming =
            self.warming_cache(InMemoryRemoteRepositoryFiles::new().with_file(location, text));
        let Ok(RevisionResolution::Commit(commit)) = warming.resolve_revision(&location.revision)
        else {
            panic!("{} resolves to a commit", location.revision.git_ref);
        };
        similar_asserts::assert_eq!(
            actual: warming.fetch_file(&CommittedFileLocation {
                commit: RemoteCommit {
                    repository: location.revision.repository.clone(),
                    commit,
                },
                path: location.path.clone(),
            }),
            expected: Ok(RemoteFileContent::Found(text.to_owned())),
        );
    }
}

impl Drop for ScratchTree {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.directory).unwrap();
    }
}

pub fn github_repository(owner: &str, name: &str) -> RemoteRepository {
    RemoteRepository {
        host: RemoteRepositoryHost::GitHubDotCom,
        owner: owner.to_owned(),
        name: name.to_owned(),
    }
}

pub fn file_at_commit(
    repository: RemoteRepository,
    commit: &str,
    path: &str,
) -> CommittedFileLocation {
    CommittedFileLocation {
        commit: RemoteCommit {
            repository,
            commit: CommitId::parse(commit).unwrap(),
        },
        path: path.to_owned(),
    }
}

pub fn file_at_named_reference(
    repository: RemoteRepository,
    git_ref: &str,
    path: &str,
) -> RemoteFileLocation {
    RemoteFileLocation {
        revision: RemoteRevision {
            repository,
            git_ref: git_ref.to_owned(),
        },
        path: path.to_owned(),
    }
}

pub fn actionlint_in(directory: &Path) -> Command {
    let mut command = actionlint_command();
    command
        .current_dir(directory)
        .env_remove("NO_COLOR")
        .env_remove("ACTIONLINT_CONFIG")
        .stdin(Stdio::null());
    command
}

pub fn run_in(directory: &Path, arguments: &[&str]) -> Output {
    actionlint_in(directory)
        .args(arguments)
        .output()
        .expect("start the actionlint binary")
}

pub fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

pub type Finding = (String, String, String);

pub fn finding(file: &str, rule_and_code: &str, severity: &str) -> Finding {
    (
        file.to_owned(),
        rule_and_code.to_owned(),
        severity.to_owned(),
    )
}

#[derive(Debug, Clone, PartialEq)]
pub struct JsonCheckReport {
    pub findings: Vec<Finding>,
    pub checked_files: u64,
    pub hidden_remote_findings: u64,
    pub complete: bool,
    pub exit_code: Option<i32>,
}

pub fn parsed_json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "{error}: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

pub fn findings_of_json_report(report: &Value) -> Vec<Finding> {
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| {
            (
                diagnostic["location"]["file"].as_str().unwrap().to_owned(),
                format!(
                    "{}/{}",
                    diagnostic["rule"].as_str().unwrap(),
                    diagnostic["code"].as_str().unwrap()
                ),
                diagnostic["severity"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

pub fn json_check_report_of(output: &Output) -> JsonCheckReport {
    let report = parsed_json(output);
    JsonCheckReport {
        findings: findings_of_json_report(&report),
        checked_files: report["checked_files"].as_u64().unwrap(),
        hidden_remote_findings: report["hidden_remote_findings"].as_u64().unwrap(),
        complete: report["complete"].as_bool().unwrap(),
        exit_code: output.status.code(),
    }
}

pub fn offline_json_check(directory: &Path, cache_directory: &Path, arguments: &[&str]) -> Output {
    actionlint_in(directory)
        .args(["check", "--json", "--offline", "--cache-directory"])
        .arg(cache_directory)
        .args(arguments)
        .output()
        .expect("start the actionlint binary")
}

pub fn offline_json_check_report(
    directory: &Path,
    cache_directory: &Path,
    arguments: &[&str],
) -> JsonCheckReport {
    json_check_report_of(&offline_json_check(directory, cache_directory, arguments))
}
