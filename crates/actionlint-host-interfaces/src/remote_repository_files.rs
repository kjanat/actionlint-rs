use std::error::Error;
use std::fmt;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteFileContent {
    Found(String),
    NotFound,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteRetrievalFailure {
    Transport { detail: String },
    UnexpectedStatus { status: u16 },
    UnexpectedMediaType { media_type: Option<String> },
    ResponseExceedsLimit,
    TextIsNotUtf8,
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
            Self::NotCachedWhileOffline => {
                formatter.write_str("the file is not in the cache and the check runs offline")
            }
            Self::Cache { detail } => write!(formatter, "the cache failed: {detail}"),
        }
    }
}

impl Error for RemoteRetrievalFailure {}

pub trait RemoteRepositoryFiles {
    fn fetch_file(
        &self,
        location: &RemoteFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure>;
}
