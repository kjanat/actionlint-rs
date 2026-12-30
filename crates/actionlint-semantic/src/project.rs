use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;

use actionlint_diagnostics::Completeness;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::SourceTextTooLarge;
use actionlint_diagnostics::source_text::Span;
use actionlint_workflow::document_reading::read_document;
use actionlint_workflow::model::ActionManifest;
use actionlint_workflow::model::DocumentKind;
use actionlint_yaml::MAXIMUM_NODES_ADDED_BY_ALIASES;
use actionlint_yaml::MAXIMUM_SOURCE_BYTES_ADDED_BY_ALIASES;
use actionlint_yaml::OmissionReason;

use crate::actions::Action;
use crate::actions::ActionDeclaration;
use crate::actions::ActionId;
use crate::documents::DocumentId;
use crate::documents::DocumentLayout;
use crate::documents::DocumentOrigin;
use crate::documents::DocumentProblems;
use crate::documents::DocumentRole;
use crate::documents::ProjectDocument;
use crate::remote::CommitId;
use crate::remote::RemoteFileLocation;
use crate::remote::RemoteRevision;
use crate::repository_files::RepositoryFileMode;
use crate::repository_files::RepositoryFileModes;
use crate::repository_files::RepositoryFileScope;
use crate::repository_files::RepositoryPathPresence;
use crate::repository_files::UnknownRepositoryPathPresence;
use crate::unavailable::CachedAnswerAfterRefetchFailure;
use crate::unavailable::UnavailableReference;
use crate::uses_sites::InvocationKind;
use crate::uses_sites::UsesResolution;
use crate::uses_sites::UsesSite;
use crate::uses_sites::UsesSiteId;
use crate::uses_sites::uses_sites_of;
use crate::workflow_names::DeclaredWorkflowName;
use crate::workflow_names::WorkflowNameDeclaration;
use crate::workflow_names::WorkflowNameInventory;
use actionlint_github::runners::CalendarDate;
use actionlint_github::runners::RunnerInventory;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Project {
    documents: Vec<ProjectDocument>,
    other_sources: Vec<SourceText>,
    actions: Vec<Action>,
    uses_resolutions: BTreeMap<UsesSiteId, UsesResolution>,
    resolved_commits: BTreeMap<UsesSiteId, CommitId>,
    unavailable_references: Vec<UnavailableReference>,
    /// The positions of the unavailable references of each site.
    unavailable_references_by_site: BTreeMap<UsesSiteId, Vec<usize>>,
    cached_answers_after_refetch_failure:
        BTreeMap<UsesSiteId, BTreeSet<CachedAnswerAfterRefetchFailure>>,
    repository_files: BTreeMap<String, RepositoryFileMode>,
    repository_file_scope: RepositoryFileScope,
    repository_file_modes: RepositoryFileModes,
    repository_path_presences: BTreeMap<String, RepositoryPathPresence>,
    document_repository_paths: BTreeMap<DocumentId, String>,
    remote_document_revisions: BTreeMap<DocumentId, RemoteRevision>,
    local_action_sources: BTreeMap<String, String>,
    workflow_name_inventory: WorkflowNameInventory,
    assessment_date: Option<CalendarDate>,
    runner_provider: RunnerProvider,
    documents_reached_only_through_calls: BTreeSet<DocumentId>,
}

/// The source that tells which runners a `runs-on` selects, as the runner providers of the Go
/// implementation do: the GitHub labels, or an inventory of the runners of one scope.
///
/// - [`provider.go`, line 15][github-provider]
/// - [`snapshot.go`, line 15][snapshot-provider]
///
/// [github-provider]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/runners/provider.go#L15
/// [snapshot-provider]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/runners/snapshot.go#L15
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RunnerProvider {
    #[default]
    GitHubRunnerLabels,
    RunnerInventory(RunnerInventory),
}

impl Project {
    pub fn documents(&self) -> &[ProjectDocument] {
        &self.documents
    }

    pub fn document(&self, id: DocumentId) -> Option<&ProjectDocument> {
        self.documents.iter().find(|document| document.id() == id)
    }

    pub fn source(&self, id: SourceId) -> Option<&SourceText> {
        self.documents
            .iter()
            .map(ProjectDocument::source)
            .chain(self.other_sources.iter())
            .find(|source| source.id() == id)
    }

    pub fn action(&self, id: ActionId) -> Option<&Action> {
        self.actions.get(id.index())
    }

    pub fn uses_resolution(&self, site: UsesSiteId) -> Option<UsesResolution> {
        self.uses_resolutions.get(&site).copied()
    }

    pub fn resolved_commit(&self, site: UsesSiteId) -> Option<&CommitId> {
        self.resolved_commits.get(&site)
    }

    /// Pin only a ref whose action or workflow loaded at a current commit.
    pub fn commit_for_pin(&self, site: UsesSiteId) -> Option<&CommitId> {
        if !matches!(
            self.uses_resolution(site),
            Some(UsesResolution::Action(_) | UsesResolution::ReusableWorkflow(_))
        ) || self
            .cached_answers_after_refetch_failure
            .contains_key(&site)
        {
            return None;
        }
        self.resolved_commit(site)
    }

    pub fn unavailable_reference(&self, site: UsesSiteId) -> Option<&UnavailableReference> {
        self.unavailable_references
            .get(*self.unavailable_references_by_site.get(&site)?.first()?)
    }

    /// The unavailable references of these sites, in the order in which they were recorded.
    pub(crate) fn unavailable_references_of_sites(
        &self,
        sites: impl IntoIterator<Item = UsesSiteId>,
    ) -> Vec<&UnavailableReference> {
        let positions: BTreeSet<usize> = sites
            .into_iter()
            .filter_map(|site| self.unavailable_references_by_site.get(&site))
            .flatten()
            .copied()
            .collect();
        positions
            .into_iter()
            .filter_map(|position| self.unavailable_references.get(position))
            .collect()
    }

    pub fn uses_sites(&self) -> Vec<UsesSite<'_>> {
        self.documents.iter().flat_map(uses_sites_of).collect()
    }

    pub fn uses_site(&self, id: UsesSiteId) -> Option<UsesSite<'_>> {
        self.document(id.document)
            .and_then(|document| document.uses_site(id))
    }

    pub fn unavailable_references(&self) -> &[UnavailableReference] {
        &self.unavailable_references
    }

    pub fn cached_answers_after_refetch_failure(
        &self,
    ) -> impl Iterator<Item = &CachedAnswerAfterRefetchFailure> {
        self.cached_answers_after_refetch_failure.values().flatten()
    }

    pub fn repository_file_mode(&self, path: &str) -> Option<RepositoryFileMode> {
        self.repository_files.get(path).copied()
    }

    pub fn repository_file_scope(&self) -> RepositoryFileScope {
        self.repository_file_scope
    }

    pub fn repository_file_modes(&self) -> RepositoryFileModes {
        self.repository_file_modes
    }

    pub fn repository_path_presence(&self, path: &str) -> RepositoryPathPresence {
        self.repository_path_presences.get(path).cloned().unwrap_or(
            RepositoryPathPresence::Unknown(UnknownRepositoryPathPresence::NotInspected),
        )
    }

    pub fn document_repository_path(&self, document: DocumentId) -> Option<&str> {
        self.document_repository_paths
            .get(&document)
            .map(String::as_str)
    }

    /// The repository and the ref that a remote document was read from.
    pub fn remote_document_revision(&self, document: DocumentId) -> Option<&RemoteRevision> {
        self.remote_document_revisions.get(&document)
    }

    pub fn local_action_source(&self, action_directory: &str) -> Option<&str> {
        self.local_action_sources
            .get(action_directory)
            .map(String::as_str)
    }

    pub fn local_action_directories_matching_without_case(
        &self,
        action_directory: &str,
    ) -> Vec<&str> {
        self.local_action_sources
            .keys()
            .filter(|mapped| mapped.eq_ignore_ascii_case(action_directory))
            .map(String::as_str)
            .collect()
    }

    pub fn workflow_name_inventory(&self) -> &WorkflowNameInventory {
        &self.workflow_name_inventory
    }

    pub fn assessment_date(&self) -> Option<CalendarDate> {
        self.assessment_date
    }

    pub fn runner_provider(&self) -> &RunnerProvider {
        &self.runner_provider
    }

    pub fn is_reached_only_through_calls(&self, document: DocumentId) -> bool {
        self.documents_reached_only_through_calls
            .contains(&document)
    }

    /// The project workflow files that resolution loaded for a call and that no requested path
    /// names.
    pub fn workflows_reached_only_through_calls(&self) -> BTreeSet<DocumentId> {
        self.documents
            .iter()
            .filter(|document| {
                document.kind() == DocumentKind::Workflow
                    && document.origin() == DocumentOrigin::ProjectFile
                    && self.is_reached_only_through_calls(document.id())
            })
            .map(ProjectDocument::id)
            .collect()
    }

    /// The parsed `action.yml` of an action.
    ///
    /// `None` for an action without `action.yml` (a bare `Dockerfile` or a `docker://` image)
    /// and for an `action.yml` that failed to parse.
    pub fn manifest_of_action(&self, action: &Action) -> Option<&ActionManifest> {
        match &action.declaration {
            ActionDeclaration::ManifestFile { manifest } => self
                .document(*manifest)
                .and_then(ProjectDocument::action_manifest),
            ActionDeclaration::DockerfileWithoutManifest { .. }
            | ActionDeclaration::ContainerImageInUses { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectBuilderError {
    SourceTextTooLarge(SourceTextTooLarge),
    TooManySources,
    UnknownDocument(DocumentId),
    ManifestDeclarationIsNotAnActionManifest(DocumentId),
    UnknownAction(ActionId),
    UnknownUsesSite(UsesSiteId),
}

impl fmt::Display for ProjectBuilderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SourceTextTooLarge(error) => error.fmt(formatter),
            Self::TooManySources => {
                formatter.write_str("the project has more sources than u32 ids")
            }
            Self::UnknownDocument(document) => write!(
                formatter,
                "source {} is not a document of the project",
                document.source().index()
            ),
            Self::ManifestDeclarationIsNotAnActionManifest(document) => write!(
                formatter,
                "source {} is not an action manifest",
                document.source().index()
            ),
            Self::UnknownAction(_) => formatter.write_str("the action is not part of the project"),
            Self::UnknownUsesSite(site) => write!(
                formatter,
                "source {} has no uses value of a {} with occurrence index {}",
                site.document.source().index(),
                match site.invocation {
                    InvocationKind::StepCallsAction => "step",
                    InvocationKind::JobCallsReusableWorkflow => "job",
                },
                site.occurrence.value()
            ),
        }
    }
}

impl Error for ProjectBuilderError {}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProjectBuilder {
    project: Project,
}

impl ProjectBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_document(
        &mut self,
        name: impl Into<String>,
        text: impl Into<String>,
        kind: DocumentKind,
        role: DocumentRole,
    ) -> Result<DocumentId, ProjectBuilderError> {
        self.add_document_from(name, text, kind, role, DocumentOrigin::ProjectFile)
    }

    pub fn add_remote_document(
        &mut self,
        location: &RemoteFileLocation,
        text: impl Into<String>,
        kind: DocumentKind,
        role: DocumentRole,
    ) -> Result<DocumentId, ProjectBuilderError> {
        let document = self.add_document_from(
            location.to_string(),
            text,
            kind,
            role,
            DocumentOrigin::RemoteRepositoryFile,
        )?;
        self.project
            .remote_document_revisions
            .insert(document, location.revision.clone());
        Ok(document)
    }

    fn add_document_from(
        &mut self,
        name: impl Into<String>,
        text: impl Into<String>,
        kind: DocumentKind,
        role: DocumentRole,
        origin: DocumentOrigin,
    ) -> Result<DocumentId, ProjectBuilderError> {
        let source = SourceText::new(self.next_source_id()?, name, text)
            .map_err(ProjectBuilderError::SourceTextTooLarge)?;
        let document = load_project_document(source, kind, role, origin);
        let id = document.id();
        self.project.documents.push(document);
        Ok(id)
    }

    pub fn add_source(
        &mut self,
        name: impl Into<String>,
        text: impl Into<String>,
    ) -> Result<SourceId, ProjectBuilderError> {
        let source = SourceText::new(self.next_source_id()?, name, text)
            .map_err(ProjectBuilderError::SourceTextTooLarge)?;
        let id = source.id();
        self.project.other_sources.push(source);
        Ok(id)
    }

    pub fn add_action(&mut self, action: Action) -> Result<ActionId, ProjectBuilderError> {
        if let ActionDeclaration::ManifestFile { manifest } = &action.declaration {
            let document = self
                .project
                .document(*manifest)
                .ok_or(ProjectBuilderError::UnknownDocument(*manifest))?;
            if document.kind() != DocumentKind::ActionManifest {
                return Err(
                    ProjectBuilderError::ManifestDeclarationIsNotAnActionManifest(*manifest),
                );
            }
        }
        self.project.actions.push(action);
        Ok(ActionId::new(self.project.actions.len() - 1))
    }

    pub fn uses_sites(&self) -> Vec<UsesSite<'_>> {
        self.project.uses_sites()
    }

    pub fn resolve_uses(
        &mut self,
        site: UsesSiteId,
        resolution: UsesResolution,
    ) -> Result<(), ProjectBuilderError> {
        self.require_uses_site(site)?;
        match resolution {
            UsesResolution::Action(action) if self.project.action(action).is_none() => {
                return Err(ProjectBuilderError::UnknownAction(action));
            }
            UsesResolution::ReusableWorkflow(document)
                if self.project.document(document).is_none() =>
            {
                return Err(ProjectBuilderError::UnknownDocument(document));
            }
            UsesResolution::Action(_)
            | UsesResolution::ReusableWorkflow(_)
            | UsesResolution::LocalWorkflowFileMissing
            | UsesResolution::DependsOnCallerCheckout => {}
        }
        self.project.uses_resolutions.insert(site, resolution);
        Ok(())
    }

    pub fn record_resolved_commit(
        &mut self,
        site: UsesSiteId,
        commit: CommitId,
    ) -> Result<(), ProjectBuilderError> {
        self.require_uses_site(site)?;
        self.project.resolved_commits.insert(site, commit);
        Ok(())
    }

    pub fn record_unavailable_reference(
        &mut self,
        unavailable: UnavailableReference,
    ) -> Result<(), ProjectBuilderError> {
        self.require_uses_site(unavailable.site)?;
        let position = self.project.unavailable_references.len();
        self.project
            .unavailable_references_by_site
            .entry(unavailable.site)
            .or_default()
            .push(position);
        self.project.unavailable_references.push(unavailable);
        Ok(())
    }

    pub fn record_cached_answer_after_refetch_failure(
        &mut self,
        cached_answer: CachedAnswerAfterRefetchFailure,
    ) -> Result<(), ProjectBuilderError> {
        self.require_uses_site(cached_answer.site)?;
        self.project
            .cached_answers_after_refetch_failure
            .entry(cached_answer.site)
            .or_default()
            .insert(cached_answer);
        Ok(())
    }

    fn require_uses_site(&self, site: UsesSiteId) -> Result<(), ProjectBuilderError> {
        match self.project.uses_site(site) {
            Some(_) => Ok(()),
            None => Err(ProjectBuilderError::UnknownUsesSite(site)),
        }
    }

    pub fn record_assessment_date(&mut self, date: CalendarDate) {
        self.project.assessment_date = Some(date);
    }

    pub fn record_runner_provider(&mut self, provider: RunnerProvider) {
        self.project.runner_provider = provider;
    }

    pub fn record_document_reached_only_through_calls(&mut self, document: DocumentId) {
        self.project
            .documents_reached_only_through_calls
            .insert(document);
    }

    pub fn record_repository_file_scope(&mut self, scope: RepositoryFileScope) {
        self.project.repository_file_scope = scope;
    }

    pub fn record_repository_file_modes(&mut self, modes: RepositoryFileModes) {
        self.project.repository_file_modes = modes;
    }

    pub fn repository_file_scope(&self) -> RepositoryFileScope {
        self.project.repository_file_scope
    }

    pub fn add_repository_file(&mut self, path: impl Into<String>, mode: RepositoryFileMode) {
        self.project.repository_files.insert(path.into(), mode);
    }

    pub fn record_repository_path_presence(
        &mut self,
        path: impl Into<String>,
        presence: RepositoryPathPresence,
    ) {
        self.project
            .repository_path_presences
            .insert(path.into(), presence);
    }

    pub fn record_document_repository_path(
        &mut self,
        document: DocumentId,
        path: impl Into<String>,
    ) -> Result<(), ProjectBuilderError> {
        if self.project.document(document).is_none() {
            return Err(ProjectBuilderError::UnknownDocument(document));
        }
        self.project
            .document_repository_paths
            .insert(document, path.into());
        Ok(())
    }

    pub fn remote_document_revision(&self, document: DocumentId) -> Option<&RemoteRevision> {
        self.project.remote_document_revision(document)
    }

    pub fn document(&self, id: DocumentId) -> Option<&ProjectDocument> {
        self.project.document(id)
    }

    pub fn record_local_action_source(
        &mut self,
        action_directory: impl Into<String>,
        source_directory: impl Into<String>,
    ) {
        self.project
            .local_action_sources
            .insert(action_directory.into(), source_directory.into());
    }

    pub fn local_action_source(&self, action_directory: &str) -> Option<&str> {
        self.project.local_action_source(action_directory)
    }

    pub fn workflow_name_declaration(
        &mut self,
        repository_path: &str,
        name: impl Into<String>,
        text: impl Into<String>,
    ) -> Result<WorkflowNameDeclaration, ProjectBuilderError> {
        let document = self
            .project
            .document_repository_paths
            .iter()
            .find(|(_, path)| path.as_str() == repository_path)
            .and_then(|(document, _)| self.project.document(*document));
        if let Some(document) = document {
            return Ok(WorkflowNameDeclaration::Read {
                source: document.source().id(),
                name: DeclaredWorkflowName::of_document(document),
            });
        }
        let source = SourceText::new(self.next_source_id()?, name, text)
            .map_err(ProjectBuilderError::SourceTextTooLarge)?;
        let document = load_project_document(
            source,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
            DocumentOrigin::ProjectFile,
        );
        let declaration = WorkflowNameDeclaration::Read {
            source: document.source().id(),
            name: DeclaredWorkflowName::of_document(&document),
        };
        self.project.other_sources.push(document.source().clone());
        Ok(declaration)
    }

    pub fn record_workflow_name_inventory(&mut self, inventory: WorkflowNameInventory) {
        self.project.workflow_name_inventory = inventory;
    }

    pub fn build(self) -> Project {
        self.project
    }

    fn next_source_id(&self) -> Result<SourceId, ProjectBuilderError> {
        let count = self.project.documents.len() + self.project.other_sources.len();
        u32::try_from(count)
            .map(SourceId::new)
            .map_err(|_| ProjectBuilderError::TooManySources)
    }
}

fn incompleteness_reason_text(reason: OmissionReason) -> &'static str {
    match reason {
        OmissionReason::NestingDepthLimitExceeded => {
            "the YAML stream nests deeper than the nesting depth limit"
        }
        OmissionReason::NodeCountLimitExceeded => {
            "the YAML stream has more nodes than the node count limit"
        }
    }
}

fn load_project_document(
    source: SourceText,
    kind: DocumentKind,
    role: DocumentRole,
    origin: DocumentOrigin,
) -> ProjectDocument {
    let reading = read_document(&source, kind);
    let problems = DocumentProblems {
        yaml_syntax_problems: reading.yaml_syntax_problems,
        template_problems: reading.template_problems,
        lowering_problems: reading.lowering_problems,
        completeness: reading
            .yaml_stream
            .reasons_for_incompleteness
            .iter()
            .map(|reason| {
                Completeness::incomplete_at(
                    incompleteness_reason_text(*reason),
                    Location {
                        source: source.id(),
                        span: Span::empty_at(ByteOffset::new(0)),
                    },
                )
            })
            .chain(reading.first_alias_past_expansion_budget.map(|alias| {
                Completeness::incomplete_at(
                    format!(
                        "the YAML aliases add more than {MAXIMUM_NODES_ADDED_BY_ALIASES} nodes or {MAXIMUM_SOURCE_BYTES_ADDED_BY_ALIASES} source bytes"
                    ),
                    Location {
                        source: source.id(),
                        span: alias,
                    },
                )
            }))
            .fold(Completeness::complete(), Completeness::combined_with),
    };
    let layout = DocumentLayout {
        yaml_stream: reading.yaml_stream,
        multi_line_scalars: reading.multi_line_scalars,
    };
    ProjectDocument::new(source, kind, role, origin, reading.model, problems, layout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_lookup_alone_finds_uses_value() {
        let mut builder = ProjectBuilder::new();
        builder
            .add_document(
                ".github/workflows/ci.yml",
                include_str!("fixtures/calls-of-an-action-and-a-workflow-workflow.yml"),
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        let sites: Vec<UsesSiteId> = builder.uses_sites().iter().map(|site| site.id).collect();
        let required = |builder: &ProjectBuilder| -> Vec<_> {
            sites
                .iter()
                .map(|site| builder.require_uses_site(*site))
                .collect()
        };
        similar_asserts::assert_eq!(actual: required(&builder), expected: vec![Ok(()), Ok(())]);
        builder.project.documents = builder
            .project
            .documents
            .into_iter()
            .map(ProjectDocument::with_empty_step_and_job_lookups)
            .collect();
        similar_asserts::assert_eq!(
            actual: required(&builder),
            expected: sites
                .iter()
                .map(|site| Err(ProjectBuilderError::UnknownUsesSite(*site)))
                .collect::<Vec<_>>()
        );
    }
}
