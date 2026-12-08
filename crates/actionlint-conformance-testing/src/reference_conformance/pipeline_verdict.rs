use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};

use actionlint_analysis_engine::analyze;
use actionlint_builtin_rules::{
    ConcurrencyGroup, ContainerImage, ContextAvailability, CronSchedule, Events, ExpressionCall,
    ExpressionReference, ExpressionSyntax, Glob, JobId, JobNeedsCheck, Matrix, ParallelSteps,
    Permissions, ReusableWorkflowPath, RunnerLabel, StepId, WorkflowCallInterfaceCheck,
    WorkflowEntryJob,
};
use actionlint_project_model::{DocumentKind, DocumentRole, ProjectBuilder};
use actionlint_rule_api::{InvalidRuleDeclaration, RuleSet};
use actionlint_source_text::{SourceId, SourceText, SourceTextTooLarge, Span};
use actionlint_template_tree::{TemplateDocument, TemplateProblemKind, read_template_tree};
use actionlint_workflow_lowering::{
    AdditionalYamlDocuments, GithubAcceptance, LoweringProblem, LoweringProblemKind,
    lower_action_manifest, lower_workflow,
};
use actionlint_yaml_syntax::{GithubYamlVerdict, YamlSyntaxProblemKind, parse_yaml};
use serde::{Deserialize, Serialize};

use super::reference_cases::{
    ComparisonContract, FixtureLimit, InputKind, ReferenceCase, ReferenceExpectation,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PipelineStage {
    YamlSyntax,
    TemplateReading,
    Lowering,
    ExpressionRules,
    LoadTimeRules,
}

impl PipelineStage {
    const ALL: [Self; 5] = [
        Self::YamlSyntax,
        Self::TemplateReading,
        Self::Lowering,
        Self::ExpressionRules,
        Self::LoadTimeRules,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::YamlSyntax => "yaml-syntax",
            Self::TemplateReading => "template-reading",
            Self::Lowering => "lowering",
            Self::ExpressionRules => "expression-rules",
            Self::LoadTimeRules => "load-time-rules",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RustVerdictError {
    SourceTextTooLarge(SourceTextTooLarge),
    InvalidRuleDeclaration(InvalidRuleDeclaration),
}

// The runner expression parser rejects these when the template is read, at upstream/actions-runner src/Sdk/Expressions/ExpressionParser.cs:146.
const EXPRESSION_PROBLEMS_REJECTED_ON_LOAD: [(&str, &str); 8] = [
    ("expression-syntax", "invalid-syntax"),
    ("expression-syntax", "expression-exceeds-maximum-length"),
    ("expression-reference", "unknown-variable"),
    ("expression-reference", "unknown-function"),
    ("expression-call", "missing-call"),
    ("expression-call", "argument-count"),
    ("context-availability", "unavailable-context"),
    ("context-availability", "unavailable-function"),
];

// Each pair mirrors a rejection of the runner converter in upstream/actions-runner src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs and IdBuilder.cs, or of the workflow parser in upstream/actions-languageservices workflow-parser/src/model/converter.
const RULE_PROBLEMS_REJECTED_ON_LOAD: [(&str, &str); 36] = [
    ("job-id", "invalid-job-id"),
    ("job-id", "reserved-job-id-prefix"),
    ("step-id", "invalid-step-id"),
    ("step-id", "reserved-step-id-prefix"),
    ("step-id", "duplicate-step-id"),
    ("job-needs", "needs-unknown-job"),
    ("job-needs", "needs-dependency-cycle"),
    ("job-needs", "needs-job-that-never-starts"),
    ("workflow-entry-job", "no-job-without-needs"),
    ("matrix", "empty-matrix-vector"),
    ("matrix", "matrix-without-vector"),
    ("matrix", "empty-matrix-include-entry"),
    ("matrix", "empty-matrix-exclude-entry"),
    ("matrix", "unknown-matrix-exclude-key"),
    ("container-image", "service-container-without-image"),
    ("container-image", "job-container-mapping-without-image-key"),
    ("container-image", "empty-image-after-docker-prefix"),
    ("runner-label", "invalid-runner-group-name"),
    (
        "reusable-workflow-path",
        "reusable-workflow-not-a-yaml-file",
    ),
    (
        "reusable-workflow-path",
        "reusable-workflow-outside-workflows-directory",
    ),
    ("glob", "invalid-filter-pattern"),
    ("concurrency-group", "concurrency-group-too-long"),
    ("concurrency-group", "queue-maximum-with-cancel-in-progress"),
    ("cron-schedule", "unknown-time-zone"),
    ("events", "empty-workflows-filter"),
    ("events", "schedule-without-entries"),
    ("permissions", "invalid-permission-level"),
    ("permissions", "unknown-permission-scope"),
    ("parallel-steps", "background-inside-parallel-group"),
    ("parallel-steps", "wait-or-cancel-inside-parallel-group"),
    ("parallel-steps", "nested-parallel-group"),
    ("parallel-steps", "wait-all-set-to-false"),
    ("parallel-steps", "reference-to-reserved-step-id"),
    ("parallel-steps", "step-references-itself"),
    ("parallel-steps", "reference-to-unknown-step"),
    (
        "workflow-call-interface",
        "default-does-not-match-input-type",
    ),
];

fn load_time_rule_set() -> Result<RuleSet, InvalidRuleDeclaration> {
    RuleSet::new()
        .with_rule(ExpressionSyntax)?
        .with_rule(ExpressionReference)?
        .with_rule(ExpressionCall)?
        .with_rule(ContextAvailability)?
        .with_rule(JobId)?
        .with_rule(StepId)?
        .with_rule(JobNeedsCheck)?
        .with_rule(WorkflowEntryJob)?
        .with_rule(Matrix)?
        .with_rule(ContainerImage)?
        .with_rule(RunnerLabel::default())?
        .with_rule(ReusableWorkflowPath)?
        .with_rule(Glob)?
        .with_rule(ConcurrencyGroup)?
        .with_rule(CronSchedule)?
        .with_rule(Events)?
        .with_rule(Permissions)?
        .with_rule(ParallelSteps)?
        .with_rule(WorkflowCallInterfaceCheck)
}

fn rejecting_rule_problems(
    input_kind: InputKind,
    source: &SourceText,
    rules: &RuleSet,
) -> Vec<RejectingProblem> {
    let (kind, role) = match input_kind {
        InputKind::YamlStream => return Vec::new(),
        InputKind::Workflow => (
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        ),
        InputKind::ActionManifest => (
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        ),
    };
    let mut builder = ProjectBuilder::new();
    if builder
        .add_document(source.name(), source.text(), kind, role)
        .is_err()
    {
        return Vec::new();
    }
    analyze(&builder.build(), rules)
        .diagnostics
        .iter()
        .filter_map(|diagnostic| {
            let problem = (diagnostic.rule().as_str(), diagnostic.code().as_str());
            let stage = if EXPRESSION_PROBLEMS_REJECTED_ON_LOAD.contains(&problem) {
                PipelineStage::ExpressionRules
            } else if RULE_PROBLEMS_REJECTED_ON_LOAD.contains(&problem) {
                PipelineStage::LoadTimeRules
            } else {
                return None;
            };
            Some(RejectingProblem::new(
                stage,
                &format!("{}/{}", diagnostic.rule(), diagnostic.code()),
                diagnostic.origin().span,
            ))
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ObservedProblem {
    pub stage: PipelineStage,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MalformedObservedProblem(String);

impl fmt::Display for MalformedObservedProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?}", self.0)
    }
}

impl TryFrom<String> for ObservedProblem {
    type Error = MalformedObservedProblem;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let parsed = text.split_once('/').and_then(|(stage_name, kind)| {
            PipelineStage::ALL
                .into_iter()
                .find(|stage| stage.name() == stage_name)
                .filter(|_| !kind.is_empty())
                .map(|stage| Self {
                    stage,
                    kind: kind.to_owned(),
                })
        });
        parsed.ok_or(MalformedObservedProblem(text))
    }
}

impl From<ObservedProblem> for String {
    fn from(problem: ObservedProblem) -> Self {
        problem.to_string()
    }
}

impl fmt::Display for ObservedProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}/{}", self.stage.name(), self.kind)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RustVerdict {
    Accepted,
    Rejected(Vec<ObservedProblem>),
    Panicked,
}

impl RustVerdict {
    pub fn differs_from_reference(&self, case: &ReferenceCase) -> bool {
        match (self, &case.contract) {
            (Self::Panicked, _) => true,
            (_, ComparisonContract::CompletionWithoutPanic) => false,
            (Self::Accepted, _) => case.reference_expectation == ReferenceExpectation::Rejected,
            (Self::Rejected(_), _) => case.reference_expectation == ReferenceExpectation::Accepted,
        }
    }
}

struct RejectingProblem {
    observed: ObservedProblem,
    span: Span,
    witnessed_limit: Option<FixtureLimit>,
}

impl RejectingProblem {
    fn new(stage: PipelineStage, kind: &str, span: Span) -> Self {
        Self {
            observed: ObservedProblem {
                stage,
                kind: kind.to_owned(),
            },
            span,
            witnessed_limit: None,
        }
    }

    fn witnessing(mut self, limit: FixtureLimit) -> Self {
        self.witnessed_limit = Some(limit);
        self
    }
}

fn rejecting_yaml_syntax_problem(
    input_kind: InputKind,
    kind: &YamlSyntaxProblemKind,
    span: Span,
) -> Option<RejectingProblem> {
    let github_rejects = match kind.github_verdict() {
        GithubYamlVerdict::RejectsTheFile => true,
        GithubYamlVerdict::RunnerRejectsAndWorkflowServiceAccepts => {
            input_kind == InputKind::ActionManifest
        }
        GithubYamlVerdict::AcceptsAgainstTheYamlSpecification
        | GithubYamlVerdict::AcceptsLikeTheYamlSpecification => false,
    };
    if !github_rejects {
        return None;
    }
    let rejecting = |name: &str| Some(RejectingProblem::new(PipelineStage::YamlSyntax, name, span));
    match kind {
        YamlSyntaxProblemKind::UnusedAnchor { .. }
        | YamlSyntaxProblemKind::DuplicateAnchor { .. }
        | YamlSyntaxProblemKind::CommentWithoutPrecedingWhitespace
        | YamlSyntaxProblemKind::EscapedSingleQuoteInDoubleQuotedScalar
        | YamlSyntaxProblemKind::FlowContentLineNotIndented
        | YamlSyntaxProblemKind::PlainScalarDashBeforeFlowIndicator
        | YamlSyntaxProblemKind::TagSuffixCharacterOutsideTheYamlSpecification { .. }
        | YamlSyntaxProblemKind::TagHandleDeclaredInAnEarlierDocument { .. } => None,
        YamlSyntaxProblemKind::UnterminatedQuotedScalar => rejecting("unterminated-quoted-scalar"),
        YamlSyntaxProblemKind::InvalidEscape { .. } => rejecting("invalid-escape"),
        YamlSyntaxProblemKind::TabInIndentation => rejecting("tab-in-indentation"),
        YamlSyntaxProblemKind::UnexpectedCharacter { .. } => rejecting("unexpected-character"),
        YamlSyntaxProblemKind::MappingValueNotAllowed => rejecting("mapping-value-not-allowed"),
        YamlSyntaxProblemKind::MappingKeyNotAllowed => rejecting("mapping-key-not-allowed"),
        YamlSyntaxProblemKind::SequenceEntryNotAllowed => rejecting("sequence-entry-not-allowed"),
        YamlSyntaxProblemKind::UnterminatedFlowCollection => {
            rejecting("unterminated-flow-collection")
        }
        YamlSyntaxProblemKind::UnmatchedFlowCollectionEnd { .. } => {
            rejecting("unmatched-flow-collection-end")
        }
        YamlSyntaxProblemKind::MismatchedFlowCollectionEnd { .. } => {
            rejecting("mismatched-flow-collection-end")
        }
        YamlSyntaxProblemKind::InvalidBlockScalarHeader => rejecting("invalid-block-scalar-header"),
        YamlSyntaxProblemKind::InvalidDirective => rejecting("invalid-directive"),
        YamlSyntaxProblemKind::EmptyAnchorName => rejecting("empty-anchor-name"),
        YamlSyntaxProblemKind::EmptyAliasName => rejecting("empty-alias-name"),
        YamlSyntaxProblemKind::InvalidTag => rejecting("invalid-tag"),
        YamlSyntaxProblemKind::UnterminatedVerbatimTag => rejecting("unterminated-verbatim-tag"),
        YamlSyntaxProblemKind::BadIndentation => rejecting("bad-indentation"),
        YamlSyntaxProblemKind::MissingMappingValueIndicator => {
            rejecting("missing-mapping-value-indicator")
        }
        YamlSyntaxProblemKind::MissingSequenceEntryIndicator => {
            rejecting("missing-sequence-entry-indicator")
        }
        YamlSyntaxProblemKind::MissingFlowEntrySeparator => {
            rejecting("missing-flow-entry-separator")
        }
        YamlSyntaxProblemKind::UnexpectedToken { .. } => rejecting("unexpected-token"),
        YamlSyntaxProblemKind::ContentAfterDocumentRoot => rejecting("content-after-document-root"),
        YamlSyntaxProblemKind::UndefinedAlias { .. } => rejecting("undefined-alias"),
        YamlSyntaxProblemKind::AliasWithProperties => rejecting("alias-with-properties"),
        YamlSyntaxProblemKind::DuplicateNodeProperty { .. } => rejecting("duplicate-node-property"),
        YamlSyntaxProblemKind::DuplicateYamlDirective => rejecting("duplicate-yaml-directive"),
        YamlSyntaxProblemKind::UnsupportedYamlVersion { .. } => {
            rejecting("unsupported-yaml-version")
        }
        YamlSyntaxProblemKind::DirectiveWithoutDocumentStart => {
            rejecting("directive-without-document-start")
        }
        YamlSyntaxProblemKind::UndefinedTagHandle { .. } => rejecting("undefined-tag-handle"),
        YamlSyntaxProblemKind::DuplicateTagDirective { .. } => rejecting("duplicate-tag-directive"),
        YamlSyntaxProblemKind::NestingDepthLimitExceeded { .. } => {
            rejecting("nesting-depth-limit-exceeded")
                .map(|problem| problem.witnessing(FixtureLimit::MaximumObjectDepth))
        }
        YamlSyntaxProblemKind::NodeCountLimitExceeded { .. } => {
            rejecting("node-count-limit-exceeded")
        }
        YamlSyntaxProblemKind::UnknownDirective { .. } => rejecting("unknown-directive"),
        YamlSyntaxProblemKind::NonSpecificTag => rejecting("non-specific-tag"),
        YamlSyntaxProblemKind::ColonInsideFlowPlainScalar => {
            rejecting("colon-inside-flow-plain-scalar")
        }
        YamlSyntaxProblemKind::UnsupportedAnchorNameCharacter { .. } => {
            rejecting("unsupported-anchor-name-character")
        }
        YamlSyntaxProblemKind::ValueIndicatorWithoutKey => rejecting("value-indicator-without-key"),
        YamlSyntaxProblemKind::DocumentEndMarkerBeforeAnyDocument => {
            rejecting("document-end-marker-before-any-document")
        }
        YamlSyntaxProblemKind::MissingDocumentStartMarker => {
            rejecting("missing-document-start-marker")
        }
    }
}

fn rejecting_template_problem(kind: &TemplateProblemKind, span: Span) -> RejectingProblem {
    let rejecting = |name: &str| RejectingProblem::new(PipelineStage::TemplateReading, name, span);
    match kind {
        TemplateProblemKind::UnterminatedExpression { .. } => rejecting("unterminated-expression"),
        TemplateProblemKind::InsertDirectiveWithParameters { .. } => {
            rejecting("insert-directive-with-parameters")
        }
        TemplateProblemKind::InsertDirectiveWithSurroundingText => {
            rejecting("insert-directive-with-surrounding-text")
        }
        TemplateProblemKind::InsertDirectiveOutsideMappingKey => {
            rejecting("insert-directive-outside-mapping-key")
        }
        TemplateProblemKind::NonScalarMappingKey => rejecting("non-scalar-mapping-key"),
        TemplateProblemKind::RecursiveAlias { .. } => rejecting("recursive-alias"),
        TemplateProblemKind::RunnerYamlEventLimitExceeded { .. } => {
            rejecting("runner-yaml-event-limit-exceeded")
        }
        TemplateProblemKind::ExpandedNestingDepthLimitExceeded { .. } => {
            rejecting("expanded-nesting-depth-limit-exceeded")
                .witnessing(FixtureLimit::MaximumObjectDepth)
        }
        TemplateProblemKind::TagNotAllowedOnScalarStyle { .. } => {
            rejecting("tag-not-allowed-on-scalar-style")
        }
        TemplateProblemKind::UnsupportedScalarTag { .. } => rejecting("unsupported-scalar-tag"),
        TemplateProblemKind::ScalarValueDoesNotMatchTag { .. } => {
            rejecting("scalar-value-does-not-match-tag")
        }
    }
}

fn rejecting_lowering_problem(kind: &LoweringProblemKind, span: Span) -> Option<RejectingProblem> {
    let rejecting = |name: &str| Some(RejectingProblem::new(PipelineStage::Lowering, name, span));
    match kind {
        LoweringProblemKind::UnknownKey {
            acceptance: GithubAcceptance::Ignored,
            ..
        } => None,
        LoweringProblemKind::UnknownKey {
            acceptance: GithubAcceptance::Rejected,
            ..
        } => rejecting("unknown-key"),
        LoweringProblemKind::MissingRequiredKey { .. } => rejecting("missing-required-key"),
        LoweringProblemKind::MissingOneOfKeys { .. } => rejecting("missing-one-of-keys"),
        LoweringProblemKind::AmbiguousStepKind { .. } => rejecting("ambiguous-step-kind"),
        LoweringProblemKind::WrongValueShape { .. } => rejecting("wrong-value-shape"),
        LoweringProblemKind::EmptyString => rejecting("empty-string"),
        LoweringProblemKind::ExpressionNotAllowed { .. } => rejecting("expression-not-allowed"),
        LoweringProblemKind::DuplicateKey { .. } => rejecting("duplicate-key"),
        LoweringProblemKind::DisallowedValue { .. } => rejecting("disallowed-value"),
        LoweringProblemKind::InvalidUsesReference { .. } => rejecting("invalid-uses-reference"),
        LoweringProblemKind::ContainerImageNeitherDockerfileNorRegistry => {
            rejecting("container-image-neither-dockerfile-nor-registry")
        }
        LoweringProblemKind::NoYamlDocument => rejecting("no-yaml-document"),
        LoweringProblemKind::AdditionalYamlDocument {
            handling: AdditionalYamlDocuments::IgnoredAfterTheFirst,
        } => None,
        LoweringProblemKind::AdditionalYamlDocument {
            handling: AdditionalYamlDocuments::RejectTheFile,
        } => rejecting("additional-yaml-document"),
        LoweringProblemKind::UnknownEvent { .. } => rejecting("unknown-event"),
        LoweringProblemKind::DialectViolation { .. } => rejecting("dialect-violation"),
    }
}

fn rejecting_problems(input_kind: InputKind, source: &SourceText) -> Vec<RejectingProblem> {
    let stream = parse_yaml(source);
    let mut problems: Vec<RejectingProblem> = stream
        .syntax_problems
        .iter()
        .filter_map(|problem| {
            rejecting_yaml_syntax_problem(input_kind, &problem.kind, problem.span)
        })
        .collect();
    let (document_kind, lower): (
        DocumentKind,
        fn(&TemplateDocument<'_>) -> Vec<LoweringProblem>,
    ) = match input_kind {
        InputKind::YamlStream => return problems,
        InputKind::Workflow => (DocumentKind::Workflow, |template| {
            lower_workflow(template).problems
        }),
        InputKind::ActionManifest => (DocumentKind::ActionManifest, |template| {
            lower_action_manifest(template).problems
        }),
    };
    let Some(document) = stream.documents.first() else {
        let missing = LoweringProblem::source_without_yaml_document();
        problems.extend(rejecting_lowering_problem(&missing.kind, missing.span));
        return problems;
    };
    let template = read_template_tree(document);
    problems.extend(
        template
            .problems
            .iter()
            .map(|problem| rejecting_template_problem(&problem.kind, problem.span)),
    );
    problems.extend(
        lower(&template)
            .iter()
            .chain(&LoweringProblem::additional_yaml_documents(
                &stream,
                document_kind,
            ))
            .filter_map(|problem| rejecting_lowering_problem(&problem.kind, problem.span)),
    );
    problems
}

fn counts_under_contract(
    problem: &RejectingProblem,
    contract: &ComparisonContract,
    source: &SourceText,
) -> bool {
    match contract {
        ComparisonContract::Acceptance | ComparisonContract::CompletionWithoutPanic => true,
        ComparisonContract::ProblemsWhoseSourceTextContains { words } => source
            .slice(problem.span)
            .is_some_and(|text| words.iter().any(|word| text.contains(word.as_str()))),
        ComparisonContract::RejectionByFixtureLimit { limit } => {
            problem.witnessed_limit == Some(*limit)
        }
    }
}

pub fn observe_rust_verdict(case: &ReferenceCase) -> Result<RustVerdict, RustVerdictError> {
    let source = SourceText::new(
        SourceId::new(0),
        case.identifier.as_str(),
        case.input.as_str(),
    )
    .map_err(RustVerdictError::SourceTextTooLarge)?;
    let rules = load_time_rule_set().map_err(RustVerdictError::InvalidRuleDeclaration)?;
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let mut counted: Vec<ObservedProblem> = rejecting_problems(case.input_kind, &source)
            .into_iter()
            .chain(rejecting_rule_problems(case.input_kind, &source, &rules))
            .filter(|problem| counts_under_contract(problem, &case.contract, &source))
            .map(|problem| problem.observed)
            .collect();
        counted.sort();
        counted.dedup();
        counted
    }));
    Ok(match outcome {
        Ok(counted) if counted.is_empty() => RustVerdict::Accepted,
        Ok(counted) => RustVerdict::Rejected(counted),
        Err(_) => RustVerdict::Panicked,
    })
}
