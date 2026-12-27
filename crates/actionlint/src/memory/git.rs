use std::path::Path;

use crate::host::GitError;
use crate::host::GitIgnoreFileMatches;
use crate::host::GitRepository;
use crate::host::GitWorkingTreeListing;

/// The host of a directory outside every Git working tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NoGitRepository;

impl GitRepository for NoGitRepository {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        Ok(GitWorkingTreeListing::NotInsideWorkingTree)
    }

    fn paths_matched_by_ignore_files(
        &self,
        _directory: &Path,
        _paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        Ok(GitIgnoreFileMatches::NotInsideWorkingTree)
    }
}
