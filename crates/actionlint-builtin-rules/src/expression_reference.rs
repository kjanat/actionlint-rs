use actionlint_diagnostic::{DiagnosticWording, GithubRejection, Severity, single_close_spelling};
use actionlint_github_actions_expressions::builtin_functions::BuiltinFunction;
use actionlint_github_actions_expressions::context_names::ContextName;
use actionlint_github_actions_expressions::expression_problems::{
    ConfigurationVariableNameDefect, ExpressionProblemKind,
};
use actionlint_github_actions_expressions::syntax::{
    Expression as SyntaxExpression, ExpressionKind, LogicalOperator,
};
use actionlint_github_actions_expressions::value_types::{ObjectType, ValueType};
use actionlint_project_model::github_event_payloads::{
    EventPayloadCoverage, UntypedEventPayload, declared_event_names, event_payload_coverage,
    events_that_alone_carry_the_property,
};
use actionlint_project_model::typed_expressions::{
    ExpressionMeaning, ExpressionOccurrence, ExpressionOwner,
};
use actionlint_rule_analysis::rule_interface::{
    ProposedEdit, ProposedFix, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_rule_analysis::subjects::Expression;
use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_documents::model::{
    ExpressionDelimiters, Job, Step, TriggerEvent, activity_types_of, steps_in_sequence,
};
use actionlint_yaml_syntax::{ScalarStyle, YamlStream};

use crate::expression_rule_support::{
    analyzed_problems, character_name, owning_job, owning_workflow, quoted_list,
    receiver_and_span_of_a_named_property, receiver_of_property_at, reference_path, source_span,
};
use crate::repository_name_references::{
    RepositoryNameCheck, RepositoryNameKind, RepositoryNames, UnlistedRepositoryName,
    unlisted_repository_names,
};
use crate::source_text_edits::{
    close_spelling_rename, editable_source_text, report_with_fix_when_available,
};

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
                    DiagnosticWording::stating(format!("\"{spelling}\" is not a context")).with_help(
                        format!(
                            "the contexts are {}",
                            quoted_list(ContextName::ALL.iter().map(|context| context.name()))
                        ),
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
                        .unwrap_or_else(|| unknown_property_message(property, receiver)),
                    match receiver {
                        ValueType::Object(_)
                            if names_an_existing_job_or_step(subject, problem.span, property) =>
                        {
                            None
                        }
                        ValueType::Object(object) => property_rename(
                            context,
                            subject.expression.delimiters,
                            span,
                            property,
                            &known_property_names(object),
                        ),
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
                                    "property \"{property}\" is absent from the webhook payload documentation of {}",
                                    quoted_list(events)
                                ))
                            }),
                        None,
                    )
                }
                ExpressionProblemKind::UnknownFunction { spelling } => (
                    &UNKNOWN_FUNCTION,
                    DiagnosticWording::stating(format!("\"{spelling}\" is not a function")).with_help(
                        format!(
                            "the functions are {}",
                            quoted_list(
                                BuiltinFunction::ALL
                                    .iter()
                                    .map(|function| function.canonical_name())
                            )
                        ),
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
                            "configuration variable \"{name}\" cannot exist because names starting with GITHUB_ are reserved"
                        ),
                        ConfigurationVariableNameDefect::CharacterOutsideLettersDigitsAndUnderscore {
                            character,
                        } => format!(
                            "configuration variable \"{name}\" cannot exist because names hold only letters, digits and \"_\", and it contains {}",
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
    let ExpressionKind::PropertyDereference { receiver, property } = &expression.kind else {
        return false;
    };
    let ExpressionKind::ContextAccess(context) = &receiver.kind else {
        return false;
    };
    context.case_insensitive_name() == "github" && property.case_insensitive_name() == "event"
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
            "\"github.event.{property}\" is always empty, no event of this workflow carries it"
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
            .any(|child| is_read_before_a_fallback(child, property_span))
}

fn job_named<'workflow>(jobs: &'workflow [Job], name: &str) -> Option<&'workflow Job> {
    jobs.iter()
        .find(|job| job.id.value.eq_ignore_ascii_case(name))
}

fn job_and_every_job_it_needs<'workflow>(
    jobs: &'workflow [Job],
    job: &'workflow Job,
) -> Vec<&'workflow Job> {
    let mut found = vec![job];
    let mut next = 0;
    while let Some(job) = found.get(next).copied() {
        next += 1;
        for needed in job.needs.iter().flat_map(|needs| &needs.job_ids) {
            if let Some(needed) = job_named(jobs, &needed.value)
                && !found.iter().any(|known| known.id.value == needed.id.value)
            {
                found.push(needed);
            }
        }
    }
    found
}

fn steps_beside<'project>(owner: ExpressionOwner<'project>) -> Vec<&'project Step> {
    match owner {
        ExpressionOwner::Step(site) => site
            .owner
            .step_sequence()
            .map(|sequence| steps_in_sequence(sequence.items))
            .unwrap_or_default(),
        ExpressionOwner::Workflow { .. }
        | ExpressionOwner::Job { .. }
        | ExpressionOwner::ActionManifest { .. } => Vec::new(),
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
    let names_a_job = || {
        owning_workflow(subject.owner)
            .and_then(|workflow| workflow.jobs.as_ref())
            .is_some_and(|jobs| job_named(&jobs.jobs, property).is_some())
    };
    let names_a_step = || {
        steps_beside(subject.owner)
            .iter()
            .filter_map(|step| step.id.as_ref())
            .any(|id| id.value.eq_ignore_ascii_case(property))
    };
    (reads("needs") && names_a_job()) || (reads("steps") && names_a_step())
}

fn job_missing_from_needs(
    subject: &ExpressionOccurrence<'_>,
    property_span: Span,
    property: &str,
) -> Option<DiagnosticWording> {
    let receiver = receiver_of_property_at(&subject.expression.expression, property_span)?;
    if reference_path(receiver.without_enclosing_parentheses())? != ["needs"] {
        return None;
    }
    let jobs = &owning_workflow(subject.owner)?.jobs.as_ref()?.jobs;
    let job = job_named(jobs, property)?;
    let reading_job = owning_job(subject.owner)?;
    if job_and_every_job_it_needs(jobs, job)
        .iter()
        .any(|needed| needed.id.value == reading_job.id.value)
    {
        return None;
    }
    Some(
        DiagnosticWording::stating(format!(
            "\"needs.{property}\" is always empty, \"{}\" is missing from the needs of this job",
            job.id.value
        ))
        .with_help(format!("add \"{}\" to needs", job.id.value)),
    )
}

fn unknown_property_message(property: &str, receiver: &ValueType) -> DiagnosticWording {
    let statement = DiagnosticWording::stating(format!("property \"{property}\" does not exist"));
    let ValueType::Object(object) = receiver else {
        return statement;
    };
    let known = known_property_names(object);
    if known.is_empty() {
        statement.with_help("this object has no properties")
    } else {
        statement.with_help(format!(
            "the properties are {}",
            quoted_list(known.iter().map(String::as_str))
        ))
    }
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

fn property_rename(
    context: &RuleContext<'_, Expression>,
    delimiters: ExpressionDelimiters,
    span: Span,
    written: &str,
    known_properties: &[String],
) -> Option<ProposedFix> {
    let candidates = known_properties
        .iter()
        .map(String::as_str)
        .filter(|candidate| {
            !candidate.is_empty() && candidate.chars().all(is_expression_identifier_character)
        });
    let close = single_close_spelling(written, candidates.clone())?;
    if is_expression_identifier(close.candidate) {
        return close_spelling_rename(context, span, written, candidates);
    }
    let dot_and_property = Span::new(
        ByteOffset::new(span.start().to_u32().checked_sub(1)?),
        span.end(),
    )?;
    let yaml_stream = &context.scope().document.layout().yaml_stream;
    if delimiters == ExpressionDelimiters::StringLiteralInDollarDoubleBraces
        || editable_source_text(context, dot_and_property)? != format!(".{written}")
        || !bracket_access_fits_the_scalar_around(yaml_stream, span)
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

/// YAML reads `[`, `]` and `'` as written in a plain scalar outside a flow collection, in a
/// double-quoted scalar and in a block scalar.
fn bracket_access_fits_the_scalar_around(yaml_stream: &YamlStream, span: Span) -> bool {
    let Some(found) = yaml_stream.node_at_span(span) else {
        return false;
    };
    let Some(scalar) = found.node.as_scalar() else {
        return false;
    };
    match scalar.style {
        ScalarStyle::Plain => !found.is_inside_a_flow_collection(),
        ScalarStyle::DoubleQuoted | ScalarStyle::Literal(_) | ScalarStyle::Folded(_) => true,
        ScalarStyle::SingleQuoted => false,
    }
}

fn known_property_names(object: &ObjectType) -> Vec<String> {
    object
        .properties()
        .map(|property| property.spelling.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
