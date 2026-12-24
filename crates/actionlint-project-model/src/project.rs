use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;

use actionlint_diagnostic::{Completeness, Location};
use actionlint_source_text::{ByteOffset, SourceId, SourceText, SourceTextTooLarge, Span};
use actionlint_workflow_documents::file_dialects::file_dialect;
use actionlint_workflow_documents::lowering::{
    LoweringProblem, lower_action_manifest, lower_workflow,
};
use actionlint_workflow_documents::model::{ActionManifest, Document, DocumentKind};
use actionlint_workflow_documents::template_tree::{
    TemplateProblem, TemplateProblemKind, read_template_tree,
};
use actionlint_yaml_syntax::{
    Node, NodeKind, OmissionReason, YamlStream, YamlSyntaxProblem, parse_yaml,
};

use crate::actions::{Action, ActionDeclaration, ActionId};
use crate::documents::{
    DocumentId, DocumentLayout, DocumentOrigin, DocumentProblems, DocumentRole, ProjectDocument,
    first_yaml_problem_that_github_rejects,
};
use crate::repository_files::{
    RepositoryFileMode, RepositoryFileModes, RepositoryFileScope, RepositoryPathPresence,
    UnknownRepositoryPathPresence,
};
use crate::runner_inventory_and_support_lifecycle::{CalendarDate, RunnerInventory};
use crate::unavailable_references::{CachedAnswerAfterRefetchFailure, UnavailableReference};
use crate::uses_sites::{InvocationKind, UsesResolution, UsesSite, UsesSiteId, uses_sites_of};
use crate::workflow_names::{DeclaredWorkflowName, WorkflowNameDeclaration, WorkflowNameInventory};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Project {
    documents: Vec<ProjectDocument>,
    other_sources: Vec<SourceText>,
    actions: Vec<Action>,
    uses_resolutions: BTreeMap<UsesSiteId, UsesResolution>,
    resolved_commits: BTreeMap<UsesSiteId, String>,
    unavailable_references: Vec<UnavailableReference>,
    cached_answers_after_refetch_failure: BTreeSet<CachedAnswerAfterRefetchFailure>,
    repository_files: BTreeMap<String, RepositoryFileMode>,
    repository_file_scope: RepositoryFileScope,
    repository_file_modes: RepositoryFileModes,
    repository_path_presences: BTreeMap<String, RepositoryPathPresence>,
    document_repository_paths: BTreeMap<DocumentId, String>,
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

    pub fn resolved_commit(&self, site: UsesSiteId) -> Option<&str> {
        self.resolved_commits.get(&site).map(String::as_str)
    }

    pub fn unavailable_reference(&self, site: UsesSiteId) -> Option<&UnavailableReference> {
        self.unavailable_references
            .iter()
            .find(|unavailable| unavailable.site == site)
    }

    pub fn uses_sites(&self) -> Vec<UsesSite<'_>> {
        self.documents.iter().flat_map(uses_sites_of).collect()
    }

    pub fn uses_site(&self, id: UsesSiteId) -> Option<UsesSite<'_>> {
        self.document(id.document)
            .into_iter()
            .flat_map(uses_sites_of)
            .find(|site| site.id == id)
    }

    pub fn unavailable_references(&self) -> &[UnavailableReference] {
        &self.unavailable_references
    }

    pub fn cached_answers_after_refetch_failure(
        &self,
    ) -> impl Iterator<Item = &CachedAnswerAfterRefetchFailure> {
        self.cached_answers_after_refetch_failure.iter()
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
        name: impl Into<String>,
        text: impl Into<String>,
        kind: DocumentKind,
        role: DocumentRole,
    ) -> Result<DocumentId, ProjectBuilderError> {
        self.add_document_from(name, text, kind, role, DocumentOrigin::RemoteRepositoryFile)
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
        let document = parse_and_lower(source, kind, role, origin);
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
        commit: impl Into<String>,
    ) -> Result<(), ProjectBuilderError> {
        self.require_uses_site(site)?;
        self.project.resolved_commits.insert(site, commit.into());
        Ok(())
    }

    pub fn record_unavailable_reference(
        &mut self,
        unavailable: UnavailableReference,
    ) -> Result<(), ProjectBuilderError> {
        self.require_uses_site(unavailable.site)?;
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
            .insert(cached_answer);
        Ok(())
    }

    fn require_uses_site(&self, site: UsesSiteId) -> Result<(), ProjectBuilderError> {
        let known_site = self
            .project
            .uses_sites()
            .iter()
            .any(|known| known.id == site);
        if known_site {
            Ok(())
        } else {
            Err(ProjectBuilderError::UnknownUsesSite(site))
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
        let document = parse_and_lower(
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

fn parse_and_lower(
    source: SourceText,
    kind: DocumentKind,
    role: DocumentRole,
    origin: DocumentOrigin,
) -> ProjectDocument {
    let stream = parse_yaml(&source);
    let read_syntax_problems = yaml_syntax_problems_that_github_reads(&stream, kind);
    let mut problems = DocumentProblems {
        yaml_syntax_problems: read_syntax_problems.clone(),
        template_problems: Vec::new(),
        lowering_problems: Vec::new(),
        completeness: stream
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
            .fold(Completeness::complete(), Completeness::combined_with),
    };
    if let Some(rejected) = first_yaml_problem_that_github_rejects(&read_syntax_problems, kind) {
        problems.yaml_syntax_problems = vec![rejected.clone()];
        let layout = DocumentLayout {
            comments: stream.comments.clone(),
            multi_line_scalars: Vec::new(),
        };
        return ProjectDocument::new(source, kind, role, origin, None, problems, layout);
    }
    let Some(yaml_document) = stream.documents.first() else {
        problems.lowering_problems = vec![LoweringProblem::source_without_yaml_document()];
        let layout = DocumentLayout {
            comments: stream.comments.clone(),
            multi_line_scalars: Vec::new(),
        };
        return ProjectDocument::new(source, kind, role, origin, None, problems, layout);
    };
    let mut multi_line_scalars = Vec::new();
    collect_multi_line_scalars(&source, &yaml_document.root, &mut multi_line_scalars);
    let layout = DocumentLayout {
        comments: stream.comments.clone(),
        multi_line_scalars,
    };
    let template = read_template_tree(
        yaml_document,
        file_dialect(kind).template_nesting_depth_limit.value,
    );
    problems.template_problems = template.problems.clone();
    if kind == DocumentKind::Workflow
        && let Some(recursive) = first_recursive_alias(&template.problems)
    {
        problems.yaml_syntax_problems = Vec::new();
        problems.template_problems = vec![recursive.clone()];
        return ProjectDocument::new(source, kind, role, origin, None, problems, layout);
    }
    if let Some(limit) = runner_yaml_event_limit_problem(&template.problems) {
        problems.yaml_syntax_problems = Vec::new();
        problems.template_problems = vec![limit.clone()];
        return ProjectDocument::new(source, kind, role, origin, None, problems, layout);
    }
    let model = match kind {
        DocumentKind::Workflow => {
            let lowered = lower_workflow(&template, &stream.syntax_problems);
            problems.lowering_problems = lowered.problems;
            lowered.value.map(Document::WorkflowFile)
        }
        DocumentKind::ActionManifest => {
            let lowered = lower_action_manifest(&template);
            problems.lowering_problems = lowered.problems;
            lowered.value.map(Document::ActionManifestFile)
        }
    };
    problems
        .lowering_problems
        .extend(LoweringProblem::additional_yaml_documents(&stream, kind));
    ProjectDocument::new(source, kind, role, origin, model, problems, layout)
}

/// GitHub reads the first document of a workflow file and ignores the later ones.
///
/// ```yaml
/// jobs:
///   probe:
///     runs-on: ubuntu-slim
///     steps:
///       - run: echo ok
/// ---
/// foo: [unclosed
/// ```
///
/// The run started. GitHub rejected the same `foo: [unclosed` inside the first document at load.
fn yaml_syntax_problems_that_github_reads(
    stream: &YamlStream,
    kind: DocumentKind,
) -> Vec<YamlSyntaxProblem> {
    let start_of_the_second_document = match (kind, stream.documents.get(1)) {
        (DocumentKind::Workflow, Some(second)) => second.span.start(),
        (DocumentKind::Workflow, None) | (DocumentKind::ActionManifest, _) => {
            return stream.syntax_problems.clone();
        }
    };
    stream
        .syntax_problems
        .iter()
        .filter(|problem| problem.span.start() < start_of_the_second_document)
        .cloned()
        .collect()
}

/// YamlDotNet defines an anchor when its node ends, so an alias inside that node names an anchor
/// that does not exist yet, and the reader stops there with its first error.
/// GitHub rejects a file whose YAML events pass the runner limit and reads nothing past it.
fn runner_yaml_event_limit_problem(problems: &[TemplateProblem]) -> Option<&TemplateProblem> {
    problems.iter().find(|problem| {
        matches!(
            problem.kind,
            TemplateProblemKind::RunnerYamlEventLimitExceeded { .. }
        )
    })
}

fn first_recursive_alias(problems: &[TemplateProblem]) -> Option<&TemplateProblem> {
    problems
        .iter()
        .filter(|problem| matches!(problem.kind, TemplateProblemKind::RecursiveAlias { .. }))
        .min_by_key(|problem| problem.span.start())
}

fn collect_multi_line_scalars(source: &SourceText, node: &Node, spans: &mut Vec<Span>) {
    match &node.kind {
        NodeKind::Scalar(_) => {
            if source
                .slice(node.span)
                .is_some_and(|text| text.contains('\n'))
            {
                spans.push(node.span);
            }
        }
        NodeKind::Sequence(sequence) => {
            for item in &sequence.items {
                collect_multi_line_scalars(source, item, spans);
            }
        }
        NodeKind::Mapping(mapping) => {
            for entry in &mapping.entries {
                collect_multi_line_scalars(source, &entry.key, spans);
                collect_multi_line_scalars(source, &entry.value, spans);
            }
        }
        NodeKind::Alias(_) | NodeKind::Omitted(_) => {}
    }
}
