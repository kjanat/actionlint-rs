use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::rc::Rc;

use crate::host::CommitId;
use crate::host::CommittedFileLocation;
use crate::host::RemoteFileCachePolicy;
use crate::host::RemoteFileContent;
use crate::host::RemoteRepositoryFiles;
use crate::host::RemoteRetrievalFailure;
use crate::host::RevisionResolution;
use actionlint_github::runners::CalendarDate;
use actionlint_semantic::RemoteRevision;
use serde::Deserialize;
use serde::Serialize;

use crate::check::CheckedProject;
use crate::in_memory_check::check::InMemoryCheckError;
use crate::in_memory_check::check::InMemoryFile;
use crate::in_memory_check::check::check_in_memory_files;

/// A question about a repository on github.com that the check asked and its caller has yet to
/// answer. The caller retrieves the answer and passes it to the next check as
/// [`RetrievedRemoteData`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum RemoteRequest {
    CommitOfRevision {
        owner: String,
        repository: String,
        git_ref: String,
    },
    TextOfFile {
        owner: String,
        repository: String,
        commit: String,
        path: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum RetrievedCommitOfRevision {
    Commit { commit: String },
    RevisionNotFound,
    RetrievalFailed { detail: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum RetrievedTextOfFile {
    Text { text: String },
    FileNotFound,
    RetrievalFailed { detail: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum RetrievedRemoteData {
    CommitOfRevision {
        owner: String,
        repository: String,
        git_ref: String,
        retrieved: RetrievedCommitOfRevision,
    },
    TextOfFile {
        owner: String,
        repository: String,
        commit: String,
        path: String,
        retrieved: RetrievedTextOfFile,
    },
}

impl RetrievedRemoteData {
    pub fn request(&self) -> RemoteRequest {
        match self {
            Self::CommitOfRevision {
                owner,
                repository,
                git_ref,
                ..
            } => RemoteRequest::CommitOfRevision {
                owner: owner.clone(),
                repository: repository.clone(),
                git_ref: git_ref.clone(),
            },
            Self::TextOfFile {
                owner,
                repository,
                commit,
                path,
                ..
            } => RemoteRequest::TextOfFile {
                owner: owner.clone(),
                repository: repository.clone(),
                commit: commit.clone(),
                path: path.clone(),
            },
        }
    }
}

pub type RetrievedRemoteDataByRequest = BTreeMap<RemoteRequest, RetrievedRemoteData>;

/// Answers the check from the data its caller retrieved, and records each question that has no
/// answer. The browser reads the network through asynchronous calls only, so the caller retrieves
/// the recorded questions and checks again.
pub struct RemoteDataFromCaller {
    previous: Option<Rc<RetrievedRemoteDataByRequest>>,
    retrieved: Rc<RetrievedRemoteDataByRequest>,
    unanswered: Rc<RefCell<BTreeSet<RemoteRequest>>>,
    unanswered_detail: &'static str,
}

impl RemoteDataFromCaller {
    /// `unanswered_detail` is the failure that the check reports for a request without an answer.
    pub fn new(
        retrieved: Rc<RetrievedRemoteDataByRequest>,
        unanswered: Rc<RefCell<BTreeSet<RemoteRequest>>>,
        unanswered_detail: &'static str,
    ) -> Self {
        Self {
            previous: None,
            retrieved,
            unanswered,
            unanswered_detail,
        }
    }

    /// Reuse the last answers for display while requesting fresh data for the keys still in use.
    pub fn with_previous_answers(mut self, previous: Rc<RetrievedRemoteDataByRequest>) -> Self {
        self.previous = Some(previous);
        self
    }

    fn answer(&self, request: &RemoteRequest) -> Option<&RetrievedRemoteData> {
        self.retrieved.get(request).or_else(|| {
            let previous = self.previous.as_ref()?.get(request)?;
            self.unanswered.borrow_mut().insert(request.clone());
            Some(previous)
        })
    }

    fn unanswered(&self, request: RemoteRequest) -> RemoteRetrievalFailure {
        self.unanswered.borrow_mut().insert(request);
        RemoteRetrievalFailure::Transport {
            detail: self.unanswered_detail.to_owned(),
        }
    }
}

impl RemoteRepositoryFiles for RemoteDataFromCaller {
    fn resolve_revision(
        &self,
        revision: &RemoteRevision,
    ) -> Result<RevisionResolution, RemoteRetrievalFailure> {
        if let Some(commit) = CommitId::parse(&revision.git_ref) {
            return Ok(RevisionResolution::Commit(commit));
        }
        let request = RemoteRequest::CommitOfRevision {
            owner: revision.repository.owner.clone(),
            repository: revision.repository.name.clone(),
            git_ref: revision.git_ref.clone(),
        };
        match self.answer(&request) {
            Some(RetrievedRemoteData::CommitOfRevision { retrieved, .. }) => match retrieved {
                RetrievedCommitOfRevision::Commit { commit } => CommitId::parse(commit)
                    .map(RevisionResolution::Commit)
                    .ok_or(RemoteRetrievalFailure::AnswerIsNotACommitId),
                RetrievedCommitOfRevision::RevisionNotFound => {
                    Ok(RevisionResolution::RevisionNotFound)
                }
                RetrievedCommitOfRevision::RetrievalFailed { detail } => {
                    Err(RemoteRetrievalFailure::Transport {
                        detail: detail.clone(),
                    })
                }
            },
            Some(RetrievedRemoteData::TextOfFile { .. }) | None => Err(self.unanswered(request)),
        }
    }

    fn fetch_file(
        &self,
        location: &CommittedFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
        let request = RemoteRequest::TextOfFile {
            owner: location.commit.repository.owner.clone(),
            repository: location.commit.repository.name.clone(),
            commit: location.commit.commit.as_str().to_owned(),
            path: location.path.clone(),
        };
        match self.answer(&request) {
            Some(RetrievedRemoteData::TextOfFile { retrieved, .. }) => match retrieved {
                RetrievedTextOfFile::Text { text } => Ok(RemoteFileContent::Found(text.clone())),
                RetrievedTextOfFile::FileNotFound => Ok(RemoteFileContent::NotFound),
                RetrievedTextOfFile::RetrievalFailed { detail } => {
                    Err(RemoteRetrievalFailure::Transport {
                        detail: detail.clone(),
                    })
                }
            },
            Some(RetrievedRemoteData::CommitOfRevision { .. }) | None => {
                Err(self.unanswered(request))
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CheckWithRemoteDataRetrievedByTheCaller {
    pub checked_projects: Vec<CheckedProject>,
    pub unanswered_remote_requests: Vec<RemoteRequest>,
}

/// `unanswered_detail` is the failure that the check reports for a request without an answer. The
/// host passes the date of its clock as `assessment_date`, which runner-support and
/// runtime-lifecycle need to report.
pub fn check_in_memory_files_with_remote_data_retrieved_by_the_caller(
    files: &[InMemoryFile],
    configuration: Option<&InMemoryFile>,
    retrieved: impl IntoIterator<Item = RetrievedRemoteData>,
    unanswered_detail: &'static str,
    assessment_date: Option<CalendarDate>,
) -> Result<CheckWithRemoteDataRetrievedByTheCaller, InMemoryCheckError> {
    let retrieved: Rc<RetrievedRemoteDataByRequest> = Rc::new(
        retrieved
            .into_iter()
            .map(|data| (data.request(), data))
            .collect(),
    );
    let unanswered = Rc::new(RefCell::new(BTreeSet::new()));
    let remote_files = |_policy: RemoteFileCachePolicy,
                        _cache_directory: &Path|
     -> Box<dyn RemoteRepositoryFiles> {
        Box::new(RemoteDataFromCaller::new(
            Rc::clone(&retrieved),
            Rc::clone(&unanswered),
            unanswered_detail,
        ))
    };
    let checked_projects =
        check_in_memory_files(files, configuration, &remote_files, assessment_date)?;
    Ok(CheckWithRemoteDataRetrievedByTheCaller {
        checked_projects,
        unanswered_remote_requests: unanswered.take().into_iter().collect(),
    })
}
