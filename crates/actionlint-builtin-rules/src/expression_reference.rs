use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_expression_semantics::{
    ConfigurationVariableNameDefect, ContextName, ExpressionProblemKind, ObjectType, ValueType,
};
use actionlint_rule_api::{
    Expression, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
    RunEffectEvidence,
};
use actionlint_semantic_facts::{
    ExpressionOccurrence, ExpressionOwner, StepSite, declared_event_names,
};
use actionlint_workflow_model::{StepSequenceOwner, Workflow};

use crate::expression_rule_support::{analyzed_problems, character_name, quoted_list, source_span};
use crate::github_probe_runs;
use crate::pinned_sources;

pub struct ExpressionReference;

pub const UNKNOWN_CONTEXT: RuleCode = RuleCode {
    name: "unknown-variable",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::UNKNOWN_VARIABLE_PROBE],
        },
    ),
};

pub const UNKNOWN_PROPERTY: RuleCode = RuleCode {
    name: "unknown-property",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const UNDOCUMENTED_EVENT_PROPERTY: RuleCode = RuleCode {
    name: "undocumented-event-property",
    default_severity: Severity::Warning,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const UNKNOWN_FUNCTION: RuleCode = RuleCode {
    name: "unknown-function",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        pinned_sources::actions_runner_line("src/Sdk/Expressions/ExpressionParser.cs", 126),
    ),
};

pub const INVALID_CONFIGURATION_VARIABLE_NAME: RuleCode = RuleCode {
    name: "invalid-variable-name",
    default_severity: Severity::Error,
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
        ],
    };

    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        for problem in analyzed_problems(subject) {
            let (code, message) = match &problem.kind {
                ExpressionProblemKind::UnknownContext { spelling } => (
                    &UNKNOWN_CONTEXT,
                    DiagnosticWording::stating(format!("\"{spelling}\" is not a context")).with_help(
                        format!(
                            "the contexts are {}",
                            quoted_list(ContextName::ALL.iter().map(|context| context.name()))
                        ),
                    ),
                ),
                ExpressionProblemKind::UnknownProperty { property, receiver } => (
                    &UNKNOWN_PROPERTY,
                    unknown_property_message(property, receiver),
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
            report.report(code, source_span(subject.expression, problem.span), message);
        }
    }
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

fn known_property_names(object: &ObjectType) -> Vec<String> {
    object
        .properties()
        .map(|property| property.spelling.clone())
        .collect()
}
