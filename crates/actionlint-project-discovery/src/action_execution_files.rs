use std::collections::BTreeSet;

use actionlint_host_interfaces::{FileSystem, GitIgnoreFileMatches, GitRepository};
use actionlint_project_model::{
    DocumentKind, RepositoryPathPresence, action_execution_files,
    repository_path_in_action_directory,
};

use crate::discovered_project::DiscoveredProject;

pub fn inspect_action_execution_files(
    project: &mut DiscoveredProject,
    file_system: &dyn FileSystem,
    git: &dyn GitRepository,
) {
    let referenced: BTreeSet<String> = project
        .documents()
        .filter(|(_, document)| document.kind == DocumentKind::ActionManifest)
        .filter_map(|(path, document)| {
            let manifest = project.builder().document(document.id)?.action_manifest()?;
            Some(
                action_execution_files(manifest)
                    .into_iter()
                    .filter_map(|file| repository_path_in_action_directory(path, file.path))
                    .collect::<Vec<_>>(),
            )
        })
        .flatten()
        .collect();
    let mut absent = Vec::new();
    for path in referenced {
        let presence = match file_system.entry_kind(&project.file_location(&path)) {
            Ok(Some(_)) => RepositoryPathPresence::Present,
            Ok(None) => {
                absent.push(path.clone());
                RepositoryPathPresence::Absent
            }
            Err(_) => RepositoryPathPresence::Unknown,
        };
        project
            .builder_mut()
            .record_repository_path_presence(path, presence);
    }
    if absent.is_empty() {
        return;
    }
    let root = project.root().to_path_buf();
    match git.paths_matched_by_ignore_files(&root, &absent) {
        Ok(GitIgnoreFileMatches::Matched(matched)) => {
            for path in matched.into_iter().filter(|path| absent.contains(path)) {
                project.builder_mut().record_repository_path_presence(
                    path,
                    RepositoryPathPresence::AbsentAndMatchedByGitIgnoreFile,
                );
            }
        }
        Ok(GitIgnoreFileMatches::NotInsideWorkingTree | GitIgnoreFileMatches::GitUnavailable) => {}
        Err(_) => {
            for path in absent {
                project
                    .builder_mut()
                    .record_repository_path_presence(path, RepositoryPathPresence::Unknown);
            }
        }
    }
}
