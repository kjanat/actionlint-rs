use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_expression_semantics::{
    ConfigurationVariableNameDefect, ContextName, ExpressionProblemKind, ObjectType, ValueType,
};
use actionlint_expression_syntax::{Expression as SyntaxExpression, ExpressionKind};
use actionlint_rule_api::{
    Expression, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
    RunEffectEvidence,
};
use actionlint_semantic_facts::{
    EventPayloadCoverage, ExpressionMeaning, ExpressionOccurrence, ExpressionOwner, StepSite,
    UntypedEventPayload, declared_event_names, event_payload_coverage,
};
use actionlint_workflow_lowering::activity_types_of;
use actionlint_workflow_model::{StepSequenceOwner, TriggerEvent, Workflow};

use crate::expression_rule_support::{analyzed_problems, character_name, quoted_list, source_span};
use crate::github_probe_runs;
use crate::pinned_sources;
use crate::repository_name_references::{
    RepositoryNameCheck, RepositoryNameKind, RepositoryNames, UnlistedRepositoryName,
    unlisted_repository_names,
};
use crate::source_text_edits::{close_spelling_rename, report_with_fix_when_available};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExpressionReference {
    pub repository_variables: RepositoryNames,
    pub repository_secrets: RepositoryNames,
}

pub const UNKNOWN_CONTEXT: RuleCode = RuleCode {
    name: "unknown-variable",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::UNKNOWN_VARIABLE_PROBE],
        },
    ),
};

pub const UNKNOWN_PROPERTY: RuleCode = RuleCode {
    name: "unknown-property",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const UNDOCUMENTED_EVENT_PROPERTY: RuleCode = RuleCode {
    name: "undocumented-event-property",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const UNKNOWN_FUNCTION: RuleCode = RuleCode {
    name: "unknown-function",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        pinned_sources::actions_runner_line("src/Sdk/Expressions/ExpressionParser.cs", 126),
    ),
};

pub const INVALID_CONFIGURATION_VARIABLE_NAME: RuleCode = RuleCode {
    name: "invalid-variable-name",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const UNKNOWN_CONFIGURATION_VARIABLE: RuleCode = RuleCode {
    name: "unknown-configuration-variable",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const UNKNOWN_SECRET: RuleCode = RuleCode {
    name: "unknown-secret",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for ExpressionReference {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "expression-reference",
        description: "Report expression contexts, properties and functions that do not exist",
        codes: &[
            &UNKNOWN_CONTEXT,
            &UNKNOWN_PROPERTY,
            &UNDOCUMENTED_EVENT_PROPERTY,
            &UNKNOWN_FUNCTION,
            &INVALID_CONFIGURATION_VARIABLE_NAME,
            &UNKNOWN_CONFIGURATION_VARIABLE,
            &UNKNOWN_SECRET,
        ],
        code_families: &[],
    };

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
                    unknown_property_message(property, receiver),
                    match receiver {
                        ValueType::Object(object) => rename(property, known_property_names(object)),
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
                        DiagnosticWording::stating(format!(
                            "property \"{property}\" is absent from the webhook payload documentation of {}",
                            quoted_list(events)
                        )),
                        None,
                    )
                }
                ExpressionProblemKind::UnknownFunction { spelling } => (
                    &UNKNOWN_FUNCTION,
                    DiagnosticWording::stating(format!("\"{spelling}\" is not a function")).with_help(
                        format!(
                            "the functions are {}",
                            quoted_list(
                                actionlint_expression_semantics::BuiltinFunction::ALL
                                    .iter()
                                    .map(|function| function.canonical_name())
                            )
                        ),
                    ),
                    rename(
                        spelling,
                        actionlint_expression_semantics::BuiltinFunction::ALL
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
                | ExpressionProblemKind::IndexAccessOnNonCollection { .. }
                | ExpressionProblemKind::CompositeIndex { .. }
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
                report.report_skipped_analysis(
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
        report.report_skipped_analysis(source_span(subject.expression, read.span), explanation);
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

fn owning_workflow(owner: ExpressionOwner<'_>) -> Option<&Workflow> {
    match owner {
        ExpressionOwner::Workflow { workflow }
        | ExpressionOwner::Job { workflow, .. }
        | ExpressionOwner::Step(StepSite {
            owner: StepSequenceOwner::Job { workflow, .. },
            ..
        }) => Some(workflow),
        ExpressionOwner::Step(StepSite {
            owner: StepSequenceOwner::CompositeAction { .. },
            ..
        })
        | ExpressionOwner::ActionManifest { .. } => None,
    }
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
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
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
