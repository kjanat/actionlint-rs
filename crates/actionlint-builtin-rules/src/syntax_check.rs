use std::collections::HashMap;
use std::collections::HashSet;

use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_diagnostic::single_close_spelling;
use actionlint_project_model::DocumentOrigin;
use actionlint_project_model::ProjectDocument;
use actionlint_rule_analysis::rule_interface::GithubReading;
use actionlint_rule_analysis::rule_interface::ProposedEdit;
use actionlint_rule_analysis::rule_interface::ProposedFix;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::DocumentFile;
use actionlint_source_text::ByteOffset;
use actionlint_source_text::Span;
use actionlint_workflow_documents::document_reading::TemplateProblem;
use actionlint_workflow_documents::document_reading::TemplateProblemKind;
use actionlint_workflow_documents::file_dialects::AdditionalYamlDocuments;
use actionlint_workflow_documents::file_dialects::DialectViolation;
use actionlint_workflow_documents::lowering::ExpectedShape;
use actionlint_workflow_documents::lowering::ExpressionUsage;
use actionlint_workflow_documents::lowering::FoundShape;
use actionlint_workflow_documents::lowering::GithubAcceptance;
use actionlint_workflow_documents::lowering::InsertedCollection;
use actionlint_workflow_documents::lowering::LoweringProblem;
use actionlint_workflow_documents::lowering::LoweringProblemKind;
use actionlint_workflow_documents::lowering::ValueDomain;
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_workflow_documents::model::TRIGGER_EVENT_NAMES;
use actionlint_workflow_documents::model::TriggerEventName;
use actionlint_workflow_documents::model::UnknownUsesReason;
use actionlint_yaml_syntax::CoreSchemaScalarKind;
use actionlint_yaml_syntax::NodeAtSpan;
use actionlint_yaml_syntax::NodePathSegment;
use actionlint_yaml_syntax::ScalarStyle;

use crate::expression_rule_support::quoted_short_visible_text;
use crate::mapping_position_names::mapping_position_name;
use crate::permissions::is_permissions_problem;
use crate::source_text_edits::UnknownKeysOfOneMapping;
use crate::source_text_edits::close_spelling_rename;
use crate::source_text_edits::editable_source_text;
use crate::source_text_edits::misspelled_name_wording;
use crate::source_text_edits::report_github_reading_with_fix_when_available;
use crate::source_text_edits::report_with_fix_when_available;
use crate::source_text_edits::verbatim_scalar_replacement;
use crate::yaml_syntax_codes;
use crate::yaml_syntax_problem_wording::names_an_anchor_in_a_dialect_that_rejects_every_anchor;
use crate::yaml_syntax_problem_wording::yaml_syntax_problem_is_reported;
use crate::yaml_syntax_problem_wording::yaml_syntax_problem_wording;

pub struct SyntaxCheck;

const fn rejected_by_github(name: &'static str) -> RuleCode {
    RuleCode::new(name, Severity::Error).rejected_by_github(GithubRejection::WhenGithubLoadsTheFile)
}

/// GitHub rejects a workflow file with an unknown key at the root or on a step, and ignores an
/// unknown key under an event. An unknown key in an output, in `runs` or in a composite step of an
/// action manifest fails the job that runs the action before its first step.
///
/// ```yaml
/// runs:
///   using: composite
///   timeout: 5
/// ```
///
/// GitHub said "Unexpected value 'timeout'" and "Failed to load" the manifest in "Set up job".
pub const UNKNOWN_KEY: RuleCode = rejected_by_github("unknown-key");
/// An extra key of the action root, an input or `branding` is documentation that GitHub ignores.
///
/// ```yaml
/// links:
///   documentation: https://example.com
/// inputs:
///   level:
///     type: string
/// branding:
///   shade: dark
/// ```
///
/// A composite action with each of these keys ran.
pub const EXTRA_KEY: RuleCode = RuleCode::new("extra-key", Severity::Information);
pub const MISSING_REQUIRED_KEY: RuleCode = rejected_by_github("missing-required-key");
pub const MISSING_ONE_OF_KEYS: RuleCode = rejected_by_github("missing-one-of-keys");
pub const AMBIGUOUS_STEP_KIND: RuleCode = rejected_by_github("ambiguous-step-kind");
/// GitHub run 49587897226 failed the step that uses an action with a null input definition.
pub const WRONG_VALUE_SHAPE: RuleCode = rejected_by_github("wrong-value-shape");
pub const EMPTY_STRING: RuleCode = rejected_by_github("empty-string");
pub const EXPRESSION_NOT_ALLOWED: RuleCode = rejected_by_github("expression-not-allowed");
pub const DUPLICATE_KEY: RuleCode = rejected_by_github("duplicate-key");
/// GitHub run 49587897218 failed the step that uses an action with `using: python3`.
pub const DISALLOWED_VALUE: RuleCode = rejected_by_github("disallowed-value");
/// GitHub run 49587897296 failed the step that uses an action whose composite step has an empty
/// `uses`.
pub const INVALID_USES_REFERENCE: RuleCode = rejected_by_github("invalid-uses-reference");
/// GitHub runs a local action whose `runs.image` is `alpine:3`, and the runner fails the job that
/// calls such an action by `owner/repository@ref` when it sets up the job.
pub const CONTAINER_IMAGE_WITHOUT_DOCKER_PREFIX: RuleCode =
    RuleCode::new("container-image-without-docker-prefix", Severity::Warning);
/// GitHub rejects a workflow file that is empty or holds only a comment.
pub const NO_YAML_DOCUMENT: RuleCode = rejected_by_github("no-yaml-document");
/// GitHub reads the first document of a workflow file and ignores the later ones. The runner fails
/// the step that uses an action manifest with a second YAML document.
///
/// ```yaml
/// runs:
///   using: composite
///   steps:
///     - run: echo probe
///       shell: bash
/// ---
/// name: second
/// ```
///
/// The step failed with "Expected stream end parse event".
pub const ADDITIONAL_YAML_DOCUMENT: RuleCode = rejected_by_github("additional-yaml-document");
pub const UNKNOWN_EVENT: RuleCode = rejected_by_github("unknown-event");
/// GitHub rejects a workflow file with a YAML merge key, and the runner fails the step that uses
/// an action manifest with a YAML anchor, alias or merge key.
///
/// ```yaml
/// defaults:
///   run:
///     <<: { shell: bash }
/// ```
///
/// GitHub said "Unexpected value '<<'".
///
/// ```yaml
/// steps:
///   - &first
///     run: echo probe
///     shell: bash
/// ```
///
/// The step failed with "Unexpected type '' encountered while reading 'action manifest root'".
/// A merge key failed the step with "Unexpected type 'MappingToken' encountered while reading
/// 'environment value'".
pub const FILE_DIALECT_VIOLATION: RuleCode = rejected_by_github("file-dialect-violation");
pub const INVALID_TEMPLATE: RuleCode = rejected_by_github("invalid-template");
pub const TEMPLATE_LIMIT_EXCEEDED: RuleCode = rejected_by_github("template-limit-exceeded");
/// GitHub loads a workflow whose `${{ insert }}` repeats a key of the mapping it inserts into, and
/// fails the run at startup when it expands the insert:
/// [`TemplateEvaluator.cs`, line 191][evaluator].
///
/// ```yaml
/// strategy:
///   matrix:
///     os: [literal]
///     ${{ insert }}:
///       os: [inserted]
/// ```
///
/// The run failed at startup, and so did `strategy` inserting `fail-fast` next to `fail-fast`. An
/// insert of a new key, such as `arch` next to `os`, ran.
///
/// [evaluator]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/TemplateEvaluator.cs#L191
pub const INSERTED_KEY_REPEATS_A_KEY: RuleCode =
    RuleCode::new("inserted-key-repeats-a-key", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);
/// GitHub rejects a workflow file with a mapping or sequence under `${{ insert }}` in a mapping of
/// strings, and the runner fails the step that uses such an action manifest.
///
/// ```yaml
/// - run: echo "A is $A"
///   env:
///     ${{ insert }}:
///       A: b
/// ```
///
/// GitHub rejected the workflow file at load, as it did for the same insert in a job, workflow,
/// job container or service `env` and in a step `with`.
///
/// ```yaml
/// runs:
///   using: composite
///   steps:
///     - uses: ./inner-action
///       with:
///         ${{ insert }}:
///           A: b
/// ```
///
/// The step failed, and GitHub said "A mapping was not expected". A composite step `env` and a
/// Docker container action `runs.env` fail the same way, and a sequence gives "A sequence was not
/// expected".
pub const INSERTED_COLLECTION_NOT_EXPECTED: RuleCode =
    rejected_by_github("inserted-collection-not-expected");
pub const INVALID_SCALAR_TAG: RuleCode = rejected_by_github("invalid-scalar-tag");

impl Rule for SyntaxCheck {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "syntax-check",
        "Report YAML, template and structure problems that GitHub Actions rejects or ignores",
        &[
            &UNKNOWN_KEY,
            &EXTRA_KEY,
            &MISSING_REQUIRED_KEY,
            &MISSING_ONE_OF_KEYS,
            &AMBIGUOUS_STEP_KIND,
            &WRONG_VALUE_SHAPE,
            &EMPTY_STRING,
            &EXPRESSION_NOT_ALLOWED,
            &DUPLICATE_KEY,
            &INSERTED_KEY_REPEATS_A_KEY,
            &DISALLOWED_VALUE,
            &INVALID_USES_REFERENCE,
            &CONTAINER_IMAGE_WITHOUT_DOCKER_PREFIX,
            &NO_YAML_DOCUMENT,
            &ADDITIONAL_YAML_DOCUMENT,
            &UNKNOWN_EVENT,
            &FILE_DIALECT_VIOLATION,
            &INVALID_TEMPLATE,
            &TEMPLATE_LIMIT_EXCEEDED,
            &INVALID_SCALAR_TAG,
            &INSERTED_COLLECTION_NOT_EXPECTED,
            &yaml_syntax_codes::UNTERMINATED_QUOTED_SCALAR,
            &yaml_syntax_codes::QUOTE_CLOSES_SCALAR_INSIDE_ITS_TEXT,
            &yaml_syntax_codes::INVALID_ESCAPE,
            &yaml_syntax_codes::TAB_IN_INDENTATION,
            &yaml_syntax_codes::UNEXPECTED_CHARACTER,
            &yaml_syntax_codes::MAPPING_VALUE_NOT_ALLOWED,
            &yaml_syntax_codes::MAPPING_KEY_NOT_ALLOWED,
            &yaml_syntax_codes::SEQUENCE_ENTRY_NOT_ALLOWED,
            &yaml_syntax_codes::UNTERMINATED_FLOW_COLLECTION,
            &yaml_syntax_codes::UNMATCHED_FLOW_COLLECTION_END,
            &yaml_syntax_codes::MISMATCHED_FLOW_COLLECTION_END,
            &yaml_syntax_codes::INVALID_BLOCK_SCALAR_HEADER,
            &yaml_syntax_codes::INVALID_DIRECTIVE,
            &yaml_syntax_codes::EMPTY_ANCHOR_NAME,
            &yaml_syntax_codes::EMPTY_ALIAS_NAME,
            &yaml_syntax_codes::INVALID_TAG,
            &yaml_syntax_codes::UNTERMINATED_VERBATIM_TAG,
            &yaml_syntax_codes::BAD_INDENTATION,
            &yaml_syntax_codes::MISSING_MAPPING_VALUE_INDICATOR,
            &yaml_syntax_codes::MISSING_SEQUENCE_ENTRY_INDICATOR,
            &yaml_syntax_codes::MISSING_FLOW_ENTRY_SEPARATOR,
            &yaml_syntax_codes::UNEXPECTED_TOKEN,
            &yaml_syntax_codes::CONTENT_AFTER_DOCUMENT_ROOT,
            &yaml_syntax_codes::UNDEFINED_ALIAS,
            &yaml_syntax_codes::DUPLICATE_ANCHOR,
            &yaml_syntax_codes::UNUSED_ANCHOR,
            &yaml_syntax_codes::ALIAS_WITH_PROPERTIES,
            &yaml_syntax_codes::DUPLICATE_NODE_PROPERTY,
            &yaml_syntax_codes::DUPLICATE_YAML_DIRECTIVE,
            &yaml_syntax_codes::UNSUPPORTED_YAML_VERSION,
            &yaml_syntax_codes::DIRECTIVE_WITHOUT_DOCUMENT_START,
            &yaml_syntax_codes::UNDEFINED_TAG_HANDLE,
            &yaml_syntax_codes::DUPLICATE_TAG_DIRECTIVE,
            &yaml_syntax_codes::NESTING_DEPTH_LIMIT_EXCEEDED,
            &yaml_syntax_codes::NODE_COUNT_LIMIT_EXCEEDED,
            &yaml_syntax_codes::UNKNOWN_DIRECTIVE,
            &yaml_syntax_codes::NON_SPECIFIC_TAG,
            &yaml_syntax_codes::COLON_INSIDE_FLOW_PLAIN_SCALAR,
            &yaml_syntax_codes::UNSUPPORTED_ANCHOR_NAME_CHARACTER,
            &yaml_syntax_codes::VALUE_INDICATOR_WITHOUT_KEY,
            &yaml_syntax_codes::DOCUMENT_END_MARKER_BEFORE_ANY_DOCUMENT,
            &yaml_syntax_codes::MISSING_DOCUMENT_START_MARKER,
            &yaml_syntax_codes::COMMENT_WITHOUT_PRECEDING_WHITESPACE,
            &yaml_syntax_codes::ESCAPED_SINGLE_QUOTE_IN_DOUBLE_QUOTED_SCALAR,
            &yaml_syntax_codes::FLOW_CONTENT_LINE_NOT_INDENTED,
            &yaml_syntax_codes::PLAIN_SCALAR_DASH_BEFORE_FLOW_INDICATOR,
            &yaml_syntax_codes::TAG_SUFFIX_CHARACTER_OUTSIDE_THE_YAML_SPECIFICATION,
            &yaml_syntax_codes::TAG_HANDLE_DECLARED_IN_AN_EARLIER_DOCUMENT,
        ],
    );

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        let problems = subject.problems();
        for problem in &problems.yaml_syntax_problems {
            if yaml_syntax_problem_is_reported(problem.github_verdict(), subject.kind())
                && !names_an_anchor_in_a_dialect_that_rejects_every_anchor(
                    &problem.kind,
                    subject.kind(),
                )
            {
                let (code, message) = yaml_syntax_problem_wording(&problem.kind);
                report.report(code, problem.span, message);
            }
        }
        for problem in &problems.template_problems {
            let (code, mut message) = template_problem(problem);
            if let Some(wording) = wording_of_a_value_unlike_its_tag(context, problem)
                .or_else(|| wording_of_an_expression_end_inside_quotes(context, problem))
            {
                message = wording;
            }
            report.report(code, problem.span, message);
        }
        let unknown_names = UnknownNamesOfTheDocument::new(subject);
        for problem in problems
            .lowering_problems
            .iter()
            .filter(|problem| !is_permissions_problem(problem))
        {
            let reported = match (&problem.kind, subject.origin()) {
                (
                    LoweringProblemKind::ContainerImageNeitherDockerfileNorRegistry,
                    DocumentOrigin::ProjectFile,
                ) => ReportedLoweringProblem {
                    code: &CONTAINER_IMAGE_WITHOUT_DOCKER_PREFIX,
                    reading: None,
                    wording: DiagnosticWording::stating(
                        "docker:// is missing before the image name, so other repositories can't use this action",
                    ),
                },
                _ => {
                    let mut reported = lowering_problem(problem, subject.kind());
                    if let Some(wording) = misspelling_wording(context, &unknown_names, problem)
                        .or_else(|| wording_that_names_the_value(context, problem, subject.kind()))
                    {
                        reported.wording = wording;
                    }
                    reported
                }
            };
            let fix = match subject.origin() {
                DocumentOrigin::ProjectFile => {
                    lowering_problem_fix(context, &unknown_names, problem)
                }
                DocumentOrigin::RemoteRepositoryFile => None,
            };
            match reported.reading {
                Some(reading) => report_github_reading_with_fix_when_available(
                    report,
                    reported.code,
                    problem.span,
                    reading,
                    reported.wording,
                    fix,
                ),
                None => report_with_fix_when_available(
                    report,
                    reported.code,
                    problem.span,
                    reported.wording,
                    fix,
                ),
            }
        }
    }
}

/// The unknown keys and events of a document, read once for all the findings that name them.
struct UnknownNamesOfTheDocument<'project> {
    keys_by_first_key_of_the_mapping: HashMap<*const String, UnknownKeysOfOneMapping<'project>>,
    events: UnknownKeysOfOneMapping<'project>,
}

impl<'project> UnknownNamesOfTheDocument<'project> {
    fn new(document: &'project ProjectDocument) -> Self {
        let mut keys_by_first_key_of_the_mapping = HashMap::new();
        let mut unknown_events = Vec::new();
        for problem in &document.problems().lowering_problems {
            if let LoweringProblemKind::UnknownEvent { name } = &problem.kind {
                unknown_events.push(name.as_str());
            }
            if let LoweringProblemKind::UnknownKey {
                valid_keys,
                valid_keys_in_the_mapping,
                unknown_keys_in_the_mapping,
                ..
            } = &problem.kind
            {
                keys_by_first_key_of_the_mapping
                    .entry(unknown_keys_in_the_mapping.as_ptr())
                    .or_insert_with(|| {
                        UnknownKeysOfOneMapping::new(
                            unknown_keys_in_the_mapping.iter().map(String::as_str),
                            valid_keys
                                .iter()
                                .copied()
                                .filter(|valid| !valid_keys_in_the_mapping.contains(valid)),
                        )
                        .with_known_keys_that_can_be_shortened()
                    });
            }
        }
        let known_events: HashSet<&str> = document
            .workflow()
            .and_then(|workflow| workflow.triggers.as_ref())
            .into_iter()
            .flat_map(|triggers| &triggers.triggers)
            .filter_map(|trigger| match &trigger.event.value {
                TriggerEventName::Known(event) => Some(event.name()),
                TriggerEventName::Unrecognized(_) => None,
            })
            .collect();
        Self {
            keys_by_first_key_of_the_mapping,
            events: UnknownKeysOfOneMapping::new(
                unknown_events,
                TRIGGER_EVENT_NAMES
                    .iter()
                    .map(|(_, event_name)| *event_name)
                    .filter(|event_name| !known_events.contains(event_name)),
            ),
        }
    }
}

/// GitHub ends an expression at the first `}}` outside single quotes.
fn wording_of_an_expression_end_inside_quotes(
    context: &RuleContext<'_, DocumentFile>,
    problem: &TemplateProblem,
) -> Option<DiagnosticWording> {
    let TemplateProblemKind::UnterminatedExpression { .. } = problem.kind else {
        return None;
    };
    let written = context.scope().document.source().slice(problem.span)?;
    written.contains("}}").then(|| {
        DiagnosticWording::stating(
            "a single quote in this expression is never closed, so \"}}\" is part of the text",
        )
    })
}

fn wording_of_a_value_unlike_its_tag(
    context: &RuleContext<'_, DocumentFile>,
    problem: &TemplateProblem,
) -> Option<DiagnosticWording> {
    let TemplateProblemKind::ScalarValueDoesNotMatchTag { tag_kind } = problem.kind else {
        return None;
    };
    let yaml_stream = &context.scope().document.layout().yaml_stream;
    let scalar = yaml_stream.node_at_span(problem.span)?.node.as_scalar()?;
    let value = quoted_short_visible_text(&scalar.value)?;
    let kind = core_schema_kind_name(tag_kind);
    Some(DiagnosticWording::stating(format!(
        "{value} is not {kind}, its YAML tag says it is"
    )))
}

/// The key that a value belongs to, the place of an item in the list under its key, or the file.
fn name_of_the_place(found: &NodeAtSpan<'_>, document: DocumentKind) -> Option<String> {
    let key_of_the_nearest_entry = |path: &[NodePathSegment<'_>]| {
        path.iter().rev().find_map(|segment| match segment {
            NodePathSegment::ValueOfEntry { entry, .. } => Some(entry.key.clone()),
            NodePathSegment::KeyOfEntry { .. } | NodePathSegment::SequenceItem { .. } => None,
        })
    };
    let quoted_key = |path: &[NodePathSegment<'_>]| {
        quoted_short_visible_text(&key_of_the_nearest_entry(path)?.as_scalar()?.value)
    };
    match found.path.split_last() {
        None => Some(
            match document {
                DocumentKind::Workflow => "the workflow",
                DocumentKind::ActionManifest => "the action file",
            }
            .to_owned(),
        ),
        Some((NodePathSegment::ValueOfEntry { .. }, _)) => quoted_key(&found.path),
        Some((NodePathSegment::SequenceItem { item_index, .. }, before)) => Some(format!(
            "item {} of {}",
            item_index + 1,
            quoted_key(before)?
        )),
        Some((NodePathSegment::KeyOfEntry { .. }, _)) => None,
    }
}

/// The wording for a value that GitHub can't use, with its key or its text.
fn wording_that_names_the_value(
    context: &RuleContext<'_, DocumentFile>,
    problem: &LoweringProblem,
    document: DocumentKind,
) -> Option<DiagnosticWording> {
    let yaml_stream = &context.scope().document.layout().yaml_stream;
    let found = yaml_stream.node_at_span(problem.span)?;
    if let LoweringProblemKind::InvalidUsesReference { reason } = &problem.kind {
        let reference = quoted_short_visible_text(&found.node.as_scalar()?.value)?;
        return Some(DiagnosticWording::stating(uses_reason_message(
            *reason, &reference,
        )));
    }
    let key = name_of_the_place(&found, document)?;
    let statement = match &problem.kind {
        LoweringProblemKind::WrongValueShape { expected, found } => format!(
            "{key} must be {}, this is {}",
            expected_shape_names(expected),
            found_shape_name(*found)
        ),
        LoweringProblemKind::WrongShapeOfAValueTheRunnerNeverReads { expected, found } => format!(
            "{key} must be {}, this is {}, and nothing reads it here",
            expected_shape_names(expected),
            found_shape_name(*found)
        ),
        LoweringProblemKind::EmptyString => format!("{key} is empty"),
        LoweringProblemKind::ExpressionNotAllowed {
            usage: ExpressionUsage::Value,
        } => format!("{key} can't be an expression"),
        LoweringProblemKind::UnknownKey { .. }
        | LoweringProblemKind::MissingRequiredKey { .. }
        | LoweringProblemKind::MissingOneOfKeys { .. }
        | LoweringProblemKind::AmbiguousStepKind { .. }
        | LoweringProblemKind::ExpressionNotAllowed { .. }
        | LoweringProblemKind::DuplicateKey { .. }
        | LoweringProblemKind::InsertedKeyRepeatsAKey { .. }
        | LoweringProblemKind::DisallowedValue { .. }
        | LoweringProblemKind::InvalidUsesReference { .. }
        | LoweringProblemKind::ContainerImageNeitherDockerfileNorRegistry
        | LoweringProblemKind::UnknownEvent { .. }
        | LoweringProblemKind::NoYamlDocument
        | LoweringProblemKind::AdditionalYamlDocument { .. }
        | LoweringProblemKind::DialectViolation { .. }
        | LoweringProblemKind::InsertedCollectionNotExpected { .. } => return None,
    };
    Some(DiagnosticWording::stating(statement))
}

/// GitHub reads the key `pull_request:` in `{ pull_request:, push: }`. The YAML stream has the key
/// `pull_request` there, with the colon as its value indicator.
fn holds_the_colon_of_its_mapping(
    context: &RuleContext<'_, DocumentFile>,
    span: Span,
    name: &str,
) -> bool {
    let names_an_event = name.strip_suffix(':').is_some_and(|event| {
        TRIGGER_EVENT_NAMES
            .iter()
            .any(|(_, event_name)| *event_name == event)
    });
    names_an_event
        && editable_source_text(context, span) == Some(name)
        && context
            .scope()
            .document
            .layout()
            .yaml_stream
            .node_at_span(span)
            .and_then(|found| found.node.as_mapping())
            .is_some_and(|mapping| {
                mapping.entries.iter().any(|entry| {
                    entry.key.span.start() == span.start()
                        && entry
                            .value_indicator
                            .is_some_and(|colon| colon.end() == span.end())
                })
            })
}

/// The wording for a name that is one typing mistake away from a valid one.
fn misspelling_wording(
    context: &RuleContext<'_, DocumentFile>,
    unknown_names: &UnknownNamesOfTheDocument<'_>,
    problem: &LoweringProblem,
) -> Option<DiagnosticWording> {
    match &problem.kind {
        LoweringProblemKind::UnknownKey {
            key,
            unknown_keys_in_the_mapping,
            acceptance: GithubAcceptance::Rejected | GithubAcceptance::Ignored,
            ..
        } => unknown_names
            .keys_by_first_key_of_the_mapping
            .get(&unknown_keys_in_the_mapping.as_ptr())?
            .close_spelling(key)
            .map(|intended| misspelled_name_wording(key, intended)),
        LoweringProblemKind::UnknownEvent { name } => {
            if holds_the_colon_of_its_mapping(context, problem.span, name) {
                return Some(DiagnosticWording::stating(format!(
                    "missing space after \"{name}\""
                )));
            }
            unknown_names
                .events
                .close_spelling(name)
                .map(|intended| misspelled_name_wording(name, intended))
        }
        LoweringProblemKind::DisallowedValue { found, allowed, .. } => {
            single_close_spelling(found, allowed.iter().copied())
                .map(|close| misspelled_name_wording(found, close.candidate))
        }
        LoweringProblemKind::UnknownKey { .. }
        | LoweringProblemKind::MissingRequiredKey { .. }
        | LoweringProblemKind::MissingOneOfKeys { .. }
        | LoweringProblemKind::AmbiguousStepKind { .. }
        | LoweringProblemKind::WrongValueShape { .. }
        | LoweringProblemKind::WrongShapeOfAValueTheRunnerNeverReads { .. }
        | LoweringProblemKind::EmptyString
        | LoweringProblemKind::ExpressionNotAllowed { .. }
        | LoweringProblemKind::DuplicateKey { .. }
        | LoweringProblemKind::InsertedKeyRepeatsAKey { .. }
        | LoweringProblemKind::InvalidUsesReference { .. }
        | LoweringProblemKind::ContainerImageNeitherDockerfileNorRegistry
        | LoweringProblemKind::NoYamlDocument
        | LoweringProblemKind::AdditionalYamlDocument { .. }
        | LoweringProblemKind::DialectViolation { .. }
        | LoweringProblemKind::InsertedCollectionNotExpected { .. } => None,
    }
}

fn lowering_problem_fix(
    context: &RuleContext<'_, DocumentFile>,
    unknown_names: &UnknownNamesOfTheDocument<'_>,
    problem: &LoweringProblem,
) -> Option<ProposedFix> {
    match &problem.kind {
        LoweringProblemKind::UnknownKey {
            key,
            unknown_keys_in_the_mapping,
            ..
        } => unknown_names
            .keys_by_first_key_of_the_mapping
            .get(&unknown_keys_in_the_mapping.as_ptr())?
            .close_spelling_rename(context, problem.span, key),
        LoweringProblemKind::UnknownEvent { name }
            if holds_the_colon_of_its_mapping(context, problem.span, name) =>
        {
            Some(ProposedFix {
                title: format!("Write a space after \"{name}\""),
                applicability: FixApplicability::Safe,
                edits: vec![ProposedEdit {
                    span: Span::empty_at(problem.span.end()),
                    replacement: " ".to_owned(),
                }],
            })
        }
        LoweringProblemKind::UnknownEvent { name } => {
            unknown_names
                .events
                .close_spelling_rename(context, problem.span, name)
        }
        LoweringProblemKind::DisallowedValue { found, allowed, .. } => {
            close_spelling_rename(context, problem.span, found, allowed.iter().copied())
        }
        LoweringProblemKind::ContainerImageNeitherDockerfileNorRegistry => {
            let image = editable_source_text(context, problem.span)?;
            let written_as_plain_scalar = image
                .chars()
                .next()
                .is_some_and(|first| first.is_ascii_alphanumeric())
                && !image.contains(char::is_whitespace)
                && !image.contains("${{");
            if !written_as_plain_scalar {
                return None;
            }
            let prefixed = format!("docker://{image}");
            let edit = verbatim_scalar_replacement(context, problem.span, image, prefixed.clone())?;
            Some(ProposedFix {
                title: format!("Write \"{prefixed}\""),
                applicability: FixApplicability::Safe,
                edits: vec![edit],
            })
        }
        LoweringProblemKind::InvalidUsesReference {
            reason: UnknownUsesReason::SelfRepositoryPathWithRef,
        } => self_repository_ref_deletion(context, problem.span),
        LoweringProblemKind::InvalidUsesReference { .. }
        | LoweringProblemKind::MissingRequiredKey { .. }
        | LoweringProblemKind::MissingOneOfKeys { .. }
        | LoweringProblemKind::AmbiguousStepKind { .. }
        | LoweringProblemKind::WrongValueShape { .. }
        | LoweringProblemKind::WrongShapeOfAValueTheRunnerNeverReads { .. }
        | LoweringProblemKind::EmptyString
        | LoweringProblemKind::ExpressionNotAllowed { .. }
        | LoweringProblemKind::DuplicateKey { .. }
        | LoweringProblemKind::InsertedKeyRepeatsAKey { .. }
        | LoweringProblemKind::NoYamlDocument
        | LoweringProblemKind::AdditionalYamlDocument { .. }
        | LoweringProblemKind::DialectViolation { .. }
        | LoweringProblemKind::InsertedCollectionNotExpected { .. } => None,
    }
}

fn self_repository_ref_deletion(
    context: &RuleContext<'_, DocumentFile>,
    span: Span,
) -> Option<ProposedFix> {
    let uses = editable_source_text(context, span)?;
    if !uses.starts_with('$') || uses.contains(char::is_whitespace) {
        return None;
    }
    let at = uses.find('@')?;
    let git_ref = uses.get(at..)?;
    let deleted = Span::new(
        ByteOffset::from_usize(span.start().to_usize() + at)?,
        span.end(),
    )?;
    Some(ProposedFix {
        title: format!("Delete \"{git_ref}\""),
        applicability: FixApplicability::NeedsReview,
        edits: vec![ProposedEdit {
            span: deleted,
            replacement: String::new(),
        }],
    })
}

pub(crate) fn template_problem(
    problem: &TemplateProblem,
) -> (&'static RuleCode, DiagnosticWording) {
    let (code, statement) = template_problem_statement(problem);
    (code, DiagnosticWording::stating(statement))
}

fn template_problem_statement(problem: &TemplateProblem) -> (&'static RuleCode, String) {
    match &problem.kind {
        TemplateProblemKind::UnterminatedExpression { .. } => (
            &INVALID_TEMPLATE,
            "expression opened with \"${{\" has no closing \"}}\"".to_owned(),
        ),
        TemplateProblemKind::InsertDirectiveWithParameters { parameter_count } => (
            &INVALID_TEMPLATE,
            format!("${{{{ insert }}}} takes no parameters, and this one has {parameter_count}"),
        ),
        TemplateProblemKind::InsertDirectiveWithSurroundingText => (
            &INVALID_TEMPLATE,
            "${{ insert }} must be the whole mapping key".to_owned(),
        ),
        TemplateProblemKind::InsertDirectiveOutsideMappingKey => (
            &INVALID_TEMPLATE,
            "${{ insert }} can only be a mapping key".to_owned(),
        ),
        TemplateProblemKind::NonScalarMappingKey => (
            &INVALID_TEMPLATE,
            "a key can't be a list or a mapping".to_owned(),
        ),
        TemplateProblemKind::RecursiveAlias { .. } => {
            (&INVALID_TEMPLATE, "alias refers to itself".to_owned())
        }
        TemplateProblemKind::RunnerYamlEventLimitExceeded { limit } => (
            &TEMPLATE_LIMIT_EXCEEDED,
            format!("document expands to more than {limit} YAML events, the runner's limit"),
        ),
        TemplateProblemKind::ExpandedNestingDepthLimitExceeded { limit } => (
            &TEMPLATE_LIMIT_EXCEEDED,
            format!("document nests deeper than {limit} levels after aliases expand"),
        ),
        TemplateProblemKind::TagNotAllowedOnScalarStyle { style } => (
            &INVALID_SCALAR_TAG,
            format!(
                "a {} value is always a string, it can't have another YAML tag",
                scalar_style_name(*style)
            ),
        ),
        TemplateProblemKind::UnsupportedScalarTag { resolved_tag } => (
            &INVALID_SCALAR_TAG,
            match resolved_tag {
                Some(tag) => format!(
                    "GitHub doesn't know YAML tag {tag}, it reads !!str, !!bool, !!int, !!float and !!null"
                ),
                None => "no %TAG line declares the prefix of this YAML tag".to_owned(),
            },
        ),
        TemplateProblemKind::ScalarValueDoesNotMatchTag { tag_kind } => (
            &INVALID_SCALAR_TAG,
            format!(
                "this value is not {}, its YAML tag says it is",
                core_schema_kind_name(*tag_kind)
            ),
        ),
    }
}

/// The code, the GitHub reading and the words of a finding of one lowering problem. A finding
/// without a reading takes the severity and the GitHub rejection of its code.
pub(crate) struct ReportedLoweringProblem {
    pub(crate) code: &'static RuleCode,
    pub(crate) reading: Option<GithubReading>,
    pub(crate) wording: DiagnosticWording,
}

pub(crate) fn lowering_problem(
    problem: &LoweringProblem,
    document: DocumentKind,
) -> ReportedLoweringProblem {
    let (code, reading, statement) = lowering_problem_statement(problem, document);
    let wording = DiagnosticWording::stating(statement);
    let wording = match &problem.kind {
        LoweringProblemKind::UnknownKey {
            valid_keys,
            acceptance: GithubAcceptance::Rejected | GithubAcceptance::Ignored,
            ..
        } if !valid_keys.is_empty() => {
            wording.with_help(format!("valid keys are {}", quoted_list(valid_keys)))
        }
        LoweringProblemKind::AdditionalYamlDocument { .. } => {
            wording.with_help("remove this document or move it to its own file")
        }
        LoweringProblemKind::UnknownKey { .. }
        | LoweringProblemKind::MissingRequiredKey { .. }
        | LoweringProblemKind::MissingOneOfKeys { .. }
        | LoweringProblemKind::AmbiguousStepKind { .. }
        | LoweringProblemKind::WrongValueShape { .. }
        | LoweringProblemKind::WrongShapeOfAValueTheRunnerNeverReads { .. }
        | LoweringProblemKind::EmptyString
        | LoweringProblemKind::ExpressionNotAllowed { .. }
        | LoweringProblemKind::DuplicateKey { .. }
        | LoweringProblemKind::InsertedKeyRepeatsAKey { .. }
        | LoweringProblemKind::DisallowedValue { .. }
        | LoweringProblemKind::InvalidUsesReference { .. }
        | LoweringProblemKind::ContainerImageNeitherDockerfileNorRegistry
        | LoweringProblemKind::UnknownEvent { .. }
        | LoweringProblemKind::DialectViolation { .. } => wording,
        LoweringProblemKind::NoYamlDocument => wording.with_help(match document {
            DocumentKind::Workflow => "a workflow needs \"on\" and \"jobs\"",
            DocumentKind::ActionManifest => "an action needs \"name\", \"description\" and \"runs\"",
        }),
        LoweringProblemKind::InsertedCollectionNotExpected { definition, .. } => wording
            .with_help(format!(
                "write the entries under \"{}\" without ${{{{ insert }}}}, or insert them from an expression such as ${{{{ fromJSON('{{\"A\":\"b\"}}') }}}}",
                definition.schema_name()
            )),
    };
    ReportedLoweringProblem {
        code,
        reading,
        wording,
    }
}

fn expected_shape_names(expected: &[ExpectedShape]) -> String {
    expected
        .iter()
        .map(|shape| expected_shape_name(*shape))
        .collect::<Vec<_>>()
        .join(" or ")
}

fn lowering_problem_statement(
    problem: &LoweringProblem,
    document: DocumentKind,
) -> (&'static RuleCode, Option<GithubReading>, String) {
    let (code, statement) = match &problem.kind {
        LoweringProblemKind::UnknownKey {
            key,
            position,
            acceptance,
            ..
        } => {
            let place = mapping_position_name(*position);
            match acceptance {
                GithubAcceptance::Rejected => {
                    (&UNKNOWN_KEY, format!("unknown key \"{key}\" in {place}"))
                }
                GithubAcceptance::Ignored => {
                    return (
                        &UNKNOWN_KEY,
                        Some(GithubReading::AcceptedAndIgnored),
                        format!("GitHub ignores key \"{key}\" in {place}"),
                    );
                }
                GithubAcceptance::AcceptedAsAnExtraKey => (
                    &EXTRA_KEY,
                    format!("GitHub ignores key \"{key}\", {place} has no such key"),
                ),
            }
        }
        LoweringProblemKind::MissingRequiredKey { key, position } => (
            &MISSING_REQUIRED_KEY,
            format!("{} needs \"{key}\"", mapping_position_name(*position)),
        ),
        LoweringProblemKind::MissingOneOfKeys { keys, position } => (
            &MISSING_ONE_OF_KEYS,
            format!(
                "{} needs one of {}",
                mapping_position_name(*position),
                quoted_list(keys)
            ),
        ),
        LoweringProblemKind::AmbiguousStepKind { keys, .. } => (
            &AMBIGUOUS_STEP_KIND,
            format!("a step can only have one of {}", quoted_list(keys)),
        ),
        LoweringProblemKind::WrongValueShape { expected, found } => (
            &WRONG_VALUE_SHAPE,
            format!(
                "this value is {}, it must be {}",
                found_shape_name(*found),
                expected_shape_names(expected)
            ),
        ),
        LoweringProblemKind::WrongShapeOfAValueTheRunnerNeverReads { expected, found } => {
            return (
                &WRONG_VALUE_SHAPE,
                Some(GithubReading::AcceptedAndIgnored),
                format!(
                    "this value is {}, it must be {}",
                    found_shape_name(*found),
                    expected_shape_names(expected)
                ),
            );
        }
        LoweringProblemKind::EmptyString => (&EMPTY_STRING, "this is empty".to_owned()),
        LoweringProblemKind::ExpressionNotAllowed { usage } => (
            &EXPRESSION_NOT_ALLOWED,
            match usage {
                ExpressionUsage::Value => "this can't be an expression".to_owned(),
                ExpressionUsage::MappingKey => {
                    "a key in this mapping can't be an expression".to_owned()
                }
                ExpressionUsage::InsertDirective => "${{ insert }} is not allowed here".to_owned(),
            },
        ),
        LoweringProblemKind::DuplicateKey { key, .. } => {
            (&DUPLICATE_KEY, format!("\"{key}\" is already set above"))
        }
        LoweringProblemKind::InsertedKeyRepeatsAKey { key, .. } => (
            &INSERTED_KEY_REPEATS_A_KEY,
            format!("inserted key \"{key}\" is already in this mapping"),
        ),
        LoweringProblemKind::DisallowedValue {
            domain,
            found,
            allowed,
        } => (
            &DISALLOWED_VALUE,
            format!(
                "{} can't be \"{found}\", use one of {}",
                value_domain_name(*domain),
                quoted_list(allowed)
            ),
        ),
        LoweringProblemKind::InvalidUsesReference { reason } => (
            &INVALID_USES_REFERENCE,
            uses_reason_message(*reason, "this reference"),
        ),
        LoweringProblemKind::ContainerImageNeitherDockerfileNorRegistry => {
            return (
                &CONTAINER_IMAGE_WITHOUT_DOCKER_PREFIX,
                Some(GithubReading::Rejected(
                    GithubRejection::WhereGithubEvaluatesThePlace,
                )),
                "docker:// is missing before the image name".to_owned(),
            );
        }
        LoweringProblemKind::UnknownEvent { name } => {
            (&UNKNOWN_EVENT, format!("unknown event \"{name}\""))
        }
        LoweringProblemKind::NoYamlDocument => match document {
            DocumentKind::Workflow => (&NO_YAML_DOCUMENT, "this workflow file is empty".to_owned()),
            DocumentKind::ActionManifest => {
                (&NO_YAML_DOCUMENT, "this action file is empty".to_owned())
            }
        },
        LoweringProblemKind::AdditionalYamlDocument {
            handling: AdditionalYamlDocuments::IgnoredAfterTheFirst,
        } => {
            return (
                &ADDITIONAL_YAML_DOCUMENT,
                Some(GithubReading::AcceptedAndIgnored),
                "GitHub reads only the first YAML document and ignores everything from this \"---\" on".to_owned(),
            );
        }
        LoweringProblemKind::AdditionalYamlDocument {
            handling: AdditionalYamlDocuments::RejectTheFile,
        } => (
            &ADDITIONAL_YAML_DOCUMENT,
            "an action file with a second YAML document fails every step that uses it".to_owned(),
        ),
        LoweringProblemKind::DialectViolation {
            violation,
            document,
        } => {
            let feature = match violation {
                DialectViolation::AnchorNotSupported => "YAML anchors",
                DialectViolation::AliasNotSupported => "YAML aliases",
                DialectViolation::MergeKeyNotSupported => "YAML merge keys",
            };
            match document {
                DocumentKind::Workflow => (
                    &FILE_DIALECT_VIOLATION,
                    format!("a workflow file can't use {feature}"),
                ),
                DocumentKind::ActionManifest => (
                    &FILE_DIALECT_VIOLATION,
                    format!("an action file can't use {feature}"),
                ),
            }
        }
        LoweringProblemKind::InsertedCollectionNotExpected {
            collection,
            definition,
            ..
        } => {
            let collection = match collection {
                InsertedCollection::Mapping => "a mapping",
                InsertedCollection::Sequence => "a list",
            };
            (
                &INSERTED_COLLECTION_NOT_EXPECTED,
                format!(
                    "${{{{ insert }}}} can't take {collection} in \"{}\"",
                    definition.schema_name()
                ),
            )
        }
    };
    (code, None, statement)
}

fn quoted_list(items: &[&str]) -> String {
    items
        .iter()
        .map(|item| format!("\"{item}\""))
        .collect::<Vec<_>>()
        .join(", ")
}

fn expected_shape_name(shape: ExpectedShape) -> &'static str {
    match shape {
        ExpectedShape::Mapping => "a mapping",
        ExpectedShape::Sequence => "a list",
        ExpectedShape::String => "a string",
        ExpectedShape::Boolean => "a boolean",
        ExpectedShape::Number => "a number",
        ExpectedShape::Null => "null",
    }
}

fn found_shape_name(shape: FoundShape) -> &'static str {
    match shape {
        FoundShape::Null => "null",
        FoundShape::Boolean => "a boolean",
        FoundShape::Number => "a number",
        FoundShape::String => "a string",
        FoundShape::Sequence => "a list",
        FoundShape::Mapping => "a mapping",
    }
}

fn value_domain_name(domain: ValueDomain) -> &'static str {
    match domain {
        ValueDomain::PermissionsShorthand => "permissions",
        ValueDomain::PermissionLevel { .. } => "permission level",
        ValueDomain::WorkflowCallInputType => "workflow_call input type",
        ValueDomain::WorkflowDispatchInputType => "workflow_dispatch input type",
        ValueDomain::ConcurrencyQueue => "queue",
        ValueDomain::CacheMode => "cache-mode",
        ValueDomain::ActionRuntime => "runs.using",
        ValueDomain::CalledWorkflowSecrets => "secrets",
    }
}

fn uses_reason_message(reason: UnknownUsesReason, reference: &str) -> String {
    match reason {
        UnknownUsesReason::Empty => "\"uses\" is empty".to_owned(),
        UnknownUsesReason::ContainsExpression => {
            format!("{reference} has an expression in it, GitHub doesn't allow that in uses")
        }
        UnknownUsesReason::SelfRepositoryPathWithRef => {
            format!("{reference} is in this repository, leave out the @ref")
        }
        UnknownUsesReason::MissingRef => {
            format!("{reference} has no version, write it as owner/repo@ref")
        }
        UnknownUsesReason::RepeatedAtSign => format!("{reference} has more than one \"@\""),
        UnknownUsesReason::MissingOwner => {
            format!("{reference} has no owner, write it as owner/repo@ref")
        }
        UnknownUsesReason::EmptyOwnerRepositoryOrRef => {
            format!("{reference} has an empty owner, repository or ref")
        }
        UnknownUsesReason::UnusableHostUrl => {
            format!("{reference} is a URL, write it as owner/repo@ref")
        }
        UnknownUsesReason::PathDoesNotIdentifyRepository => {
            format!("{reference} has no owner and repository, write it as owner/repo@ref")
        }
    }
}

pub(crate) use crate::expression_rule_support::character_name as code_point;

fn scalar_style_name(style: ScalarStyle) -> &'static str {
    match style {
        ScalarStyle::Plain => "plain",
        ScalarStyle::SingleQuoted => "single-quoted",
        ScalarStyle::DoubleQuoted => "double-quoted",
        ScalarStyle::Literal(_) => "literal block",
        ScalarStyle::Folded(_) => "folded block",
    }
}

fn core_schema_kind_name(kind: CoreSchemaScalarKind) -> &'static str {
    match kind {
        CoreSchemaScalarKind::Null => "null",
        CoreSchemaScalarKind::Boolean => "a boolean",
        CoreSchemaScalarKind::Integer => "an integer",
        CoreSchemaScalarKind::FloatingPoint => "a floating-point number",
        CoreSchemaScalarKind::String => "a string",
    }
}
