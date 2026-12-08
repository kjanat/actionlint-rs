use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::io;
use std::path::PathBuf;

use actionlint_host_interfaces::{
    FileSystem, FileSystemFailure, RemoteFileContent, RemoteFileLocation, RemoteRepository,
    RemoteRepositoryFiles, RemoteRepositoryHost, RemoteRetrievalFailure, RemoteRevision,
};
use actionlint_project_discovery::DiscoveredProject;
use actionlint_project_model::{
    Action, ActionDeclaration, ActionId, ActionIdentity, DocumentId, DocumentKind, DocumentRole,
    JobReference, Project, ProjectBuilderError, ReferenceUnavailability, StepReference,
    UnavailableReference, UsesCaller, UsesLocation, UsesResolution,
};
use actionlint_workflow_model::{ActionHost, RepositoryReference, UsesReference};

const ACTION_MANIFEST_NAMES: [&str; 2] = ["action.yml", "action.yaml"];
// The runner looks for these names in this order at upstream/actions-runner src/Runner.Worker/ActionManager.cs:1436.
const DOCKERFILE_NAMES: [&str; 2] = ["Dockerfile", "dockerfile"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolutionError {
    Project {
        path: PathBuf,
        error: ProjectBuilderError,
    },
}

impl fmt::Display for ResolutionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Project { path, error } => write!(formatter, "{}: {error}", path.display()),
        }
    }
}

impl Error for ResolutionError {}

struct PendingUsesSite {
    location: UsesLocation,
    text: String,
    reference: UsesReference,
    caller: UsesCaller,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct RemoteActionDirectory {
    revision: RemoteRevision,
    directory: String,
}

type RemoteOutcome<T> = Result<T, ReferenceUnavailability>;

enum RepositoryFileRead {
    Text(String),
    NoFile,
    Unreadable(ReferenceUnavailability),
}

struct ReferenceResolver<'host> {
    project: DiscoveredProject,
    file_system: &'host dyn FileSystem,
    remote: &'host dyn RemoteRepositoryFiles,
    actions_by_directory: BTreeMap<String, RemoteOutcome<ActionId>>,
    remote_actions: BTreeMap<RemoteActionDirectory, RemoteOutcome<ActionId>>,
    remote_workflows: BTreeMap<RemoteFileLocation, RemoteOutcome<DocumentId>>,
    container_actions: BTreeMap<String, ActionId>,
    remote_documents: BTreeMap<DocumentId, RemoteRevision>,
}

pub fn resolve_references(
    project: DiscoveredProject,
    file_system: &dyn FileSystem,
    remote: &dyn RemoteRepositoryFiles,
) -> Result<Project, ResolutionError> {
    resolve_references_in_discovered_project(project, file_system, remote)
        .map(|project| project.into_builder().build())
}

pub fn resolve_references_in_discovered_project(
    project: DiscoveredProject,
    file_system: &dyn FileSystem,
    remote: &dyn RemoteRepositoryFiles,
) -> Result<DiscoveredProject, ResolutionError> {
    let mut resolver = ReferenceResolver {
        project,
        file_system,
        remote,
        actions_by_directory: BTreeMap::new(),
        remote_actions: BTreeMap::new(),
        remote_workflows: BTreeMap::new(),
        container_actions: BTreeMap::new(),
        remote_documents: BTreeMap::new(),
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
                text: site.specification.text.value.clone(),
                reference: site.specification.reference.clone(),
                caller: site.caller,
            })
            .collect();
        if pending.is_empty() {
            return Ok(resolver.project);
        }
        for site in pending {
            resolver.resolve(&site)?;
        }
    }
}

impl ReferenceResolver<'_> {
    fn resolve(&mut self, site: &PendingUsesSite) -> Result<(), ResolutionError> {
        let declaring_revision = self.remote_documents.get(&site.location.document).cloned();
        let outcome = match (&site.reference, site.caller, declaring_revision) {
            (UsesReference::Workspace { .. }, UsesCaller::Step(_), Some(_)) => {
                Ok(Some(UsesResolution::DependsOnCallerCheckout))
            }
            (
                UsesReference::Workspace { path } | UsesReference::SelfRepository { path },
                UsesCaller::Step(step),
                None,
            ) => match repository_path(path) {
                Some(directory) => self
                    .action_in(self.mapped_source(directory), step)?
                    .map(|action| Some(UsesResolution::Action(action))),
                None => Ok(None),
            },
            (UsesReference::SelfRepository { path }, UsesCaller::Step(step), Some(revision)) => {
                match repository_path(path) {
                    Some(directory) => self
                        .remote_action(
                            RemoteActionDirectory {
                                revision,
                                directory,
                            },
                            step,
                        )?
                        .map(|action| Some(UsesResolution::Action(action))),
                    None => Ok(None),
                }
            }
            (UsesReference::SelfRepository { path }, UsesCaller::Job(job), None) => {
                match repository_path(path) {
                    Some(file) => self
                        .local_workflow(&file, job)?
                        .map(|workflow| workflow.map(UsesResolution::ReusableWorkflow)),
                    None => Ok(None),
                }
            }
            (UsesReference::SelfRepository { path }, UsesCaller::Job(job), Some(revision)) => {
                match repository_path(path) {
                    Some(path) => self
                        .remote_workflow(RemoteFileLocation { revision, path }, job)?
                        .map(|workflow| Some(UsesResolution::ReusableWorkflow(workflow))),
                    None => Ok(None),
                }
            }
            (UsesReference::Repository(reference), UsesCaller::Step(step), _) => {
                match remote_action_directory(reference) {
                    Ok(Some(directory)) => self
                        .remote_action(directory, step)?
                        .map(|action| Some(UsesResolution::Action(action))),
                    Ok(None) => Ok(None),
                    Err(unavailability) => Err(unavailability),
                }
            }
            (UsesReference::Repository(reference), UsesCaller::Job(job), _) => {
                match remote_action_directory(reference) {
                    Ok(Some(RemoteActionDirectory {
                        revision,
                        directory,
                    })) => self
                        .remote_workflow(
                            RemoteFileLocation {
                                revision,
                                path: directory,
                            },
                            job,
                        )?
                        .map(|workflow| Some(UsesResolution::ReusableWorkflow(workflow))),
                    Ok(None) => Ok(None),
                    Err(unavailability) => Err(unavailability),
                }
            }
            (UsesReference::ContainerImage { image }, UsesCaller::Step(_), _) => self
                .container_action(image)
                .map(|action| Some(UsesResolution::Action(action))),
            (UsesReference::Workspace { .. }, UsesCaller::Job(_), _)
            | (UsesReference::ContainerImage { .. }, UsesCaller::Job(_), _)
            | (
                UsesReference::UnresolvableRepository(_)
                | UsesReference::Builtin { .. }
                | UsesReference::Unknown(_),
                _,
                _,
            ) => Ok(None),
        };
        let root = self.project.root().to_path_buf();
        let project_error = |error| ResolutionError::Project {
            path: root.clone(),
            error,
        };
        match outcome {
            Ok(Some(resolution)) => self
                .project
                .builder_mut()
                .resolve_uses(site.location, resolution)
                .map_err(project_error),
            Ok(None) => Ok(()),
            Err(reason) => self
                .project
                .builder_mut()
                .record_unavailable_reference(UnavailableReference {
                    location: site.location,
                    reference: site.text.clone(),
                    reason,
                })
                .map_err(project_error),
        }
    }

    fn mapped_source(&self, directory: String) -> String {
        self.project
            .builder()
            .local_action_source(&directory)
            .map_or(directory, str::to_owned)
    }

    fn action_in(
        &mut self,
        directory: String,
        caller: StepReference,
    ) -> Result<RemoteOutcome<ActionId>, ResolutionError> {
        if let Some(action) = self.actions_by_directory.get(&directory) {
            return Ok(action.clone());
        }
        let action = match self.declaration_in(&directory, caller)? {
            Ok(declaration) => Ok(self
                .project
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
                })?),
            Err(unavailability) => Err(unavailability),
        };
        self.actions_by_directory.insert(directory, action.clone());
        Ok(action)
    }

    fn declaration_in(
        &mut self,
        directory: &str,
        caller: StepReference,
    ) -> Result<RemoteOutcome<ActionDeclaration>, ResolutionError> {
        for name in ACTION_MANIFEST_NAMES {
            let path = joined(directory, name);
            if let Some(document) = self
                .project
                .document_at(&path)
                .filter(|document| document.kind == DocumentKind::ActionManifest)
            {
                return Ok(Ok(ActionDeclaration::ManifestFile {
                    manifest: document.id,
                }));
            }
            let text = match self.read_if_present(&path) {
                RepositoryFileRead::Text(text) => text,
                RepositoryFileRead::NoFile => continue,
                RepositoryFileRead::Unreadable(unavailability) => return Ok(Err(unavailability)),
            };
            let manifest = self
                .project
                .add_referenced_document(
                    &path,
                    text,
                    DocumentKind::ActionManifest,
                    DocumentRole::ActionReferencedByUses { caller },
                )
                .map_err(|error| self.project_error(&path, error))?;
            return Ok(Ok(ActionDeclaration::ManifestFile { manifest }));
        }
        for name in DOCKERFILE_NAMES {
            let path = joined(directory, name);
            let text = match self.read_if_present(&path) {
                RepositoryFileRead::Text(text) => text,
                RepositoryFileRead::NoFile => continue,
                RepositoryFileRead::Unreadable(unavailability) => return Ok(Err(unavailability)),
            };
            let dockerfile = self
                .project
                .add_referenced_source(&path, text)
                .map_err(|error| self.project_error(&path, error))?;
            return Ok(Ok(ActionDeclaration::DockerfileWithoutManifest {
                dockerfile,
            }));
        }
        Ok(Err(ReferenceUnavailability::NothingFoundAtReference))
    }

    fn local_workflow(
        &mut self,
        path: &str,
        caller: JobReference,
    ) -> Result<RemoteOutcome<Option<DocumentId>>, ResolutionError> {
        if let Some(document) = self.project.document_at(path) {
            return Ok(Ok(
                (document.kind == DocumentKind::Workflow).then_some(document.id)
            ));
        }
        let text = match self.read_if_present(path) {
            RepositoryFileRead::Text(text) => text,
            RepositoryFileRead::NoFile => return Ok(Ok(None)),
            RepositoryFileRead::Unreadable(unavailability) => return Ok(Err(unavailability)),
        };
        self.project
            .add_referenced_document(
                path,
                text,
                DocumentKind::Workflow,
                DocumentRole::ReusableWorkflowReferencedByUses { caller },
            )
            .map(|document| Ok(Some(document)))
            .map_err(|error| self.project_error(path, error))
    }

    fn remote_action(
        &mut self,
        directory: RemoteActionDirectory,
        caller: StepReference,
    ) -> Result<RemoteOutcome<ActionId>, ResolutionError> {
        if let Some(outcome) = self.remote_actions.get(&directory) {
            return Ok(outcome.clone());
        }
        let outcome = self.fetch_remote_action(&directory, caller)?;
        self.remote_actions.insert(directory, outcome.clone());
        Ok(outcome)
    }

    fn fetch_remote_action(
        &mut self,
        directory: &RemoteActionDirectory,
        caller: StepReference,
    ) -> Result<RemoteOutcome<ActionId>, ResolutionError> {
        let mut declaration = None;
        for name in ACTION_MANIFEST_NAMES {
            let location = RemoteFileLocation {
                revision: directory.revision.clone(),
                path: joined(&directory.directory, name),
            };
            match self.remote.fetch_file(&location) {
                Ok(RemoteFileContent::Found(text)) => {
                    let manifest = self
                        .project
                        .builder_mut()
                        .add_remote_document(
                            location.to_string(),
                            text,
                            DocumentKind::ActionManifest,
                            DocumentRole::ActionReferencedByUses { caller },
                        )
                        .map_err(|error| self.remote_error(&location, error))?;
                    self.remote_documents
                        .insert(manifest, directory.revision.clone());
                    declaration = Some(ActionDeclaration::ManifestFile { manifest });
                    break;
                }
                Ok(RemoteFileContent::NotFound) => {}
                Err(failure) => return Ok(Err(unavailability_of(failure))),
            }
        }
        if declaration.is_none() {
            for name in DOCKERFILE_NAMES {
                let location = RemoteFileLocation {
                    revision: directory.revision.clone(),
                    path: joined(&directory.directory, name),
                };
                match self.remote.fetch_file(&location) {
                    Ok(RemoteFileContent::Found(text)) => {
                        let dockerfile = self
                            .project
                            .builder_mut()
                            .add_source(location.to_string(), text)
                            .map_err(|error| self.remote_error(&location, error))?;
                        declaration =
                            Some(ActionDeclaration::DockerfileWithoutManifest { dockerfile });
                        break;
                    }
                    Ok(RemoteFileContent::NotFound) => {}
                    Err(failure) => return Ok(Err(unavailability_of(failure))),
                }
            }
        }
        let Some(declaration) = declaration else {
            return Ok(Err(ReferenceUnavailability::NothingFoundAtReference));
        };
        let repository = &directory.revision.repository;
        let action = self
            .project
            .builder_mut()
            .add_action(Action {
                identity: ActionIdentity::Repository(RepositoryReference {
                    host: ActionHost::DefaultHost,
                    owner: repository.owner.clone(),
                    repository: repository.name.clone(),
                    subpath: (!directory.directory.is_empty()).then(|| directory.directory.clone()),
                    git_ref: Some(directory.revision.git_ref.clone()),
                }),
                declaration,
            })
            .map_err(|error| ResolutionError::Project {
                path: self.project.root().to_path_buf(),
                error,
            })?;
        Ok(Ok(action))
    }

    fn remote_workflow(
        &mut self,
        location: RemoteFileLocation,
        caller: JobReference,
    ) -> Result<RemoteOutcome<DocumentId>, ResolutionError> {
        if let Some(outcome) = self.remote_workflows.get(&location) {
            return Ok(outcome.clone());
        }
        let outcome = match self.remote.fetch_file(&location) {
            Ok(RemoteFileContent::Found(text)) => {
                let workflow = self
                    .project
                    .builder_mut()
                    .add_remote_document(
                        location.to_string(),
                        text,
                        DocumentKind::Workflow,
                        DocumentRole::ReusableWorkflowReferencedByUses { caller },
                    )
                    .map_err(|error| self.remote_error(&location, error))?;
                self.remote_documents
                    .insert(workflow, location.revision.clone());
                Ok(workflow)
            }
            Ok(RemoteFileContent::NotFound) => {
                Err(ReferenceUnavailability::NothingFoundAtReference)
            }
            Err(failure) => Err(unavailability_of(failure)),
        };
        self.remote_workflows.insert(location, outcome.clone());
        Ok(outcome)
    }

    fn container_action(&mut self, image: &str) -> RemoteOutcome<ActionId> {
        if let Some(action) = self.container_actions.get(image) {
            return Ok(*action);
        }
        let action = self
            .project
            .builder_mut()
            .add_action(Action {
                identity: ActionIdentity::ContainerImage {
                    image: image.to_owned(),
                },
                declaration: ActionDeclaration::ContainerImageInUses {
                    image: image.to_owned(),
                },
            })
            .map_err(|error| ReferenceUnavailability::RetrievalFailed {
                detail: error.to_string(),
            })?;
        self.container_actions.insert(image.to_owned(), action);
        Ok(action)
    }

    fn read_if_present(&self, repository_path: &str) -> RepositoryFileRead {
        match self
            .file_system
            .read_text_file(&self.project.file_location(repository_path))
        {
            Ok(text) => RepositoryFileRead::Text(text),
            Err(error) => match error.failure {
                FileSystemFailure::Io(
                    io::ErrorKind::NotFound
                    | io::ErrorKind::IsADirectory
                    | io::ErrorKind::NotADirectory
                    | io::ErrorKind::InvalidInput
                    | io::ErrorKind::InvalidFilename,
                ) => RepositoryFileRead::NoFile,
                FileSystemFailure::Io(_)
                | FileSystemFailure::TextIsNotUtf8
                | FileSystemFailure::EntryNameIsNotUtf8 => {
                    RepositoryFileRead::Unreadable(ReferenceUnavailability::RetrievalFailed {
                        detail: error.to_string(),
                    })
                }
            },
        }
    }

    fn project_error(&self, repository_path: &str, error: ProjectBuilderError) -> ResolutionError {
        ResolutionError::Project {
            path: self.project.file_location(repository_path),
            error,
        }
    }

    fn remote_error(
        &self,
        location: &RemoteFileLocation,
        error: ProjectBuilderError,
    ) -> ResolutionError {
        ResolutionError::Project {
            path: PathBuf::from(location.to_string()),
            error,
        }
    }
}

fn remote_action_directory(
    reference: &RepositoryReference,
) -> RemoteOutcome<Option<RemoteActionDirectory>> {
    let ActionHost::DefaultHost = reference.host else {
        return Err(ReferenceUnavailability::HostNotSupported);
    };
    let Some(git_ref) = &reference.git_ref else {
        return Ok(None);
    };
    let Some(directory) = repository_path(reference.subpath.as_deref().unwrap_or_default()) else {
        return Ok(None);
    };
    Ok(Some(RemoteActionDirectory {
        revision: RemoteRevision {
            repository: RemoteRepository {
                host: RemoteRepositoryHost::GitHubDotCom,
                owner: reference.owner.clone(),
                name: reference.repository.clone(),
            },
            git_ref: git_ref.clone(),
        },
        directory,
    }))
}

fn unavailability_of(failure: RemoteRetrievalFailure) -> ReferenceUnavailability {
    match failure {
        RemoteRetrievalFailure::NotCachedWhileOffline => {
            ReferenceUnavailability::NotCachedWhileOffline
        }
        other => ReferenceUnavailability::RetrievalFailed {
            detail: other.to_string(),
        },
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
