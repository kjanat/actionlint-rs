use std::collections::BTreeSet;

use actionlint_expression_syntax::{Expression, ExpressionKind};
use actionlint_project_model::steps_in_sequence;
use actionlint_workflow_model::{
    ActionExecution, ActionManifest, InterpolatedSegment, Step, StepExecution, StepSequenceItems,
    Templated,
};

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

/// `case` gives one of its branches or its fallback, and `&&` and `||` give one of their
/// operands. `format`, `join`, `toJSON` and `fromJSON` give text made of their arguments.
pub(crate) fn outcomes(expression: &Expression) -> Vec<Outcome> {
    if let Some(path) = reference_path(expression) {
        return vec![Outcome::Reference(path)];
    }
    match &expression.kind {
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_) => vec![Outcome::WrittenLiteral],
        ExpressionKind::Grouping { inner } => outcomes(inner),
        ExpressionKind::LogicalChain { operands, .. } => {
            operands.iter().flat_map(outcomes).collect()
        }
        ExpressionKind::FunctionCall {
            function,
            arguments,
        } => match function.case_insensitive_name().as_str() {
            "case" if arguments.len() >= 3 && arguments.len() % 2 == 1 => arguments
                .iter()
                .enumerate()
                .filter(|(index, _)| index % 2 == 1 || *index == arguments.len() - 1)
                .flat_map(|(_, argument)| outcomes(argument))
                .collect(),
            "format" | "join" | "tojson" | "fromjson" => {
                arguments.iter().flat_map(outcomes).collect()
            }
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
    for outcome in outcomes(expression) {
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
