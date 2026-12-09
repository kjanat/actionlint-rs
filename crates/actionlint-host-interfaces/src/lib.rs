mod clock;
mod file_system;
mod git_repository;
#[cfg(not(target_arch = "wasm32"))]
mod github_raw_files;
mod http_client;
mod in_memory_file_system;
mod in_memory_remote_repository_files;
#[cfg(not(target_arch = "wasm32"))]
mod native_file_system;
#[cfg(not(target_arch = "wasm32"))]
mod native_git_repository;
#[cfg(not(target_arch = "wasm32"))]
mod native_http_client;
mod remote_repository_files;

pub use crate::clock::{Clock, SystemClock};
pub use crate::file_system::{
    DirectoryEntry, DirectoryEntryKind, EntryKindAfterFollowingLinks, FileSystem, FileSystemError,
    FileSystemFailure,
};
pub use crate::git_repository::{
    GitError, GitFileMode, GitIgnoreFileMatches, GitListedFile, GitRecordedMode, GitRepository,
    GitWorkingTreeListing,
};
#[cfg(not(target_arch = "wasm32"))]
pub use crate::github_raw_files::{GitHubRawFiles, github_token_from_environment};
pub use crate::http_client::{
    BearerToken, HttpClient, HttpFailure, HttpGetRequest, HttpResponse, HttpResponseBody,
};
pub use crate::in_memory_file_system::InMemoryFileSystem;
pub use crate::in_memory_remote_repository_files::InMemoryRemoteRepositoryFiles;
#[cfg(not(target_arch = "wasm32"))]
pub use crate::native_file_system::NativeFileSystem;
#[cfg(not(target_arch = "wasm32"))]
pub use crate::native_git_repository::GitCommandLine;
#[cfg(not(target_arch = "wasm32"))]
pub use crate::native_http_client::NativeHttpClient;
pub use crate::remote_repository_files::{
    CachedRevisionResolution, CommitId, CommittedFileLocation, RemoteCommit, RemoteFileContent,
    RemoteFileLocation, RemoteRepository, RemoteRepositoryFiles, RemoteRepositoryHost,
    RemoteRetrievalFailure, RemoteRevision, RevisionResolution,
};
