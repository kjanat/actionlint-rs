use std::collections::BTreeSet;

use actionlint_expression_syntax::{Expression, ExpressionKind, LogicalOperator};
use actionlint_project_model::steps_in_sequence;
use actionlint_workflow_model::{
    ActionExecution, ActionManifest, EmbeddedExpression, InterpolatedSegment, Step, StepExecution,
    StepSequenceItems, Templated, TemplatedMappingEntry,
};

use crate::script_injection::GITHUB_SCRIPT_ACTION_PREFIX;
use crate::script_interpolation::reference_path;

const INPUTS_PREFIX: &str = "inputs.";
const STEPS_PREFIX: &str = "steps.";
const OUTPUTS_SEPARATOR: &str = ".outputs.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    WrittenLiteral,
    Reference(String),
    Computed,
}

/// Which operands of `&&` count as outcomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AndOperands {
    Every,
    /// `a && b` gives `b`, or a falsy `a`, which renders as an empty string, `false`, `0` or
    /// `null` and so holds no text of its own.
    OnlyTheLast,
}

/// `case` gives one of its branches or its fallback, and `&&` and `||` give one of their
/// operands. `format`, `join`, `toJSON` and `fromJSON` give text made of their arguments.
pub(crate) fn outcomes(expression: &Expression) -> Vec<Outcome> {
    outcomes_with(expression, AndOperands::Every)
}

fn rendered_text_outcomes(expression: &Expression) -> Vec<Outcome> {
    outcomes_with(expression, AndOperands::OnlyTheLast)
}

fn outcomes_with(expression: &Expression, and_operands: AndOperands) -> Vec<Outcome> {
    if let Some(path) = reference_path(expression) {
        return vec![Outcome::Reference(path)];
    }
    let of = |operand: &Expression| outcomes_with(operand, and_operands);
    match &expression.kind {
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_) => vec![Outcome::WrittenLiteral],
        ExpressionKind::Grouping { inner } => of(inner),
        ExpressionKind::LogicalChain {
            operator: LogicalOperator::And,
            operands,
        } if and_operands == AndOperands::OnlyTheLast => {
            operands.last().map(of).unwrap_or_default()
        }
        ExpressionKind::LogicalChain { operands, .. } => operands.iter().flat_map(of).collect(),
        ExpressionKind::FunctionCall {
            function,
            arguments,
        } => match function.case_insensitive_name().as_str() {
            "case" if arguments.len() >= 3 && arguments.len() % 2 == 1 => arguments
                .iter()
                .enumerate()
                .filter(|(index, _)| index % 2 == 1 || *index == arguments.len() - 1)
                .flat_map(|(_, argument)| of(argument))
                .collect(),
            "format" | "join" | "tojson" | "fromjson" => arguments.iter().flat_map(of).collect(),
            _ => vec![Outcome::Computed],
        },
        ExpressionKind::ContextAccess(_)
        | ExpressionKind::PropertyDereference { .. }
        | ExpressionKind::IndexAccess { .. }
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::MissingAfterSyntaxError => vec![Outcome::Computed],
    }
}

pub(crate) fn every_outcome_is_written_in_the_file(expression: &Expression) -> bool {
    outcomes(expression)
        .iter()
        .all(|outcome| *outcome == Outcome::WrittenLiteral)
}

pub(crate) fn composite_steps(manifest: &ActionManifest) -> Vec<&Step> {
    manifest
        .runs
        .iter()
        .flat_map(|runs| match &runs.execution {
            ActionExecution::Composite(composite) => composite
                .steps
                .as_ref()
                .map(|steps| steps_in_sequence(StepSequenceItems::StepsOnly(&steps.value)))
                .unwrap_or_default(),
            ActionExecution::JavaScript(_)
            | ActionExecution::Container(_)
            | ActionExecution::Plugin(_)
            | ActionExecution::Undetermined => Vec::new(),
        })
        .collect()
}

pub(crate) fn script_expressions(step: &Step) -> Vec<&Expression> {
    let StepExecution::RunScript(run) = &step.execution else {
        return Vec::new();
    };
    match &run.script {
        Some(Templated::SingleExpression(expression)) => vec![&expression.expression],
        Some(Templated::Interpolated(text)) => text
            .segments
            .iter()
            .filter_map(|segment| match segment {
                InterpolatedSegment::Expression(expression) => Some(&expression.expression),
                InterpolatedSegment::Text(_) => None,
            })
            .collect(),
        Some(Templated::Literal(_)) | None => Vec::new(),
    }
}

pub(crate) fn pasted_script_expressions(step: &Step) -> Vec<&Expression> {
    let StepExecution::UsesAction(uses_step) = &step.execution else {
        return script_expressions(step);
    };
    let calls_github_script = uses_step.uses.as_ref().is_some_and(|uses| {
        uses.text
            .value
            .to_ascii_lowercase()
            .starts_with(GITHUB_SCRIPT_ACTION_PREFIX)
    });
    let Some(Templated::Literal(inputs)) = &uses_step.inputs else {
        return Vec::new();
    };
    if !calls_github_script {
        return Vec::new();
    }
    inputs
        .value
        .entries
        .iter()
        .filter_map(|entry| match entry {
            TemplatedMappingEntry::Named { name, value }
                if name.value.eq_ignore_ascii_case("script") =>
            {
                Some(value)
            }
            TemplatedMappingEntry::Named { .. }
            | TemplatedMappingEntry::ComputedName { .. }
            | TemplatedMappingEntry::Inserted { .. } => None,
        })
        .flat_map(embedded_expressions)
        .map(|expression| &expression.expression)
        .collect()
}

pub(crate) fn embedded_expressions(value: &Templated<String>) -> Vec<&EmbeddedExpression> {
    match value {
        Templated::SingleExpression(expression) => vec![expression],
        Templated::Interpolated(text) => text
            .segments
            .iter()
            .filter_map(|segment| match segment {
                InterpolatedSegment::Expression(expression) => Some(expression),
                InterpolatedSegment::Text(_) => None,
            })
            .collect(),
        Templated::Literal(_) => Vec::new(),
    }
}

fn step_whose_output_is_read<'steps>(path: &str, steps: &[&'steps Step]) -> Option<&'steps Step> {
    let rest = path.strip_prefix(STEPS_PREFIX)?;
    let (id, _) = rest.split_once(OUTPUTS_SEPARATOR)?;
    steps.iter().copied().find(|step| {
        step.id
            .as_ref()
            .is_some_and(|step_id| step_id.value.eq_ignore_ascii_case(id))
    })
}

pub(crate) fn inputs_reaching(expression: &Expression, steps: &[&Step]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    collect_inputs_reaching(expression, steps, steps.len(), &mut names);
    names
}

fn collect_inputs_reaching(
    expression: &Expression,
    steps: &[&Step],
    remaining_depth: usize,
    names: &mut BTreeSet<String>,
) {
    for outcome in rendered_text_outcomes(expression) {
        let Outcome::Reference(path) = outcome else {
            continue;
        };
        if let Some(name) = path.strip_prefix(INPUTS_PREFIX) {
            names.insert(name.split('.').next().unwrap_or(name).to_owned());
        } else if remaining_depth > 0
            && let Some(step) = step_whose_output_is_read(&path, steps)
        {
            for script_expression in script_expressions(step) {
                collect_inputs_reaching(script_expression, steps, remaining_depth - 1, names);
            }
        }
    }
}

pub(crate) fn every_outcome_comes_from_the_file_or_the_caller(
    expression: &Expression,
    steps: &[&Step],
) -> bool {
    comes_from_the_file_or_the_caller(expression, steps, steps.len())
}

fn comes_from_the_file_or_the_caller(
    expression: &Expression,
    steps: &[&Step],
    remaining_depth: usize,
) -> bool {
    outcomes(expression).iter().all(|outcome| match outcome {
        Outcome::WrittenLiteral => true,
        Outcome::Computed => false,
        Outcome::Reference(path) if path.starts_with(INPUTS_PREFIX) => true,
        Outcome::Reference(path) => {
            remaining_depth > 0
                && step_whose_output_is_read(path, steps).is_some_and(|step| {
                    let expressions = script_expressions(step);
                    !expressions.is_empty()
                        && expressions.iter().all(|script_expression| {
                            comes_from_the_file_or_the_caller(
                                script_expression,
                                steps,
                                remaining_depth - 1,
                            )
                        })
                })
        }
    })
}
