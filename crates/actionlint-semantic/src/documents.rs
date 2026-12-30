use actionlint_diagnostics::Completeness;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use actionlint_workflow::document_reading::TemplateProblem;
use actionlint_workflow::document_reading::first_yaml_syntax_problem_that_github_rejects;
use actionlint_workflow::lowering::LoweringProblem;
use actionlint_workflow::lowering::LoweringProblemKind;
use actionlint_workflow::model::ActionManifest;
use actionlint_workflow::model::AliasUseSite;
use actionlint_workflow::model::Document;
use actionlint_workflow::model::DocumentKind;
use actionlint_workflow::model::Workflow;
use actionlint_yaml::YamlStream;
use actionlint_yaml::YamlSyntaxProblem;

use crate::checkouts::CheckoutSteps;
use crate::lazy::ReadWhenAsked;
use crate::lookup::StepAndJobLookup;
use crate::lookup::StepPathsAndCalls;
use crate::problems::ProblemLookup;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentLayout {
    pub yaml_stream: YamlStream,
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
    problem_lookup: ProblemLookup,
    layout: DocumentLayout,
    step_paths_and_calls: ReadWhenAsked<StepPathsAndCalls>,
    step_and_job_lookup: ReadWhenAsked<StepAndJobLookup>,
    checkout_steps: ReadWhenAsked<CheckoutSteps>,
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
            problem_lookup: ProblemLookup::of(&problems),
            problems,
            layout,
            step_paths_and_calls: ReadWhenAsked::default(),
            step_and_job_lookup: ReadWhenAsked::default(),
            checkout_steps: ReadWhenAsked::default(),
        }
    }

    /// This document with lookups that find nothing, for a test of what reads the lookups alone.
    #[cfg(test)]
    pub(crate) fn with_empty_step_and_job_lookups(self) -> Self {
        Self {
            step_paths_and_calls: ReadWhenAsked::already_read(StepPathsAndCalls::default()),
            step_and_job_lookup: ReadWhenAsked::already_read(StepAndJobLookup::default()),
            ..self
        }
    }

    /// Whether something asked for the step paths, the other lookups of steps and jobs, and the
    /// checkout steps.
    #[cfg(test)]
    pub(crate) fn lookups_with_readings(&self) -> [bool; 3] {
        [
            self.step_paths_and_calls.has_reading(),
            self.step_and_job_lookup.has_reading(),
            self.checkout_steps.has_reading(),
        ]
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

    pub fn alias_uses(&self) -> &[AliasUseSite] {
        match self.model() {
            Some(Document::WorkflowFile(workflow)) => &workflow.alias_uses,
            Some(Document::ActionManifestFile(manifest)) => &manifest.alias_uses,
            None => &[],
        }
    }

    /// Editing an anchor changes every occurrence of its value, including aliases in other fields.
    pub fn shares_text_with_alias(&self, span: Span) -> bool {
        self.alias_uses()
            .iter()
            .any(|site| site.anchored_node.contains_span(span) || span.contains_span(site.alias))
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
        first_yaml_syntax_problem_that_github_rejects(
            &self.problems.yaml_syntax_problems,
            self.kind,
        )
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

    pub(crate) fn problem_lookup(&self) -> &ProblemLookup {
        &self.problem_lookup
    }

    pub(crate) fn step_paths_and_calls(&self) -> &StepPathsAndCalls {
        self.step_paths_and_calls
            .get_or_read(|| StepPathsAndCalls::of(self))
    }

    pub(crate) fn step_and_job_lookup(&self) -> &StepAndJobLookup {
        self.step_and_job_lookup
            .get_or_read(|| StepAndJobLookup::of(self))
    }

    pub(crate) fn checkout_steps(&self) -> &CheckoutSteps {
        self.checkout_steps.get_or_read(|| CheckoutSteps::of(self))
    }
}
