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
