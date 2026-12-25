mod empty_workspace_folders;
mod in_memory_file_system;
mod in_memory_remote_repository_files;
mod no_git_repository;

pub use crate::hosts_without_effects::empty_workspace_folders::EmptyWorkspaceFolders;
pub use crate::hosts_without_effects::in_memory_file_system::InMemoryFileSystem;
pub use crate::hosts_without_effects::in_memory_remote_repository_files::InMemoryRemoteRepositoryFiles;
pub use crate::hosts_without_effects::no_git_repository::NoGitRepository;
