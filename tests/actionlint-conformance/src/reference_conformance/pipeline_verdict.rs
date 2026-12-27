use std::fmt;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;

use actionlint::in_memory_check::InMemoryCheckError;
use actionlint::in_memory_check::InMemoryFile;
use actionlint::in_memory_check::check_in_memory_files;
use actionlint_analysis::finding_completion::evaluation_point_of;
use actionlint_analysis::rule_declarations::InvalidRuleDeclaration;
use actionlint_analysis::rule_declarations::RuleDeclaration;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::SourceTextTooLarge;
use actionlint_project_loading::host_ports::RemoteFileCachePolicy;
use actionlint_project_loading::host_ports::RemoteRepositoryFiles;
use actionlint_project_loading::hosts_without_effects::InMemoryRemoteRepositoryFiles;
use actionlint_project_model::EvaluationPoint;
use actionlint_rules::builtin_rule_set;
use actionlint_workflow_documents::file_dialects::github_rejects_the_file_for_a_yaml_syntax_problem;
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_yaml_syntax::YamlSyntaxProblemKind;
use actionlint_yaml_syntax::parse_yaml;
use serde::Deserialize;
use serde::Serialize;

use super::reference_cases::ComparisonCriterion;
use super::reference_cases::FixtureLimit;
use super::reference_cases::InputKind;
use super::reference_cases::ReferenceCase;
use super::reference_cases::ReferenceExpectation;

const WORKFLOW_CASE_PATH: &str = ".github/workflows/reference-case.yml";
const ACTION_MANIFEST_CASE_PATH: &str = "action.yml";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PipelineStage {
    YamlSyntax,
    BuiltinRule,
}

impl PipelineStage {
    const ALL: [Self; 2] = [Self::YamlSyntax, Self::BuiltinRule];

    fn name(self) -> &'static str {
        match self {
            Self::YamlSyntax => "yaml-syntax",
            Self::BuiltinRule => "builtin-rule",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RustVerdictError {
    SourceTextTooLarge(SourceTextTooLarge),
    InvalidRuleDeclaration(InvalidRuleDeclaration),
    Check(InMemoryCheckError),
    UndeclaredCode(String),
}

fn is_declared(declarations: &[RuleDeclaration], diagnostic: &Diagnostic) -> bool {
    declarations
        .iter()
        .find(|declaration| declaration.id() == diagnostic.rule())
        .and_then(|declaration| declaration.code_declaration(diagnostic.code().as_str()))
        .is_some()
}

fn rejects_the_reference_case(input_kind: InputKind, point: Option<EvaluationPoint>) -> bool {
    match (input_kind, point) {
        (_, Some(EvaluationPoint::WorkflowLoad))
        | (
            InputKind::ActionManifest,
            Some(
                EvaluationPoint::ActionLoadAtTheUsingStep
                | EvaluationPoint::JobSetUp
                | EvaluationPoint::StepEnvironmentOrCondition
                | EvaluationPoint::StepRun,
            ),
        ) => true,
        (
            InputKind::Workflow | InputKind::YamlStream,
            Some(
                EvaluationPoint::ActionLoadAtTheUsingStep
                | EvaluationPoint::JobSetUp
                | EvaluationPoint::StepEnvironmentOrCondition
                | EvaluationPoint::StepRun,
            ),
        )
        | (_, None) => false,
    }
}

fn witnessed_limit(code: &str) -> Option<FixtureLimit> {
    match code {
        "syntax-check/template-limit-exceeded" => Some(FixtureLimit::MaximumObjectDepth),
        _ => None,
    }
}

fn no_remote_files(
    _: RemoteFileCachePolicy,
    _: &std::path::Path,
) -> Box<dyn RemoteRepositoryFiles> {
    Box::new(InMemoryRemoteRepositoryFiles::new())
}

fn product_problems(
    case: &ReferenceCase,
    declarations: &[RuleDeclaration],
) -> Result<Vec<RejectingProblem>, RustVerdictError> {
    let input_kind = case.input_kind;
    let path = match input_kind {
        InputKind::YamlStream => return Ok(Vec::new()),
        InputKind::Workflow => WORKFLOW_CASE_PATH,
        InputKind::ActionManifest => ACTION_MANIFEST_CASE_PATH,
    };
    let file = InMemoryFile {
        path: path.to_owned(),
        text: case.input.clone(),
    };
    let checked = check_in_memory_files(std::slice::from_ref(&file), None, &no_remote_files)
        .map_err(RustVerdictError::Check)?;
    let mut problems = Vec::new();
    for project in &checked {
        for diagnostic in &project.analysis.diagnostics {
            let code = format!("{}/{}", diagnostic.rule(), diagnostic.code());
            if !is_declared(declarations, diagnostic) {
                return Err(RustVerdictError::UndeclaredCode(code));
            }
            let point = evaluation_point_of(&project.project, diagnostic);
            if !rejects_the_reference_case(input_kind, point) {
                continue;
            }
            let origin = diagnostic.origin();
            let text = project
                .project
                .source(origin.source)
                .and_then(|source| source.slice(origin.span))
                .unwrap_or_default()
                .to_owned();
            let problem = RejectingProblem::new(PipelineStage::BuiltinRule, &code, text);
            problems.push(match witnessed_limit(&code) {
                Some(limit) => problem.witnessing(limit),
                None => problem,
            });
        }
    }
    Ok(problems)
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
        match (self, &case.criterion) {
            (Self::Panicked, _) => true,
            (_, ComparisonCriterion::CompletionWithoutPanic) => false,
            (Self::Accepted, _) => case.reference_expectation == ReferenceExpectation::Rejected,
            (Self::Rejected(_), _) => case.reference_expectation == ReferenceExpectation::Accepted,
        }
    }
}

struct RejectingProblem {
    observed: ObservedProblem,
    text: String,
    witnessed_limit: Option<FixtureLimit>,
}

impl RejectingProblem {
    fn new(stage: PipelineStage, kind: &str, text: String) -> Self {
        Self {
            observed: ObservedProblem {
                stage,
                kind: kind.to_owned(),
            },
            text,
            witnessed_limit: None,
        }
    }

    fn witnessing(mut self, limit: FixtureLimit) -> Self {
        self.witnessed_limit = Some(limit);
        self
    }
}

fn rejecting_yaml_stream_problem(
    kind: &YamlSyntaxProblemKind,
    text: &str,
) -> Option<RejectingProblem> {
    if !github_rejects_the_file_for_a_yaml_syntax_problem(
        kind.github_verdict(),
        DocumentKind::Workflow,
    ) {
        return None;
    }
    let rejecting = |name: &str| {
        Some(RejectingProblem::new(
            PipelineStage::YamlSyntax,
            name,
            text.to_owned(),
        ))
    };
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
        YamlSyntaxProblemKind::QuoteClosesScalarInsideItsText { .. } => {
            rejecting("quote-closes-scalar-inside-its-text")
        }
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

fn yaml_stream_problems(source: &SourceText) -> Vec<RejectingProblem> {
    parse_yaml(source)
        .syntax_problems
        .iter()
        .filter_map(|problem| {
            let text = source.slice(problem.span).unwrap_or_default();
            rejecting_yaml_stream_problem(&problem.kind, text)
        })
        .collect()
}

fn counts_under_criterion(problem: &RejectingProblem, criterion: &ComparisonCriterion) -> bool {
    match criterion {
        ComparisonCriterion::Acceptance | ComparisonCriterion::CompletionWithoutPanic => true,
        ComparisonCriterion::ProblemsWhoseSourceTextContains { words } => words
            .iter()
            .any(|word| problem.text.contains(word.as_str())),
        ComparisonCriterion::RejectionByFixtureLimit { limit } => {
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
    let declarations = builtin_rule_set()
        .map_err(RustVerdictError::InvalidRuleDeclaration)?
        .declarations();
    let outcome = catch_unwind(AssertUnwindSafe(|| match case.input_kind {
        InputKind::YamlStream => Ok(yaml_stream_problems(&source)),
        InputKind::Workflow | InputKind::ActionManifest => product_problems(case, &declarations),
    }));
    let problems = match outcome {
        Ok(problems) => problems?,
        Err(_) => return Ok(RustVerdict::Panicked),
    };
    let mut counted: Vec<ObservedProblem> = problems
        .into_iter()
        .filter(|problem| counts_under_criterion(problem, &case.criterion))
        .map(|problem| problem.observed)
        .collect();
    counted.sort();
    counted.dedup();
    Ok(if counted.is_empty() {
        RustVerdict::Accepted
    } else {
        RustVerdict::Rejected(counted)
    })
}
