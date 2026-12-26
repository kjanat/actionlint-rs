use actionlint_diagnostic::CloseSpelling;
use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::NamesGroupedByStart;
use actionlint_diagnostic::Severity;
use actionlint_diagnostic::single_close_spelling_of_grouped_names;
use actionlint_github_actions_expressions::builtin_functions::BuiltinFunction;
use actionlint_github_actions_expressions::context_names::ContextName;
use actionlint_github_actions_expressions::expression_problems::ConfigurationVariableNameDefect;
use actionlint_github_actions_expressions::expression_problems::ExpressionProblemKind;
use actionlint_github_actions_expressions::known_references::reference_path;
use actionlint_github_actions_expressions::syntax::Expression as SyntaxExpression;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_github_actions_expressions::syntax::LogicalOperator;
use actionlint_github_actions_expressions::value_types::ObjectProperties;
use actionlint_github_actions_expressions::value_types::ObjectType;
use actionlint_github_actions_expressions::value_types::ValueType;
use actionlint_project_model::github_event_payloads::EventPayloadCoverage;
use actionlint_project_model::github_event_payloads::UntypedEventPayload;
use actionlint_project_model::github_event_payloads::declared_event_names;
use actionlint_project_model::github_event_payloads::event_payload_coverage;
use actionlint_project_model::github_event_payloads::events_that_alone_carry_the_property;
use actionlint_project_model::typed_expressions::ExpressionMeaning;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_project_model::typed_expressions::ExpressionOwner;
use actionlint_rule_analysis::rule_interface::ProposedEdit;
use actionlint_rule_analysis::rule_interface::ProposedFix;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Expression;
use actionlint_source_text::ByteOffset;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::ExpressionDelimiters;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::TriggerEvent;
use actionlint_workflow_documents::model::activity_types_of;

use crate::context_availability::help_that_lists_the_contexts_of;
use crate::expression_rule_support::add_quoted_list;
use crate::expression_rule_support::analyzed_problems;
use crate::expression_rule_support::character_name;
use crate::expression_rule_support::owning_job;
use crate::expression_rule_support::owning_workflow;
use crate::expression_rule_support::quoted_list;
use crate::expression_rule_support::receiver_and_span_of_a_named_property;
use crate::expression_rule_support::receiver_of_property_at;
use crate::expression_rule_support::source_span;
use crate::needs_of_a_job_fix::needs_addition_fix;
use crate::repository_name_references::RepositoryNameCheck;
use crate::repository_name_references::RepositoryNameKind;
use crate::repository_name_references::RepositoryNames;
use crate::repository_name_references::UnlistedRepositoryName;
use crate::repository_name_references::unlisted_repository_names;
use crate::source_text_edits::close_spelling_rename;
use crate::source_text_edits::editable_source_text;
use crate::source_text_edits::misspelled_name_wording;
use crate::source_text_edits::misspelled_or_else;
use crate::source_text_edits::rename_to_close_spelling;
use crate::source_text_edits::report_with_fix_when_available;
use crate::source_text_edits::single_quotes_fit_the_scalar_around;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExpressionReference {
    pub repository_variables: RepositoryNames,
    pub repository_secrets: RepositoryNames,
}

pub const UNKNOWN_CONTEXT: RuleCode = RuleCode::new("unknown-variable", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const UNKNOWN_PROPERTY: RuleCode = RuleCode::new("unknown-property", Severity::Error);

pub const UNDOCUMENTED_EVENT_PROPERTY: RuleCode =
    RuleCode::new("undocumented-event-property", Severity::Warning);

pub const UNKNOWN_FUNCTION: RuleCode = RuleCode::new("unknown-function", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const INVALID_CONFIGURATION_VARIABLE_NAME: RuleCode =
    RuleCode::new("invalid-variable-name", Severity::Error);

pub const UNKNOWN_CONFIGURATION_VARIABLE: RuleCode =
    RuleCode::new("unknown-configuration-variable", Severity::Error);

pub const UNKNOWN_SECRET: RuleCode = RuleCode::new("unknown-secret", Severity::Error);

impl Rule for ExpressionReference {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "expression-reference",
        "Report expression contexts, properties and functions that do not exist",
        &[
            &UNKNOWN_CONTEXT,
            &UNKNOWN_PROPERTY,
            &UNDOCUMENTED_EVENT_PROPERTY,
            &UNKNOWN_FUNCTION,
            &INVALID_CONFIGURATION_VARIABLE_NAME,
            &UNKNOWN_CONFIGURATION_VARIABLE,
            &UNKNOWN_SECRET,
        ],
    );

    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        for problem in analyzed_problems(subject) {
            let span = source_span(subject.expression, problem.span);
            let rename = |written: &str, candidates: Vec<String>| {
                close_spelling_rename(
                    context,
                    span,
                    written,
                    candidates
                        .iter()
                        .map(String::as_str)
                        .filter(|candidate| is_expression_identifier(candidate)),
                )
            };
            let (code, message, fix) = match &problem.kind {
                ExpressionProblemKind::UnknownContext { spelling } => (
                    &UNKNOWN_CONTEXT,
                    misspelled_or_else(
                        spelling,
                        ContextName::ALL.iter().map(|context| context.name()),
                        || {
                            DiagnosticWording::stating(format!(
                                "\"{spelling}\" is not a context"
                            ))
                            .with_help(help_that_lists_the_contexts_of(subject.site))
                        },
                    ),
                    rename(
                        spelling,
                        ContextName::ALL
                            .iter()
                            .map(|context| context.name().to_owned())
                            .collect(),
                    ),
                ),
                ExpressionProblemKind::UnknownProperty { property, receiver } => (
                    &UNKNOWN_PROPERTY,
                    job_missing_from_needs(subject, problem.span, property)
                        .unwrap_or_else(|| {
                            unknown_property_message(subject, problem.span, property, receiver)
                        }),
                    match receiver {
                        ValueType::Object(_)
                            if names_an_existing_job_or_step(subject, problem.span, property) =>
                        {
                            job_that_needs_lacks(subject, problem.span, property).and_then(
                                |(reading_job, job)| {
                                    needs_addition_fix(context, subject.document, reading_job, job)
                                },
                            )
                        }
                        ValueType::Object(object) => existing_property_spelled_like(
                            subject,
                            problem.span,
                            property,
                            object,
                        )
                        .and_then(|close| {
                            property_rename(
                                context,
                                subject.expression.delimiters,
                                span,
                                property,
                                close,
                            )
                        }),
                        ValueType::Any
                        | ValueType::Null
                        | ValueType::Boolean
                        | ValueType::Number
                        | ValueType::String
                        | ValueType::Array(_) => None,
                    },
                ),
                ExpressionProblemKind::UndocumentedProperty { property, .. } => {
                    let events =
                        owning_workflow(subject.owner).map_or_else(Vec::new, declared_event_names);
                    (
                        &UNDOCUMENTED_EVENT_PROPERTY,
                        property_of_other_events(subject, problem.span, property, &events)
                            .unwrap_or_else(|| {
                                DiagnosticWording::stating(format!(
                                    "GitHub doesn't document \"{property}\" for {}",
                                    quoted_list(events)
                                ))
                            }),
                        None,
                    )
                }
                ExpressionProblemKind::UnknownFunction { spelling } => (
                    &UNKNOWN_FUNCTION,
                    misspelled_or_else(
                        spelling,
                        BuiltinFunction::ALL
                            .iter()
                            .map(|function| function.canonical_name()),
                        || {
                            DiagnosticWording::stating(format!(
                                "\"{spelling}\" is not a function"
                            ))
                            .with_help(format!(
                                "the functions are {}",
                                quoted_list(
                                    BuiltinFunction::ALL
                                        .iter()
                                        .map(|function| function.canonical_name())
                                )
                            ))
                        },
                    ),
                    rename(
                        spelling,
                        BuiltinFunction::ALL
                            .iter()
                            .map(|function| function.canonical_name().to_owned())
                            .collect(),
                    ),
                ),
                ExpressionProblemKind::InvalidConfigurationVariableName { name, defect } => (
                    &INVALID_CONFIGURATION_VARIABLE_NAME,
                    DiagnosticWording::stating(match defect {
                        ConfigurationVariableNameDefect::ReservedGithubPrefix => format!(
                            "variable \"{name}\" can't exist, names starting with GITHUB_ are reserved"
                        ),
                        ConfigurationVariableNameDefect::CharacterOutsideLettersDigitsAndUnderscore {
                            character,
                        } => format!(
                            "variable \"{name}\" can't exist, its name contains {}",
                            character_name(*character)
                        ),
                    }),
                    None,
                ),
                ExpressionProblemKind::ContextNotAvailable { .. }
                | ExpressionProblemKind::SpecialFunctionNotAvailable { .. }
                | ExpressionProblemKind::FunctionNameWithoutCall { .. }
                | ExpressionProblemKind::WrongArgumentCount { .. }
                | ExpressionProblemKind::EvenArgumentCountForCase { .. }
                | ExpressionProblemKind::FormatPlaceholderWithoutArgument { .. }
                | ExpressionProblemKind::InvalidFormatString { .. }
                | ExpressionProblemKind::FormatArgumentNotReferenced { .. }
                | ExpressionProblemKind::UnsupportedFormatSpecifier { .. }
                | ExpressionProblemKind::InvalidJsonArgument { .. }
                | ExpressionProblemKind::JsonMemberCollision { .. }
                | ExpressionProblemKind::LenientJsonArgument
                | ExpressionProblemKind::ArgumentTypeMismatch { .. }
                | ExpressionProblemKind::PropertyAccessOnNonObject { .. }
                | ExpressionProblemKind::PropertyFilterOnNonObjectElements { .. }
                | ExpressionProblemKind::ObjectFilterOnPrimitive { .. } => continue,
            };
            report_with_fix_when_available(report, code, span, message, fix);
        }
        report_unchecked_event_properties(subject, report);
        self.report_unlisted_repository_names(subject, report);
    }
}

impl ExpressionReference {
    fn report_unlisted_repository_names(
        &self,
        subject: &ExpressionOccurrence<'_>,
        report: &mut Reporter,
    ) {
        let analysis = match &subject.meaning {
            ExpressionMeaning::Analyzed(analysis) => analysis,
            ExpressionMeaning::NotAnalyzedBecauseOfSyntaxErrors => return,
        };
        let unlisted = match unlisted_repository_names(
            subject,
            analysis,
            &self.repository_variables,
            &self.repository_secrets,
        ) {
            RepositoryNameCheck::Checked(unlisted) => unlisted,
            RepositoryNameCheck::UnlistedNamesInADeploymentEnvironmentJob => {
                report.report_unevaluated_place(
                    subject.expression.delimited_span,
                    "cannot check the vars and secrets names of a job with a deployment environment, whose own variables and secrets the configuration does not list",
                );
                return;
            }
        };
        for UnlistedRepositoryName {
            kind,
            source_span,
            wording,
        } in unlisted
        {
            let code = match kind {
                RepositoryNameKind::ConfigurationVariable => &UNKNOWN_CONFIGURATION_VARIABLE,
                RepositoryNameKind::Secret => &UNKNOWN_SECRET,
            };
            report.report(code, source_span, wording);
        }
    }
}

pub(crate) fn reported_reference_spans(
    subject: &ExpressionOccurrence<'_>,
    repository_secrets: &RepositoryNames,
) -> Vec<Span> {
    let ExpressionMeaning::Analyzed(analysis) = &subject.meaning else {
        return Vec::new();
    };
    let problems = analysis
        .problems
        .iter()
        .filter(|problem| is_reported_as_a_reference(&problem.kind))
        .map(|problem| source_span(subject.expression, problem.span));
    let unlisted = match unlisted_repository_names(
        subject,
        analysis,
        &RepositoryNames::Undeclared,
        repository_secrets,
    ) {
        RepositoryNameCheck::Checked(unlisted) => unlisted,
        RepositoryNameCheck::UnlistedNamesInADeploymentEnvironmentJob => Vec::new(),
    };
    problems
        .chain(unlisted.into_iter().map(|name| name.source_span))
        .collect()
}

fn is_reported_as_a_reference(kind: &ExpressionProblemKind) -> bool {
    match kind {
        ExpressionProblemKind::UnknownContext { .. }
        | ExpressionProblemKind::UnknownProperty { .. }
        | ExpressionProblemKind::UndocumentedProperty { .. }
        | ExpressionProblemKind::UnknownFunction { .. }
        | ExpressionProblemKind::InvalidConfigurationVariableName { .. }
        | ExpressionProblemKind::ContextNotAvailable { .. }
        | ExpressionProblemKind::SpecialFunctionNotAvailable { .. } => true,
        ExpressionProblemKind::FunctionNameWithoutCall { .. }
        | ExpressionProblemKind::WrongArgumentCount { .. }
        | ExpressionProblemKind::EvenArgumentCountForCase { .. }
        | ExpressionProblemKind::FormatPlaceholderWithoutArgument { .. }
        | ExpressionProblemKind::InvalidFormatString { .. }
        | ExpressionProblemKind::FormatArgumentNotReferenced { .. }
        | ExpressionProblemKind::UnsupportedFormatSpecifier { .. }
        | ExpressionProblemKind::InvalidJsonArgument { .. }
        | ExpressionProblemKind::JsonMemberCollision { .. }
        | ExpressionProblemKind::LenientJsonArgument
        | ExpressionProblemKind::ArgumentTypeMismatch { .. }
        | ExpressionProblemKind::PropertyAccessOnNonObject { .. }
        | ExpressionProblemKind::PropertyFilterOnNonObjectElements { .. }
        | ExpressionProblemKind::ObjectFilterOnPrimitive { .. } => false,
    }
}

fn report_unchecked_event_properties(subject: &ExpressionOccurrence<'_>, report: &mut Reporter) {
    let Some(workflow) = owning_workflow(subject.owner) else {
        return;
    };
    let EventPayloadCoverage::Untyped(untyped) = event_payload_coverage(workflow) else {
        return;
    };
    let Some(read) = first_event_property_read(&subject.expression.expression) else {
        return;
    };
    for explanation in untyped
        .iter()
        .filter_map(|untyped| untyped_event_payload_explanation(untyped, activity_types_of))
    {
        report.report_unevaluated_place(source_span(subject.expression, read.span), explanation);
    }
}

fn untyped_event_payload_explanation(
    untyped: &UntypedEventPayload,
    supported_activity_types: fn(TriggerEvent) -> &'static [&'static str],
) -> Option<String> {
    match untyped {
        UntypedEventPayload::NoTriggers
        | UntypedEventPayload::UnrecognizedEvent
        | UntypedEventPayload::CallersEvent => None,
        UntypedEventPayload::EventOutsideTheCatalogue { name, .. } => Some(format!(
            "cannot check github.event properties under event \"{name}\", whose payload the webhook payload catalogue lacks"
        )),
        UntypedEventPayload::ActivityOutsideTheCatalogue {
            event,
            name,
            activity,
        } => supported_activity_types(*event)
            .contains(&activity.as_str())
            .then(|| {
                format!(
                    "cannot check github.event properties under event \"{name}\" with activity type \"{activity}\", whose payload the webhook payload catalogue lacks"
                )
            }),
    }
}

fn first_event_property_read(expression: &SyntaxExpression) -> Option<&SyntaxExpression> {
    let receiver = match &expression.kind {
        ExpressionKind::PropertyDereference { receiver, .. } => Some(receiver),
        ExpressionKind::IndexAccess { operand, .. } => Some(operand),
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ContextAccess(_)
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => None,
    };
    if receiver.is_some_and(|receiver| is_github_event(receiver)) {
        return Some(expression);
    }
    expression
        .children()
        .into_iter()
        .find_map(first_event_property_read)
}

fn is_github_event(expression: &SyntaxExpression) -> bool {
    reference_path(expression).is_some_and(|path| path == ["github", "event"])
}

const EVENTS_NAMED_IN_A_HELP_TEXT: usize = 4;

/// The wording for a property of `github.event` that only events without a trigger in the workflow
/// carry, such as `github.event.pull_request` in a workflow that runs on `push` alone.
fn property_of_other_events(
    subject: &ExpressionOccurrence<'_>,
    property_span: Span,
    property: &str,
    declared_events: &[&'static str],
) -> Option<DiagnosticWording> {
    let expression = &subject.expression.expression;
    let receiver = receiver_of_property_at(expression, property_span)?;
    if !is_github_event(receiver) {
        return None;
    }
    let carriers = events_that_alone_carry_the_property(property);
    if carriers.is_empty()
        || carriers
            .iter()
            .any(|carrier| declared_events.contains(carrier))
    {
        return None;
    }
    let unnamed = carriers.len().saturating_sub(EVENTS_NAMED_IN_A_HELP_TEXT);
    let named = quoted_list(carriers.iter().copied().take(EVENTS_NAMED_IN_A_HELP_TEXT));
    let carriers = match (carriers.len(), unnamed) {
        (1, _) => named,
        (_, 0) => format!("one of {named}"),
        (_, _) => format!("one of {named} and {unnamed} more"),
    };
    let removal = if is_read_before_a_fallback(expression, property_span) {
        "remove it and keep the value after ||"
    } else {
        "remove it"
    };
    let help = format!("{removal}, or run the workflow on {carriers}");
    Some(
        DiagnosticWording::stating(format!(
            "\"github.event.{property}\" is always empty, this workflow's events don't have it"
        ))
        .with_help(help),
    )
}

/// Whether the property decides an operand of `||` with another operand after it.
fn is_read_before_a_fallback(expression: &SyntaxExpression, property_span: Span) -> bool {
    let is_the_read_itself = |operand: &SyntaxExpression| {
        let mut read = operand;
        loop {
            read = match &read.kind {
                ExpressionKind::Grouping { inner } => inner,
                ExpressionKind::PropertyDereference { receiver, .. }
                | ExpressionKind::IndexAccess {
                    operand: receiver, ..
                } => {
                    if receiver_and_span_of_a_named_property(read)
                        .is_some_and(|(_, span)| span == property_span)
                    {
                        return true;
                    }
                    receiver
                }
                ExpressionKind::ObjectFilter { .. }
                | ExpressionKind::NullLiteral
                | ExpressionKind::BooleanLiteral(_)
                | ExpressionKind::IntegerLiteral(_)
                | ExpressionKind::FloatLiteral(_)
                | ExpressionKind::StringLiteral(_)
                | ExpressionKind::ContextAccess(_)
                | ExpressionKind::FunctionCall { .. }
                | ExpressionKind::LogicalNot { .. }
                | ExpressionKind::Comparison { .. }
                | ExpressionKind::LogicalChain { .. }
                | ExpressionKind::MissingAfterSyntaxError => return false,
            };
        }
    };
    let stands_before_a_fallback = match &expression.kind {
        ExpressionKind::LogicalChain {
            operator: LogicalOperator::Or,
            operands,
        } => operands
            .split_last()
            .is_some_and(|(_, earlier)| earlier.iter().any(is_the_read_itself)),
        ExpressionKind::LogicalChain {
            operator: LogicalOperator::And,
            ..
        }
        | ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ContextAccess(_)
        | ExpressionKind::PropertyDereference { .. }
        | ExpressionKind::IndexAccess { .. }
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => false,
    };
    stands_before_a_fallback
        || expression
            .children()
            .into_iter()
            .filter(|child| child.span.contains_span(property_span))
            .any(|child| is_read_before_a_fallback(child, property_span))
}

fn a_step_beside_has_the_id(owner: ExpressionOwner<'_>, id: &str) -> bool {
    match owner {
        ExpressionOwner::Step(site) => site
            .document
            .steps_of_sequence_with_id(site.owner, id)
            .filter_map(|step| step.id.as_ref())
            .any(|step_id| step_id.value.eq_ignore_ascii_case(id)),
        ExpressionOwner::Workflow { .. }
        | ExpressionOwner::Job { .. }
        | ExpressionOwner::ActionManifest { .. } => false,
    }
}

/// `(a)` gives the value of `a`, `a || b` and `a && b` that of `a` or `b`, and `case()` that of
/// one of its arguments.
fn expressions_whose_value_the_expression_can_give(
    expression: &SyntaxExpression,
) -> Vec<&SyntaxExpression> {
    let expression = expression.without_enclosing_parentheses();
    let alternatives = match &expression.kind {
        ExpressionKind::LogicalChain { operands, .. } => operands,
        ExpressionKind::FunctionCall {
            function,
            arguments,
        } if BuiltinFunction::from_spelling(&function.spelling) == Some(BuiltinFunction::Case) => {
            arguments
        }
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ContextAccess(_)
        | ExpressionKind::PropertyDereference { .. }
        | ExpressionKind::IndexAccess { .. }
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => return vec![expression],
    };
    alternatives
        .iter()
        .flat_map(expressions_whose_value_the_expression_can_give)
        .collect()
}

/// `needs` holds only the needed jobs and `steps` only the earlier steps, so an absent name can
/// still be the correct name of another job or step.
fn names_an_existing_job_or_step(
    subject: &ExpressionOccurrence<'_>,
    property_span: Span,
    property: &str,
) -> bool {
    let contexts: Vec<Vec<String>> =
        receiver_of_property_at(&subject.expression.expression, property_span)
            .map(expressions_whose_value_the_expression_can_give)
            .unwrap_or_default()
            .into_iter()
            .filter_map(reference_path)
            .collect();
    let reads = |context: &str| contexts.iter().any(|path| *path == [context]);
    let names_a_job = || subject.document.job_named(property).is_some();
    (reads("needs") && names_a_job())
        || (reads("steps") && a_step_beside_has_the_id(subject.owner, property))
}

/// The job that reads `needs` and the job that its `needs` lacks.
fn job_that_needs_lacks<'project>(
    subject: &ExpressionOccurrence<'project>,
    property_span: Span,
    property: &str,
) -> Option<(&'project Job, &'project Job)> {
    let receiver = receiver_of_property_at(&subject.expression.expression, property_span)?;
    if reference_path(receiver.without_enclosing_parentheses())? != ["needs"] {
        return None;
    }
    let job = subject.document.job_named(property)?;
    let reading_job = owning_job(subject.owner)?;
    if subject.document.is_or_needs_the_job(job, reading_job) {
        return None;
    }
    Some((reading_job, job))
}

fn job_missing_from_needs(
    subject: &ExpressionOccurrence<'_>,
    property_span: Span,
    property: &str,
) -> Option<DiagnosticWording> {
    let (reading_job, job) = job_that_needs_lacks(subject, property_span, property)?;
    Some(DiagnosticWording::stating(format!(
        "Add \"{}\" to the needs of job \"{}\". Without it, needs.{property} is always empty",
        job.id.value, reading_job.id.value
    )))
}

/// `needs` holds every name that the job lists, also a name that no job has.
fn names_a_missing_job(
    subject: &ExpressionOccurrence<'_>,
    property_span: Span,
    name: &str,
) -> bool {
    receiver_of_property_at(&subject.expression.expression, property_span)
        .and_then(|receiver| reference_path(receiver.without_enclosing_parentheses()))
        .is_some_and(|path| path == ["needs"])
        && subject.document.job_named(name).is_none()
}

fn existing_property_spelled_like<'object>(
    subject: &ExpressionOccurrence<'_>,
    property_span: Span,
    written: &str,
    object: &'object ObjectType,
) -> Option<CloseSpelling<'object>> {
    property_spelled_like(PropertyNames(object.properties()), written)
        .filter(|close| !names_a_missing_job(subject, property_span, close.candidate))
}

fn unknown_property_message(
    subject: &ExpressionOccurrence<'_>,
    property_span: Span,
    property: &str,
    receiver: &ValueType,
) -> DiagnosticWording {
    let read_from = receiver_of_property_at(&subject.expression.expression, property_span);
    let path = read_from
        .and_then(|read_from| reference_path(read_from.without_enclosing_parentheses()))
        .unwrap_or_default();
    let context: Vec<&str> = path.iter().map(String::as_str).collect();
    let names_an_existing_one = names_an_existing_job_or_step(subject, property_span, property);
    let reading_job = owning_job(subject.owner);
    let owner = reading_job.map_or_else(
        || "The action".to_owned(),
        |job| format!("Job \"{}\"", job.id.value),
    );
    let statement = match (context.as_slice(), names_an_existing_one) {
        (["steps"], true) => {
            return DiagnosticWording::stating(format!(
                "steps.{property} is empty until the step with id: {property} finishes"
            ));
        }
        (["needs"], true) => {
            let reason = match (reading_job, subject.document.job_named(property)) {
                (Some(reading_job), Some(named)) if reading_job.id == named.id => {
                    format!("job \"{property}\" can't need itself")
                }
                (Some(reading_job), _) => format!(
                    "job \"{property}\" waits for job \"{}\"",
                    reading_job.id.value
                ),
                (None, _) => format!("the needs context has no job \"{property}\""),
            };
            return DiagnosticWording::stating(format!(
                "needs.{property} is always empty because {reason}"
            ));
        }
        (["steps"], false) => format!("{owner} has no step with id: {property}"),
        (["needs"], false) => format!("The workflow has no job \"{property}\""),
        ([], _) => format!("property \"{property}\" does not exist"),
        ([_, ..], _) => format!("\"{}\" has no property \"{property}\"", context.join(".")),
    };
    let statement = DiagnosticWording::stating(statement);
    let ValueType::Object(object) = receiver else {
        return statement;
    };
    if let Some(close) = existing_property_spelled_like(subject, property_span, property, object) {
        return misspelled_name_wording(property, close.candidate);
    }
    let mut known = object
        .properties()
        .map(|property| property.spelling.as_str())
        .filter(|name| !names_a_missing_job(subject, property_span, name))
        .peekable();
    if known.peek().is_none() {
        return statement;
    }
    let mut help = match context.as_slice() {
        ["needs"] => format!("{owner} needs "),
        ["steps"] => "available step IDs: ".to_owned(),
        [..] => "the properties are ".to_owned(),
    };
    add_quoted_list(&mut help, known);
    statement.with_help(help)
}

fn is_expression_identifier(name: &str) -> bool {
    name.chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && name.chars().all(is_expression_identifier_character)
}

fn is_expression_identifier_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
}

struct PropertyNames<'object>(ObjectProperties<'object>);

impl<'object> Iterator for PropertyNames<'object> {
    type Item = &'object str;

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|property| property.spelling.as_str())
    }
}

/// An object reads names in any Unicode case, so a skip can leave out a name with a character
/// outside ASCII that has another spelling. No such name is an expression identifier.
impl NamesGroupedByStart for PropertyNames<'_> {
    fn skip_names_with_the_same_first_characters(&mut self, character_count: usize) {
        self.0
            .skip_names_with_the_same_first_characters(character_count);
    }
}

/// The one property that is a close spelling of `written` and holds only letters, digits, `-` and
/// `_`.
fn property_spelled_like<'object>(
    names: impl NamesGroupedByStart<Item = &'object str>,
    written: &str,
) -> Option<CloseSpelling<'object>> {
    single_close_spelling_of_grouped_names(written, names, |name| {
        !name.is_empty() && name.chars().all(is_expression_identifier_character)
    })
}

fn property_rename(
    context: &RuleContext<'_, Expression>,
    delimiters: ExpressionDelimiters,
    span: Span,
    written: &str,
    close: CloseSpelling<'_>,
) -> Option<ProposedFix> {
    if is_expression_identifier(close.candidate) {
        return rename_to_close_spelling(context, span, written, close);
    }
    let dot_and_property = Span::new(
        ByteOffset::new(span.start().to_u32().checked_sub(1)?),
        span.end(),
    )?;
    let yaml_stream = &context.scope().document.layout().yaml_stream;
    if delimiters == ExpressionDelimiters::StringLiteralInDollarDoubleBraces
        || editable_source_text(context, dot_and_property)? != format!(".{written}")
        || !single_quotes_fit_the_scalar_around(yaml_stream, span)
    {
        return None;
    }
    let replacement = format!("['{}']", close.candidate);
    Some(ProposedFix {
        title: format!("Rename \"{written}\" to \"{replacement}\""),
        applicability: close.difference.rename_applicability(),
        edits: vec![ProposedEdit {
            span: dot_and_property,
            replacement,
        }],
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    struct CountedNames<'object, 'count> {
        names: PropertyNames<'object>,
        read_count: &'count Cell<usize>,
    }

    impl<'object> Iterator for CountedNames<'object, '_> {
        type Item = &'object str;

        fn next(&mut self) -> Option<Self::Item> {
            self.read_count.set(self.read_count.get() + 1);
            self.names.next()
        }
    }

    impl NamesGroupedByStart for CountedNames<'_, '_> {
        fn skip_names_with_the_same_first_characters(&mut self, character_count: usize) {
            self.names
                .skip_names_with_the_same_first_characters(character_count);
        }
    }

    fn object_with_properties(names: impl IntoIterator<Item = String>) -> ObjectType {
        names
            .into_iter()
            .fold(ObjectType::strict(), |object, name| {
                object.with_property(&name, ValueType::Any)
            })
    }

    /// A thousand names of each kind already have every start that is close to the written one.
    #[test]
    fn a_misspelled_property_is_compared_with_no_more_names_when_the_object_has_ten_times_as_many()
    {
        let read_names = [1000, 10_000].map(|count| {
            let object = object_with_properties(
                (0..count).flat_map(|number| [format!("Step{number}"), format!("a step {number}")]),
            );
            let read_count = Cell::new(0);
            let names = CountedNames {
                names: PropertyNames(object.properties()),
                read_count: &read_count,
            };
            let close = property_spelled_like(names, "stp7");
            (
                close.map(|close| close.candidate.to_owned()),
                read_count.get(),
            )
        });
        similar_asserts::assert_eq!(actual: read_names[1], expected: read_names[0]);
        similar_asserts::assert_eq!(actual: read_names[0].0.as_deref(), expected: Some("Step7"));
    }

    #[test]
    fn a_misspelled_property_is_compared_only_with_names_of_identifier_characters() {
        let object = object_with_properties(
            ["build.it", "Build_it", "3-builds", "", "b\u{fc}ild-it"].map(str::to_owned),
        );
        let spelled_like = |written| {
            property_spelled_like(PropertyNames(object.properties()), written)
                .map(|close| close.candidate)
        };
        similar_asserts::assert_eq!(
            actual: ["buildit", "build-it", "3-build", "deploy"].map(spelled_like),
            expected: [Some("Build_it"), Some("Build_it"), Some("3-builds"), None]
        );
    }

    fn supports_activity_types_created_and_ready(_event: TriggerEvent) -> &'static [&'static str] {
        &["created", "ready"]
    }

    #[test]
    fn an_activity_type_outside_the_catalogue_is_noted_only_when_the_event_supports_it() {
        let untyped = |activity: &str| UntypedEventPayload::ActivityOutsideTheCatalogue {
            event: TriggerEvent::ImageVersion,
            name: "image_version",
            activity: activity.to_owned(),
        };
        similar_asserts::assert_eq!(
            actual: untyped_event_payload_explanation(
                &untyped("ready"),
                supports_activity_types_created_and_ready
            )
            .as_deref(),
            expected: Some(
                "cannot check github.event properties under event \"image_version\" with activity type \"ready\", whose payload the webhook payload catalogue lacks"
            )
        );
        similar_asserts::assert_eq!(
            actual: untyped_event_payload_explanation(
                &untyped("bogus"),
                supports_activity_types_created_and_ready
            ),
            expected: None
        );
    }
}
