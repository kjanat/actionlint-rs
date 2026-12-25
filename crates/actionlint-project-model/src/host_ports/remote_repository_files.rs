use std::error::Error;
use std::fmt;

use actionlint_workflow_documents::model::is_full_commit_object_id;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RemoteRepositoryHost {
    GitHubDotCom,
}

impl RemoteRepositoryHost {
    pub fn name(self) -> &'static str {
        match self {
            Self::GitHubDotCom => "github.com",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RemoteRepository {
    pub host: RemoteRepositoryHost,
    pub owner: String,
    pub name: String,
}

impl RemoteRepository {
    pub fn issues_address(&self) -> String {
        format!(
            "https://{}/{}/{}/issues",
            self.host.name(),
            self.owner,
            self.name
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RemoteRevision {
    pub repository: RemoteRepository,
    pub git_ref: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RemoteFileLocation {
    pub revision: RemoteRevision,
    pub path: String,
}

impl fmt::Display for RemoteFileLocation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let repository = &self.revision.repository;
        write!(
            formatter,
            "{}/{}/{}/{}@{}",
            repository.host.name(),
            repository.owner,
            repository.name,
            self.path,
            self.revision.git_ref
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CommitId(String);

impl CommitId {
    pub fn parse(text: &str) -> Option<Self> {
        is_full_commit_object_id(text).then(|| Self(text.to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn numbered(number: usize) -> Self {
        Self(format!("{number:040x}"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RemoteCommit {
    pub repository: RemoteRepository,
    pub commit: CommitId,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CommittedFileLocation {
    pub commit: RemoteCommit,
    pub path: String,
}

impl fmt::Display for CommittedFileLocation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let repository = &self.commit.repository;
        write!(
            formatter,
            "{}/{}/{}/{}@{}",
            repository.host.name(),
            repository.owner,
            repository.name,
            self.path,
            self.commit.commit.as_str()
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevisionResolution {
    Commit(CommitId),
    RevisionNotFound,
    ServedFromCacheAfterRefetchFailed {
        cached: CachedRevisionResolution,
        refetch_failure: RemoteRetrievalFailure,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CachedRevisionResolution {
    Commit(CommitId),
    RevisionNotFound,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteFileContent {
    Found(String),
    NotFound,
    NotFoundServedFromCacheAfterRefetchFailed {
        refetch_failure: RemoteRetrievalFailure,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteRetrievalFailure {
    Transport { detail: String },
    UnexpectedStatus { status: u16 },
    UnexpectedMediaType { media_type: Option<String> },
    ResponseExceedsLimit,
    TextIsNotUtf8,
    AnswerIsNotACommitId,
    NotCachedWhileOffline,
    Cache { detail: String },
}

impl fmt::Display for RemoteRetrievalFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport { detail } => write!(formatter, "the request failed: {detail}"),
            Self::UnexpectedStatus { status } => {
                write!(formatter, "the server answered with status {status}")
            }
            Self::UnexpectedMediaType { media_type: None } => {
                formatter.write_str("the server answered without a media type")
            }
            Self::UnexpectedMediaType {
                media_type: Some(media_type),
            } => write!(
                formatter,
                "the server answered with media type {media_type}"
            ),
            Self::ResponseExceedsLimit => {
                formatter.write_str("the file is larger than the size limit")
            }
            Self::TextIsNotUtf8 => formatter.write_str("the file is not UTF-8 text"),
            Self::AnswerIsNotACommitId => {
                formatter.write_str("the server answered with an invalid commit id")
            }
            Self::NotCachedWhileOffline => {
                formatter.write_str("the file is not in the cache and the check runs offline")
            }
            Self::Cache { detail } => write!(formatter, "the cache failed: {detail}"),
        }
    }
}

impl Error for RemoteRetrievalFailure {}

pub trait RemoteRepositoryFiles {
    fn resolve_revision(
        &self,
        revision: &RemoteRevision,
    ) -> Result<RevisionResolution, RemoteRetrievalFailure>;

    fn fetch_file(
        &self,
        location: &CommittedFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure>;
}
