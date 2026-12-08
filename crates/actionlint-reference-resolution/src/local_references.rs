use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::path::PathBuf;

use actionlint_host_interfaces::{FileSystem, FileSystemError};
use actionlint_project_discovery::DiscoveredProject;
use actionlint_project_model::{
    Action, ActionDeclaration, ActionId, ActionIdentity, DocumentKind, DocumentRole, Project,
    ProjectBuilderError, StepReference, UsesCaller, UsesLocation, UsesResolution,
};
use actionlint_workflow_model::UsesReference;

const ACTION_MANIFEST_NAMES: [&str; 2] = ["action.yml", "action.yaml"];
const DOCKERFILE_NAME: &str = "Dockerfile";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolutionError {
    FileSystem(FileSystemError),
    Project {
        path: PathBuf,
        error: ProjectBuilderError,
    },
}

impl fmt::Display for ResolutionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FileSystem(error) => error.fmt(formatter),
            Self::Project { path, error } => write!(formatter, "{}: {error}", path.display()),
        }
    }
}

impl Error for ResolutionError {}

struct PendingUsesSite {
    location: UsesLocation,
    reference: UsesReference,
    caller: UsesCaller,
}

struct LocalResolver<'host> {
    project: DiscoveredProject,
    file_system: &'host dyn FileSystem,
    actions_by_directory: BTreeMap<String, Option<ActionId>>,
}

pub fn resolve_local_references(
    project: DiscoveredProject,
    file_system: &dyn FileSystem,
) -> Result<Project, ResolutionError> {
    let mut resolver = LocalResolver {
        project,
        file_system,
        actions_by_directory: BTreeMap::new(),
    };
    let mut attempted = BTreeSet::new();
    loop {
        let pending: Vec<PendingUsesSite> = resolver
            .project
            .builder()
            .uses_sites()
            .into_iter()
            .filter(|site| attempted.insert(site.location))
            .map(|site| PendingUsesSite {
                location: site.location,
                reference: site.specification.reference.clone(),
                caller: site.caller,
            })
            .collect();
        if pending.is_empty() {
            return Ok(resolver.project.into_builder().build());
        }
        for site in pending {
            resolver.resolve(&site)?;
        }
    }
}

impl LocalResolver<'_> {
    fn resolve(&mut self, site: &PendingUsesSite) -> Result<(), ResolutionError> {
        let resolution = match (&site.reference, site.caller) {
            (
                UsesReference::Workspace { path } | UsesReference::SelfRepository { path },
                UsesCaller::Step(step),
            ) => match repository_path(path) {
                Some(directory) => self.action_in(directory, step)?.map(UsesResolution::Action),
                None => None,
            },
            (UsesReference::SelfRepository { path }, UsesCaller::Job { .. }) => {
                repository_path(path)
                    .and_then(|file| self.project.document_at(&file))
                    .filter(|document| document.kind == DocumentKind::Workflow)
                    .map(|document| UsesResolution::ReusableWorkflow(document.id))
            }
            (_, UsesCaller::Step(_) | UsesCaller::Job { .. }) => None,
        };
        if let Some(resolution) = resolution {
            self.project
                .builder_mut()
                .resolve_uses(site.location, resolution)
                .map_err(|error| ResolutionError::Project {
                    path: self.project.root().to_path_buf(),
                    error,
                })?;
        }
        Ok(())
    }

    fn action_in(
        &mut self,
        directory: String,
        caller: StepReference,
    ) -> Result<Option<ActionId>, ResolutionError> {
        if let Some(action) = self.actions_by_directory.get(&directory) {
            return Ok(*action);
        }
        let action = match self.declaration_in(&directory, caller)? {
            Some(declaration) => Some(
                self.project
                    .builder_mut()
                    .add_action(Action {
                        identity: ActionIdentity::DirectoryInProject {
                            path: directory.clone(),
                        },
                        declaration,
                    })
                    .map_err(|error| ResolutionError::Project {
                        path: self.project.file_location(&directory),
                        error,
                    })?,
            ),
            None => None,
        };
        self.actions_by_directory.insert(directory, action);
        Ok(action)
    }

    fn declaration_in(
        &mut self,
        directory: &str,
        caller: StepReference,
    ) -> Result<Option<ActionDeclaration>, ResolutionError> {
        for name in ACTION_MANIFEST_NAMES {
            let path = joined(directory, name);
            if let Some(document) = self
                .project
                .document_at(&path)
                .filter(|document| document.kind == DocumentKind::ActionManifest)
            {
                return Ok(Some(ActionDeclaration::ManifestFile {
                    manifest: document.id,
                }));
            }
            if let Some(text) = self.read_if_present(&path)? {
                let manifest = self
                    .project
                    .add_referenced_document(
                        &path,
                        text,
                        DocumentKind::ActionManifest,
                        DocumentRole::ActionReferencedByUses { caller },
                    )
                    .map_err(|error| self.project_error(&path, error))?;
                return Ok(Some(ActionDeclaration::ManifestFile { manifest }));
            }
        }
        let path = joined(directory, DOCKERFILE_NAME);
        let Some(text) = self.read_if_present(&path)? else {
            return Ok(None);
        };
        let dockerfile = self
            .project
            .add_referenced_source(&path, text)
            .map_err(|error| self.project_error(&path, error))?;
        Ok(Some(ActionDeclaration::DockerfileWithoutManifest {
            dockerfile,
        }))
    }

    fn read_if_present(&self, repository_path: &str) -> Result<Option<String>, ResolutionError> {
        match self
            .file_system
            .read_text_file(&self.project.file_location(repository_path))
        {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.is_not_found() => Ok(None),
            Err(error) => Err(ResolutionError::FileSystem(error)),
        }
    }

    fn project_error(&self, repository_path: &str, error: ProjectBuilderError) -> ResolutionError {
        ResolutionError::Project {
            path: self.project.file_location(repository_path),
            error,
        }
    }
}

fn repository_path(reference_path: &str) -> Option<String> {
    let mut segments: Vec<&str> = Vec::new();
    for segment in reference_path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            name => segments.push(name),
        }
    }
    Some(segments.join("/"))
}

fn joined(directory: &str, name: &str) -> String {
    if directory.is_empty() {
        name.to_owned()
    } else {
        format!("{directory}/{name}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_paths_normalize_inside_the_repository() {
        assert_eq!(
            repository_path("actions/setup/"),
            Some("actions/setup".to_owned())
        );
        assert_eq!(repository_path("./a/./b//c"), Some("a/b/c".to_owned()));
        assert_eq!(repository_path("a/../b"), Some("b".to_owned()));
        assert_eq!(repository_path(""), Some(String::new()));
        assert_eq!(repository_path("../outside"), None);
    }

    #[test]
    fn joined_paths_omit_the_root_directory() {
        assert_eq!(joined("", "action.yml"), "action.yml");
        assert_eq!(joined("a/b", "action.yml"), "a/b/action.yml");
    }
}
