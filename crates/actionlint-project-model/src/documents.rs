use actionlint_diagnostic::Completeness;
use actionlint_source_text::{SourceId, SourceText, Span};
use actionlint_workflow_documents::lowering::{LoweringProblem, LoweringProblemKind};
use actionlint_workflow_documents::model::{ActionManifest, Document, DocumentKind, Workflow};
use actionlint_workflow_documents::template_tree::TemplateProblem;
use actionlint_yaml_syntax::{
    Comment, GithubYamlVerdict, YamlSyntaxProblem, YamlSyntaxProblemKind,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DocumentId(SourceId);

impl DocumentId {
    pub(crate) fn new(source: SourceId) -> Self {
        Self(source)
    }

    pub fn source(self) -> SourceId {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StepReference {
    pub document: DocumentId,
    pub step_span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct JobReference {
    pub document: DocumentId,
    pub job_span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DocumentRole {
    WorkflowInWorkflowsDirectory,
    ActionReferencedByUses,
    ReusableWorkflowReferencedByUses,
    ActionManifestByFileName,
    DeclaredByCaller(DocumentKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DocumentOrigin {
    ProjectFile,
    RemoteRepositoryFile,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DocumentProblems {
    pub yaml_syntax_problems: Vec<YamlSyntaxProblem>,
    pub template_problems: Vec<TemplateProblem>,
    pub lowering_problems: Vec<LoweringProblem>,
    pub completeness: Completeness,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DocumentLayout {
    pub comments: Vec<Comment>,
    pub multi_line_scalars: Vec<Span>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectDocument {
    id: DocumentId,
    source: SourceText,
    kind: DocumentKind,
    role: DocumentRole,
    origin: DocumentOrigin,
    model: Option<Document>,
    problems: DocumentProblems,
    layout: DocumentLayout,
}

impl ProjectDocument {
    pub(crate) fn new(
        source: SourceText,
        kind: DocumentKind,
        role: DocumentRole,
        origin: DocumentOrigin,
        model: Option<Document>,
        problems: DocumentProblems,
        layout: DocumentLayout,
    ) -> Self {
        Self {
            id: DocumentId::new(source.id()),
            source,
            kind,
            role,
            origin,
            model,
            problems,
            layout,
        }
    }

    pub fn id(&self) -> DocumentId {
        self.id
    }

    pub fn source(&self) -> &SourceText {
        &self.source
    }

    pub fn kind(&self) -> DocumentKind {
        self.kind
    }

    pub fn role(&self) -> DocumentRole {
        self.role
    }

    pub fn origin(&self) -> DocumentOrigin {
        self.origin
    }

    pub fn model(&self) -> Option<&Document> {
        self.model.as_ref()
    }

    pub fn workflow(&self) -> Option<&Workflow> {
        match &self.model {
            Some(Document::WorkflowFile(workflow)) => Some(workflow),
            Some(Document::ActionManifestFile(_)) | None => None,
        }
    }

    pub fn action_manifest(&self) -> Option<&ActionManifest> {
        match &self.model {
            Some(Document::ActionManifestFile(manifest)) => Some(manifest),
            Some(Document::WorkflowFile(_)) | None => None,
        }
    }

    pub fn problems(&self) -> &DocumentProblems {
        &self.problems
    }

    pub fn first_yaml_syntax_problem_that_github_rejects(&self) -> Option<&YamlSyntaxProblem> {
        first_yaml_problem_that_github_rejects(&self.problems.yaml_syntax_problems, self.kind)
    }

    pub fn holds_a_yaml_document(&self) -> bool {
        !self
            .problems
            .lowering_problems
            .iter()
            .any(|problem| matches!(problem.kind, LoweringProblemKind::NoYamlDocument))
    }

    pub fn layout(&self) -> &DocumentLayout {
        &self.layout
    }
}

/// GitHub stops at the first YAML syntax error of a workflow file. Run 49587896510 rejected a
/// file with "You have an error in your yaml syntax on line 9" and named no later line. The
/// runner reads an action manifest with YamlDotNet, which stops at its first error too.
///
/// The nesting depth limit and the node count limit belong to this linter, and the tree up to
/// such a limit is the tree that GitHub reads.
pub(crate) fn first_yaml_problem_that_github_rejects(
    problems: &[YamlSyntaxProblem],
    kind: DocumentKind,
) -> Option<&YamlSyntaxProblem> {
    problems
        .iter()
        .filter(|problem| {
            !matches!(
                problem.kind,
                YamlSyntaxProblemKind::NestingDepthLimitExceeded { .. }
                    | YamlSyntaxProblemKind::NodeCountLimitExceeded { .. }
            )
        })
        .filter(|problem| match (problem.github_verdict(), kind) {
            (GithubYamlVerdict::RejectsTheFile, _)
            | (
                GithubYamlVerdict::RunnerRejectsAndWorkflowServiceAccepts,
                DocumentKind::ActionManifest,
            ) => true,
            (GithubYamlVerdict::RunnerRejectsAndWorkflowServiceAccepts, DocumentKind::Workflow)
            | (
                GithubYamlVerdict::AcceptsAgainstTheYamlSpecification
                | GithubYamlVerdict::AcceptsLikeTheYamlSpecification,
                _,
            ) => false,
        })
        .min_by_key(|problem| problem.span.start())
}
