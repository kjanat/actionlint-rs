use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;

use actionlint_github_actions_expressions::constant_condition_truth::ConditionTruth;
use actionlint_github_actions_expressions::constant_condition_truth::constant_condition_truth;
use actionlint_github_actions_expressions::constant_evaluation::ConstantValue;
use actionlint_github_actions_expressions::constant_evaluation::evaluate_constant;
use actionlint_github_actions_expressions::runner_values::RunnerExpressionValue;
use actionlint_github_actions_expressions::syntax::Expression;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_github_actions_expressions::syntax::LogicalOperator;
use actionlint_github_actions_expressions::taint::TaintSource;
use actionlint_github_actions_expressions::taint::tainted_values_in_rendered_text;
use actionlint_project_model::DefaultShell;
use actionlint_project_model::EffectiveShell;
use actionlint_project_model::ReadingsByKey;
use actionlint_project_model::SettingOrigin;
use actionlint_project_model::step_shells::CustomShells;
use actionlint_project_model::step_shells::ShellProgramLookup;
use actionlint_project_model::step_shells::StepShellPlace;
use actionlint_project_model::step_shells::possible_step_shells;
use actionlint_run_script_reading::RunnerFile;
use actionlint_run_script_reading::ScriptReaderChoice;
use actionlint_run_script_reading::distinct_script_reader_choices;
use actionlint_run_script_reading::literal_runner_file_contents;
use actionlint_run_script_reading::read_script;
use actionlint_workflow_documents::model::ActionExecution;
use actionlint_workflow_documents::model::ActionManifest;
use actionlint_workflow_documents::model::EmbeddedExpression;
use actionlint_workflow_documents::model::InterpolatedSegment;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model_queries::RunnerKnowledge;
use actionlint_workflow_documents::model_queries::UndeterminedRunnerPlatform;

use crate::runner_file_records::runner_file_record_values;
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
/// operands. `format`, `join`, `toJSON` and `fromJSON` give text made of their arguments, and a
/// property, index or filter of a value gives part of that value.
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
            operator: LogicalOperator::Or,
            operands,
        } => {
            let chosen = operands
                .iter()
                .position(|operand| constant_condition_truth(operand) == ConditionTruth::AlwaysTrue)
                .map_or(operands.len(), |truthy| truthy + 1);
            operands[..chosen].iter().flat_map(of).collect()
        }
        ExpressionKind::LogicalChain {
            operator: LogicalOperator::And,
            operands,
        } => match operands
            .iter()
            .position(|operand| constant_condition_truth(operand) == ConditionTruth::AlwaysFalse)
        {
            Some(_) if and_operands == AndOperands::OnlyTheLast => vec![Outcome::WrittenLiteral],
            Some(falsy) => operands[..=falsy].iter().flat_map(of).collect(),
            None if and_operands == AndOperands::OnlyTheLast => {
                operands.last().map(of).unwrap_or_default()
            }
            None => operands.iter().flat_map(of).collect(),
        },
        ExpressionKind::FunctionCall {
            function,
            arguments,
        } => match function.case_insensitive_name().as_str() {
            "case" if arguments.len() >= 3 && arguments.len() % 2 == 1 => {
                let mut reachable = Vec::new();
                let (pairs, fallback) = arguments.as_chunks::<2>();
                for [condition, value] in pairs {
                    match constant_condition_truth(condition) {
                        ConditionTruth::AlwaysTrue => {
                            reachable.extend(of(value));
                            return reachable;
                        }
                        ConditionTruth::AlwaysFalse => {}
                        ConditionTruth::DecidedAtRuntime => reachable.extend(of(value)),
                    }
                }
                reachable.extend(fallback.iter().flat_map(of));
                reachable
            }
            "join"
                if arguments.first().is_some_and(|items| {
                    matches!(
                        evaluate_constant(items),
                        ConstantValue::Known(items)
                            if !matches!(&items, RunnerExpressionValue::Array(elements) if elements.len() > 1)
                    )
                }) =>
            {
                arguments.first().map(of).unwrap_or_default()
            }
            "join" | "tojson" => arguments
                .iter()
                .flat_map(|argument| of(without_object_filters(argument)))
                .collect(),
            "format" | "fromjson" => arguments.iter().flat_map(of).collect(),
            _ => vec![Outcome::Computed],
        },
        ExpressionKind::ObjectFilter { .. } => vec![Outcome::WrittenLiteral],
        ExpressionKind::PropertyDereference {
            receiver: operand, ..
        } => of(operand),
        ExpressionKind::IndexAccess { operand, .. } => of(without_object_filters(operand)),
        ExpressionKind::ContextAccess(_)
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::MissingAfterSyntaxError => vec![Outcome::Computed],
    }
}

/// An object filter such as `inputs.payload.*` gives an array, which renders as `Array`. Its
/// elements reach text through an index, `join` or `toJSON`.
fn without_object_filters(expression: &Expression) -> &Expression {
    match &expression.kind {
        ExpressionKind::ObjectFilter { receiver } => without_object_filters(receiver),
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ContextAccess(_)
        | ExpressionKind::PropertyDereference { .. }
        | ExpressionKind::IndexAccess { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => expression,
    }
}

pub(crate) fn every_outcome_is_written_in_the_file(expression: &Expression) -> bool {
    outcomes(expression)
        .iter()
        .all(|outcome| *outcome == Outcome::WrittenLiteral)
}

pub(crate) fn steps_of_composite_action(manifest: &ActionManifest) -> &[Step] {
    match manifest.runs.as_ref().map(|runs| &runs.execution) {
        Some(ActionExecution::Composite(composite)) => composite
            .steps
            .as_ref()
            .map_or(&[], |steps| steps.value.as_slice()),
        Some(
            ActionExecution::JavaScript(_)
            | ActionExecution::Container(_)
            | ActionExecution::Plugin(_)
            | ActionExecution::Undetermined,
        )
        | None => &[],
    }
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

pub(crate) fn embedded_expressions<T>(value: &Templated<T>) -> Vec<&EmbeddedExpression> {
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

/// The runner pastes each template value into the script text before the interpreter reads it.
/// A private-use character pair marks each value in the text that the script reader reads.
const TEMPLATE_VALUE_START: char = '\u{E000}';
const TEMPLATE_VALUE_END: char = '\u{E001}';

pub(crate) fn inputs_reaching(expression: &Expression) -> BTreeSet<String> {
    rendered_text_outcomes(expression)
        .into_iter()
        .filter_map(|outcome| match outcome {
            Outcome::Reference(path) => path
                .strip_prefix(INPUTS_PREFIX)
                .map(|name| name.split('.').next().unwrap_or(name).to_owned()),
            Outcome::WrittenLiteral | Outcome::Computed => None,
        })
        .collect()
}

/// The step outputs whose values reach the rendered text of `expression`, as `(step id, output)`
/// in lower case.
pub(crate) fn step_outputs_reaching(expression: &Expression) -> BTreeSet<(String, String)> {
    rendered_text_outcomes(expression)
        .into_iter()
        .filter_map(|outcome| match outcome {
            Outcome::Reference(path) => {
                let rest = path.strip_prefix(STEPS_PREFIX)?;
                let (id, name) = rest.split_once(OUTPUTS_SEPARATOR)?;
                let name = name.split('.').next().unwrap_or(name);
                Some((id.to_owned(), name.to_owned()))
            }
            Outcome::WrittenLiteral | Outcome::Computed => None,
        })
        .collect()
}

/// The inputs of `manifest` whose values reach the rendered text of `expression`, in lower case. A
/// read of the whole `inputs` context, such as `inputs[inputs.which]`, reaches every input.
pub(crate) fn inputs_of_the_action_reaching(
    manifest: &ActionManifest,
    expression: &Expression,
) -> BTreeSet<String> {
    let mut inputs = inputs_reaching(expression);
    let reads_every_input = rendered_text_outcomes(expression)
        .iter()
        .any(|outcome| matches!(outcome, Outcome::Reference(path) if path == "inputs"));
    if reads_every_input {
        inputs.extend(
            manifest
                .inputs
                .iter()
                .flat_map(|section| &section.declarations)
                .map(|input| input.id.value.to_ascii_lowercase()),
        );
    }
    inputs
}

/// The names of the `env` variables whose values reach the rendered text of `expression`, in lower
/// case.
pub(crate) fn environment_variables_reaching(expression: &Expression) -> BTreeSet<String> {
    rendered_text_outcomes(expression)
        .into_iter()
        .filter_map(|outcome| match outcome {
            Outcome::Reference(path) => path
                .strip_prefix("env.")
                .map(|name| name.split('.').next().unwrap_or(name).to_owned()),
            Outcome::WrittenLiteral | Outcome::Computed => None,
        })
        .collect()
}

/// An output of a run step of a composite action comes from the action file or the caller when
/// the step writes known records to `GITHUB_OUTPUT` and the record of that output holds only
/// such values.
/// An input counts unless its default holds untrusted input or a secret, which reaches the script
/// when a caller omits the input.
#[derive(Debug)]
pub(crate) struct CallerSuppliedValues {
    first_step_by_lowercase_id: HashMap<String, usize>,
    inputs_with_untrusted_defaults: BTreeSet<String>,
    written_outputs_of_steps: ReadingsByKey<usize, Option<WrittenOutputs>>,
    verdicts_of_outputs: RefCell<HashMap<(usize, String), bool>>,
}

impl CallerSuppliedValues {
    pub(crate) fn of(manifest: &ActionManifest) -> Self {
        let mut first_step_by_lowercase_id = HashMap::new();
        for (index, step) in steps_of_composite_action(manifest).iter().enumerate() {
            if let Some(id) = &step.id {
                first_step_by_lowercase_id
                    .entry(id.value.to_ascii_lowercase())
                    .or_insert(index);
            }
        }
        Self {
            first_step_by_lowercase_id,
            inputs_with_untrusted_defaults: tainted_input_defaults(manifest).into_keys().collect(),
            written_outputs_of_steps: ReadingsByKey::default(),
            verdicts_of_outputs: RefCell::new(HashMap::new()),
        }
    }

    /// `manifest` is the one that [`Self::of`] read.
    pub(crate) fn every_outcome_comes_from_the_file_or_the_caller(
        &self,
        manifest: &ActionManifest,
        expression: &Expression,
    ) -> bool {
        outcomes(expression).iter().all(|outcome| match outcome {
            Outcome::WrittenLiteral => true,
            Outcome::Computed => false,
            Outcome::Reference(path) => match path.strip_prefix(INPUTS_PREFIX) {
                Some(input) => !self
                    .inputs_with_untrusted_defaults
                    .contains(input.split('.').next().unwrap_or(input)),
                None => self.output_comes_from_the_file_or_the_caller(manifest, path),
            },
        })
    }

    fn output_comes_from_the_file_or_the_caller(
        &self,
        manifest: &ActionManifest,
        path: &str,
    ) -> bool {
        let Some(output) = self.output_read(path) else {
            return false;
        };
        let known = self.verdicts_of_outputs.borrow().get(&output).copied();
        if let Some(verdict) = known {
            return verdict;
        }
        self.verdicts_of_outputs
            .borrow_mut()
            .insert(output.clone(), false);
        let verdict = steps_of_composite_action(manifest)
            .get(output.0)
            .is_some_and(|step| {
                let written = self
                    .written_outputs_of_steps
                    .get_or_read(output.0, || WrittenOutputs::of(step));
                written
                    .as_ref()
                    .as_ref()
                    .and_then(|written| written.values_of(step, &output.1))
                    .is_some_and(|expressions| {
                        expressions.into_iter().all(|expression| {
                            self.every_outcome_comes_from_the_file_or_the_caller(
                                manifest, expression,
                            )
                        })
                    })
            });
        self.verdicts_of_outputs
            .borrow_mut()
            .insert(output, verdict);
        verdict
    }

    fn output_read(&self, path: &str) -> Option<(usize, String)> {
        let rest = path.strip_prefix(STEPS_PREFIX)?;
        let (id, name) = rest.split_once(OUTPUTS_SEPARATOR)?;
        let index = self
            .first_step_by_lowercase_id
            .get(&id.to_ascii_lowercase())?;
        Some((*index, name.to_ascii_lowercase()))
    }
}

/// The untrusted values and secrets in the default of each input of an action, by the input name
/// in lower case. The default reaches the action when a caller omits the input.
pub(crate) fn tainted_input_defaults(
    manifest: &ActionManifest,
) -> BTreeMap<String, Vec<TaintSource>> {
    manifest
        .inputs
        .iter()
        .flat_map(|section| &section.declarations)
        .filter_map(|input| {
            let sources: Vec<TaintSource> = embedded_expressions(input.default.as_ref()?)
                .into_iter()
                .flat_map(|expression| tainted_values_in_rendered_text(&expression.expression))
                .map(|tainted| tainted.source)
                .collect();
            (!sources.is_empty()).then(|| (input.id.value.to_ascii_lowercase(), sources))
        })
        .collect()
}

/// What a run step writes to `GITHUB_OUTPUT` under each of its possible shells, when the reader can
/// read every one of those writes.
#[derive(Debug)]
pub(crate) struct WrittenOutputs {
    /// For each shell the last record of each output, by its name in lower case.
    records_of_each_shell: Vec<HashMap<String, RecordValue>>,
}

/// The segments of the script whose template values the value of a record holds, or `None` when a
/// record holds a part of a template value.
type RecordValue = Option<Vec<usize>>;

impl WrittenOutputs {
    pub(crate) fn of(step: &Step) -> Option<Self> {
        let StepExecution::RunScript(run) = &step.execution else {
            return None;
        };
        let runner = RunnerKnowledge::undetermined(
            UndeterminedRunnerPlatform::CompositeActionWithoutAKnownCaller,
        );
        let possible_shells = possible_step_shells(
            EffectiveShell::Selected {
                selection: run.shell.as_ref()?,
                origin: SettingOrigin::Step,
            },
            runner.platform,
            ShellProgramLookup::IgnoringCaseOrUnmeasured,
            StepShellPlace::CompositeActionStep {
                default_shell: DefaultShell::OfTheRunner { runner },
            },
        );
        let text = marked_script_text(run.script.as_ref()?)?;
        let records_of_each_shell =
            distinct_script_reader_choices(&possible_shells, &CustomShells::default())
                .into_iter()
                .map(|choice| {
                    let ScriptReaderChoice::ReadsTheScriptAs(language) = choice else {
                        return None;
                    };
                    let reading = read_script(&text, language);
                    let written = literal_runner_file_contents(&reading.runner_file_writes)
                        .into_iter()
                        .find(|contents| contents.file == RunnerFile::Output)?;
                    Some(
                        runner_file_record_values(&written.text)?
                            .into_iter()
                            .map(|(name, value)| (name.to_ascii_lowercase(), marked_values(&value)))
                            .collect(),
                    )
                })
                .collect::<Option<_>>()?;
        Some(Self {
            records_of_each_shell,
        })
    }

    /// The template values in the last record of an output under any of the shells, or `None` when
    /// the step writes no such record under one of them. `step` is the one that [`Self::of`] read.
    pub(crate) fn values_of<'step>(
        &self,
        step: &'step Step,
        output: &str,
    ) -> Option<Vec<&'step Expression>> {
        let StepExecution::RunScript(run) = &step.execution else {
            return None;
        };
        let segments = match run.script.as_ref()? {
            Templated::Interpolated(text) => text.segments.as_slice(),
            Templated::Literal(_) | Templated::SingleExpression(_) => &[],
        };
        let name = output.to_ascii_lowercase();
        let mut values = Vec::new();
        for records in &self.records_of_each_shell {
            for index in records.get(&name)?.as_ref()? {
                match segments.get(*index)? {
                    InterpolatedSegment::Expression(expression) => {
                        values.push(&expression.expression);
                    }
                    InterpolatedSegment::Text(_) => return None,
                }
            }
        }
        Some(values)
    }
}

/// The text of the script with the number of the segment, between two marks, in the place of each
/// template value.
fn marked_script_text(script: &Templated<String>) -> Option<String> {
    match script {
        Templated::Literal(text) => Some(text.value.clone()),
        Templated::SingleExpression(_) => None,
        Templated::Interpolated(text) => {
            let mut marked = String::new();
            for (index, segment) in text.segments.iter().enumerate() {
                match segment {
                    InterpolatedSegment::Text(text) => {
                        if text
                            .value
                            .contains([TEMPLATE_VALUE_START, TEMPLATE_VALUE_END])
                        {
                            return None;
                        }
                        marked.push_str(&text.value);
                    }
                    InterpolatedSegment::Expression(_) => {
                        marked.push(TEMPLATE_VALUE_START);
                        marked.push_str(&index.to_string());
                        marked.push(TEMPLATE_VALUE_END);
                    }
                }
            }
            Some(marked)
        }
    }
}

fn marked_values(value: &str) -> RecordValue {
    let mut found = Vec::new();
    let mut rest = value;
    while let Some(start) = rest.find(TEMPLATE_VALUE_START) {
        let after_start = &rest[start + TEMPLATE_VALUE_START.len_utf8()..];
        let end = after_start.find(TEMPLATE_VALUE_END)?;
        found.push(after_start[..end].parse().ok()?);
        rest = &after_start[end + TEMPLATE_VALUE_END.len_utf8()..];
    }
    if rest.contains(TEMPLATE_VALUE_END) {
        return None;
    }
    Some(found)
}
