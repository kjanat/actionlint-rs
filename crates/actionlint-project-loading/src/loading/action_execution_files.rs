use std::collections::BTreeSet;

use actionlint_workflow_documents::model::DocumentKind;

use crate::host_ports::FileSystem;
use crate::host_ports::GitIgnoreFileMatches;
use crate::host_ports::GitRepository;
use crate::loading::discovered_project::DiscoveredProject;
use actionlint_project_model::RepositoryFileScope;
use actionlint_project_model::RepositoryPathPresence;
use actionlint_project_model::UnknownRepositoryPathPresence;
use actionlint_project_model::action_execution_files;
use actionlint_project_model::repository_path_in_action_directory;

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
    let scope = project.builder().repository_file_scope();
    let mut absent = Vec::new();
    for path in referenced {
        let presence = match (file_system.entry_kind(&project.file_location(&path)), scope) {
            (
                Ok(Some(_)),
                RepositoryFileScope::WholeRepository | RepositoryFileScope::SuppliedFilesOnly,
            ) => RepositoryPathPresence::Present,
            (Ok(None), RepositoryFileScope::WholeRepository) => {
                absent.push(path.clone());
                RepositoryPathPresence::Absent
            }
            (Ok(None), RepositoryFileScope::SuppliedFilesOnly) => {
                RepositoryPathPresence::Unknown(UnknownRepositoryPathPresence::OutsideSuppliedFiles)
            }
            (
                Err(error),
                RepositoryFileScope::WholeRepository | RepositoryFileScope::SuppliedFilesOnly,
            ) => RepositoryPathPresence::Unknown(UnknownRepositoryPathPresence::EntryUnreadable {
                detail: error.to_string(),
            }),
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
        Err(error) => {
            let detail = error.to_string();
            for path in absent {
                project.builder_mut().record_repository_path_presence(
                    path,
                    RepositoryPathPresence::Unknown(
                        UnknownRepositoryPathPresence::GitIgnoreCheckFailed {
                            detail: detail.clone(),
                        },
                    ),
                );
            }
        }
    }
}
