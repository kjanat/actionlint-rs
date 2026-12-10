use std::collections::BTreeMap;

use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_expression_semantics::{
    ConstantValue, ExpressionAnalysis, ExpressionProblemKind, ValueType, evaluate_constant,
};
use actionlint_expression_syntax::{Expression, ExpressionKind, LogicalOperator};
use actionlint_github_runner_compatibility::{LooseJsonValue, is_truthy};
use actionlint_rule_api::{
    Expression as ExpressionSubject, ExpressionSettings, GithubRunEffect, Reporter, Rule, RuleCode,
    RuleContext, RuleMetadata,
};
use actionlint_semantic_facts::{
    ExpressionMeaning, ExpressionOccurrence, ExpressionOwner, MatrixDomains, MatrixKeyPresence,
    MatrixKeyValues, RunnerPlatform, matrix_domains_of, tainted_values_in_rendered_text,
};
use actionlint_workflow_model::{
    EnvironmentVariables, MappingKey, RawValue, RawValueKind, ScalarValue, StepExecution,
    StepSequenceOwner, Templated, TemplatedMappingEntry,
};

use crate::expression_rule_support::source_span;
use crate::script_injection::{ScriptPlacement, script_placement};
use crate::script_shell::ScriptShell;

pub struct ScriptInterpolation;

pub const VALUE_MAY_CHANGE_SCRIPT_SYNTAX: RuleCode = RuleCode {
    name: "unknown-script-value",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const SCALAR_OUTSIDE_DATA_ARGUMENT: RuleCode = RuleCode {
    name: "scalar-outside-data-argument",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Insertion {
    UnknownLanguage,
    ShellWord,
    ShellDataArgument,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ValueProof {
    Unsafe,
    ArgumentOnly,
    LiteralWord,
}

impl ValueProof {
    fn of_text(text: &str) -> Self {
        if is_safe_script_word(text) {
            Self::LiteralWord
        } else if is_safe_argument_literal(text) {
            Self::ArgumentOnly
        } else {
            Self::Unsafe
        }
    }

    fn holds(self, insertion: Insertion) -> bool {
        self == Self::LiteralWord
            || insertion == Insertion::ShellDataArgument && self == Self::ArgumentOnly
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Safe,
    MayChangeSyntax,
    ScalarOutsideDataArgument,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ShellPosition {
    data_argument: bool,
    whole_literal_argument: bool,
}

const UNPROVED_POSITION: ShellPosition = ShellPosition {
    data_argument: false,
    whole_literal_argument: false,
};

const SHELL_KEYWORDS: [&str; 17] = [
    "case", "coproc", "do", "done", "elif", "else", "esac", "fi", "for", "function", "if", "in",
    "select", "then", "time", "until", "while",
];

const ALWAYS_SAFE_REFERENCES: [&str; 9] = [
    "github.repository",
    "github.repositoryurl",
    "github.event_name",
    "github.ref_type",
    "github.repository_visibility",
    "runner.os",
    "runner.arch",
    "runner.environment",
    "job.status",
];

const ARGUMENT_SAFE_REFERENCES: [&str; 8] = [
    "github.repository_owner",
    "github.sha",
    "github.run_id",
    "github.run_number",
    "github.run_attempt",
    "github.repository_id",
    "github.repository_owner_id",
    "github.actor_id",
];

impl Rule for ScriptInterpolation {
    type Subject = ExpressionSubject;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "script-interpolation",
        description: "Report template values that the runner pastes into script text where they may change its syntax, also inside quotes, because the runner substitutes the value before the shell reads the quotes",
        codes: &[
            &VALUE_MAY_CHANGE_SCRIPT_SYNTAX,
            &SCALAR_OUTSIDE_DATA_ARGUMENT,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        context: &RuleContext<'project, ExpressionSubject>,
        report: &mut Reporter,
    ) {
        if script_placement(subject) != ScriptPlacement::ScriptText {
            return;
        }
        let ExpressionMeaning::Analyzed(analysis) = &subject.meaning else {
            return;
        };
        let expression = &subject.expression.expression;
        if invalidates_expression(analysis)
            || !tainted_values_in_rendered_text(expression).is_empty()
        {
            return;
        }
        let environment = StepEnvironment::of(subject, context.inherited());
        let (insertion, whole_literal_argument) = match shell_position(subject, context) {
            None => (Insertion::UnknownLanguage, false),
            Some(ShellPosition {
                data_argument: true,
                whole_literal_argument,
            }) => (Insertion::ShellDataArgument, whole_literal_argument),
            Some(ShellPosition {
                data_argument: false,
                whole_literal_argument,
            }) => (Insertion::ShellWord, whole_literal_argument),
        };
        let judge = Judge {
            analysis,
            insertion,
            environment: &environment,
            matrix: matrix_proofs(subject),
        };
        let closed_argument_list = whole_literal_argument
            && !judge.is_scalar_interpolation(expression)
            && judge.is_closed_argument_list(subject, expression);
        if closed_argument_list {
            return;
        }
        let span = source_span(subject.expression, expression.span);
        match judge.verdict(expression, &analysis.value_type) {
            Verdict::Safe => {}
            Verdict::MayChangeSyntax => report.report(
                &VALUE_MAY_CHANGE_SCRIPT_SYNTAX,
                span,
                DiagnosticWording::stating(
                    "the runner pastes this value into the script text, where its characters may change the script's syntax",
                )
                .with_help("pass it through an environment variable and read the variable as data"),
            ),
            Verdict::ScalarOutsideDataArgument => report.report(
                &SCALAR_OUTSIDE_DATA_ARGUMENT,
                span,
                DiagnosticWording::stating(
                    "the runner pastes this number, boolean or null into the script text outside a data argument of echo or printf, where it can form a command word or a redirection",
                )
                .with_help("pass it through an environment variable and read the variable as data"),
            ),
        }
    }
}

/// Go checks interpolation only for an expression without validation errors, and an unreferenced
/// format argument is a separate lint there.
///
/// - [`semantics.go`, line 212][can-check-interpolation]
///
/// [can-check-interpolation]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/expressions/semantics.go#L212
fn invalidates_expression(analysis: &ExpressionAnalysis) -> bool {
    analysis.problems.iter().any(|problem| {
        !matches!(
            problem.kind,
            ExpressionProblemKind::FormatArgumentNotReferenced { .. }
        )
    })
}

#[cfg(feature = "shellcheck")]
fn shell_position(
    subject: &ExpressionOccurrence<'_>,
    context: &RuleContext<'_, ExpressionSubject>,
) -> Option<ShellPosition> {
    use actionlint_expression_syntax::scan_template_expressions;
    use actionlint_script_analysis::prove_shell_arguments;
    use actionlint_source_text::ByteOffset;

    let ExpressionSettings::InsideStep(settings) = context.inherited() else {
        return None;
    };
    let ExpressionOwner::Step(site) = subject.owner else {
        return None;
    };
    let StepExecution::RunScript(run) = &site.step.execution else {
        return None;
    };
    let dialect = match crate::script_shell::shell_invocation_of(settings) {
        ScriptShell::ReadsRunBlockAsScriptFile { dialect, .. } => dialect,
        ScriptShell::StopsBeforeTheScript | ScriptShell::Unchecked(_) => return None,
    };
    let Some(script) = &run.script_text else {
        return Some(UNPROVED_POSITION);
    };
    let template_start = scan_template_expressions(&script.text)
        .terminated_expressions
        .into_iter()
        .map(|location| location.delimited_span.start())
        .find(|start| {
            script.source_map.source_offset_of(*start)
                == Some(subject.expression.delimited_span.start())
        })
        .map(ByteOffset::to_usize);
    let Some(template_start) = template_start else {
        return Some(UNPROVED_POSITION);
    };
    let proofs = prove_shell_arguments(&script.text, dialect);
    Some(ShellPosition {
        data_argument: proofs.is_data_argument_of_printing_command(template_start),
        whole_literal_argument: proofs.is_whole_literal_argument_of_static_command(template_start),
    })
}

#[cfg(not(feature = "shellcheck"))]
fn shell_position(
    subject: &ExpressionOccurrence<'_>,
    context: &RuleContext<'_, ExpressionSubject>,
) -> Option<ShellPosition> {
    let ExpressionSettings::InsideStep(settings) = context.inherited() else {
        return None;
    };
    let ExpressionOwner::Step(site) = subject.owner else {
        return None;
    };
    let StepExecution::RunScript(_) = &site.step.execution else {
        return None;
    };
    match crate::script_shell::shell_invocation_of(settings) {
        ScriptShell::ReadsRunBlockAsScriptFile { .. } => Some(UNPROVED_POSITION),
        ScriptShell::StopsBeforeTheScript | ScriptShell::Unchecked(_) => None,
    }
}

#[cfg(feature = "shellcheck")]
fn constant_text_alternatives(subject: &ExpressionOccurrence<'_>) -> Option<Vec<String>> {
    actionlint_script_analysis::template_string_alternatives(&subject.expression.text)
}

#[cfg(not(feature = "shellcheck"))]
fn constant_text_alternatives(_subject: &ExpressionOccurrence<'_>) -> Option<Vec<String>> {
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NameComparison {
    Exact,
    IgnoringCase,
}

struct StepEnvironment<'project> {
    block: Option<&'project EnvironmentVariables>,
    comparison: NameComparison,
}

impl<'project> StepEnvironment<'project> {
    /// Go reads only the step's own `env:` block.
    ///
    /// - [`workflow.go`, line 232][step-env]
    ///
    /// [step-env]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/expressions/workflow.go#L232
    fn of(subject: &ExpressionOccurrence<'project>, settings: &ExpressionSettings<'_>) -> Self {
        let block = match subject.owner {
            ExpressionOwner::Step(site) => match &site.step.execution {
                StepExecution::RunScript(run) => run.environment_variables.as_ref(),
                StepExecution::UsesAction(uses_step) => uses_step.environment_variables.as_ref(),
                StepExecution::WaitForBackgroundSteps(_)
                | StepExecution::WaitForAllBackgroundSteps(_)
                | StepExecution::CancelBackgroundStep(_)
                | StepExecution::Ambiguous(_)
                | StepExecution::Undetermined => None,
            },
            ExpressionOwner::Workflow { .. }
            | ExpressionOwner::Job { .. }
            | ExpressionOwner::ActionManifest { .. } => None,
        };
        let block = block.and_then(|block| match block {
            Templated::Literal(mapping) => Some(&mapping.value),
            Templated::SingleExpression(_) | Templated::Interpolated(_) => None,
        });
        let comparison = match settings {
            ExpressionSettings::InsideStep(settings)
                if settings.runner.platform == RunnerPlatform::Windows =>
            {
                NameComparison::IgnoringCase
            }
            ExpressionSettings::InsideStep(_) | ExpressionSettings::OutsideSteps => {
                NameComparison::Exact
            }
        };
        Self { block, comparison }
    }

    fn literal_value(&self, name: &str) -> Option<&'project str> {
        self.block?
            .entries
            .iter()
            .rev()
            .find_map(|entry| match entry {
                TemplatedMappingEntry::Named { name: key, value } => {
                    let same = match self.comparison {
                        NameComparison::Exact => key.value == name,
                        NameComparison::IgnoringCase => key.value.eq_ignore_ascii_case(name),
                    };
                    if same {
                        value.literal().map(String::as_str)
                    } else {
                        None
                    }
                }
                TemplatedMappingEntry::ComputedName { .. }
                | TemplatedMappingEntry::Inserted { .. } => None,
            })
    }
}

type MatrixProofs = Option<BTreeMap<String, ValueProof>>;

/// The proofs follow `safeMatrixScriptReferences`.
///
/// - [`script_values.go`, line 103][safe-matrix-script-references]
///
/// [safe-matrix-script-references]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/expressions/script_values.go#L103
fn matrix_proofs(subject: &ExpressionOccurrence<'_>) -> MatrixProofs {
    let ExpressionOwner::Step(site) = subject.owner else {
        return None;
    };
    let StepSequenceOwner::Job { job, .. } = site.owner else {
        return None;
    };
    let MatrixDomains::Keys(keys) = matrix_domains_of(job) else {
        return None;
    };
    let mut result = BTreeMap::new();
    for key in keys.iter().filter(|key| is_script_path_name(&key.name)) {
        let MatrixKeyValues::Enumerated(values) = &key.values else {
            return None;
        };
        let mut paths: BTreeMap<String, ValueProof> = BTreeMap::new();
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for value in values {
            let mut current = BTreeMap::new();
            value_paths(
                &format!("matrix.{}", key.name),
                &KnownValue::of_raw(value)?,
                &mut current,
            )?;
            for (path, proof) in current {
                paths
                    .entry(path.clone())
                    .and_modify(|existing| *existing = (*existing).min(proof))
                    .or_insert(proof);
                *counts.entry(path).or_default() += 1;
            }
        }
        for (path, mut proof) in paths {
            let in_every_value = counts.get(&path) == Some(&values.len());
            if !in_every_value || key.presence == MatrixKeyPresence::MayBeMissing {
                proof = proof.min(ValueProof::ArgumentOnly);
            }
            if proof != ValueProof::Unsafe {
                result.insert(path, proof);
            }
        }
    }
    Some(result)
}

enum KnownValue {
    Text(String),
    Scalar,
    Object(Vec<(String, KnownValue)>),
    Array(Vec<KnownValue>),
}

impl KnownValue {
    fn of_raw(value: &RawValue) -> Option<Self> {
        match &value.kind {
            RawValueKind::Scalar(ScalarValue::String(text)) => Some(Self::Text(text.clone())),
            RawValueKind::Scalar(
                ScalarValue::Number(_) | ScalarValue::Boolean(_) | ScalarValue::Null,
            ) => Some(Self::Scalar),
            RawValueKind::Mapping(entries) => entries
                .iter()
                .map(|entry| match &entry.key {
                    MappingKey::Literal(name) => {
                        Some((name.value.clone(), Self::of_raw(&entry.value)?))
                    }
                    MappingKey::InsertDirective { .. } | MappingKey::Computed(_) => None,
                })
                .collect::<Option<_>>()
                .map(Self::Object),
            RawValueKind::Sequence(items) => items
                .iter()
                .map(Self::of_raw)
                .collect::<Option<_>>()
                .map(Self::Array),
            // Go evaluates a matrix value written as a constant expression.
            //
            // - [`resolution.go`, line 248][matrix-expression]
            //
            // [matrix-expression]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/workflows/matrix/resolution.go#L248
            RawValueKind::SingleExpression(expression) => {
                match evaluate_constant(&expression.expression) {
                    ConstantValue::Known(value) => Some(Self::of_json(&value)),
                    ConstantValue::DependsOnRuntime => None,
                }
            }
            RawValueKind::Interpolated(_) | RawValueKind::Unavailable => None,
        }
    }

    fn of_json(value: &LooseJsonValue) -> Self {
        match value {
            LooseJsonValue::String(text) => Self::Text(text.clone()),
            LooseJsonValue::Null | LooseJsonValue::Boolean(_) | LooseJsonValue::Number(_) => {
                Self::Scalar
            }
            LooseJsonValue::Object(members) => Self::Object(
                members
                    .iter()
                    .map(|(name, member)| (name.clone(), Self::of_json(member)))
                    .collect(),
            ),
            LooseJsonValue::Array(items) => Self::Array(items.iter().map(Self::of_json).collect()),
        }
    }
}

fn value_paths(
    path: &str,
    value: &KnownValue,
    proofs: &mut BTreeMap<String, ValueProof>,
) -> Option<()> {
    match value {
        KnownValue::Text(text) => {
            proofs.insert(path.to_owned(), ValueProof::of_text(text));
        }
        KnownValue::Scalar => {
            proofs.insert(path.to_owned(), ValueProof::ArgumentOnly);
        }
        KnownValue::Object(members) => {
            proofs.insert(path.to_owned(), ValueProof::Unsafe);
            let mut every_member = ValueProof::LiteralWord;
            let mut names: Vec<String> = Vec::new();
            for (name, member_value) in members {
                let lowercase = name.to_ascii_lowercase();
                if names.contains(&lowercase) {
                    return None;
                }
                names.push(lowercase.clone());
                let mut member = BTreeMap::new();
                value_paths("", member_value, &mut member)?;
                every_member =
                    every_member.min(member.get("").copied().unwrap_or(ValueProof::Unsafe));
                if is_script_path_name(name) {
                    for (suffix, proof) in member {
                        proofs.insert(format!("{path}.{lowercase}{suffix}"), proof);
                    }
                }
            }
            proofs.insert(
                format!("{path}[*]"),
                every_member.min(ValueProof::ArgumentOnly),
            );
        }
        KnownValue::Array(items) => {
            proofs.insert(path.to_owned(), ValueProof::Unsafe);
            let mut every_item = ValueProof::LiteralWord;
            for (index, item) in items.iter().enumerate() {
                let child = format!("{path}[{index}]");
                value_paths(&child, item, proofs)?;
                every_item =
                    every_item.min(proofs.get(&child).copied().unwrap_or(ValueProof::Unsafe));
            }
            proofs.insert(
                format!("{path}[*]"),
                every_item.min(ValueProof::ArgumentOnly),
            );
        }
    }
    Some(())
}

fn is_script_path_name(name: &str) -> bool {
    !name.is_empty()
        && name.char_indices().all(|(index, character)| {
            character == '_'
                || character.is_ascii_alphabetic()
                || index > 0 && character.is_ascii_digit()
        })
}

fn ungrouped(mut expression: &Expression) -> &Expression {
    while let ExpressionKind::Grouping { inner } = &expression.kind {
        expression = inner;
    }
    expression
}

fn function_name(expression: &Expression) -> Option<(String, &[Expression])> {
    let ExpressionKind::FunctionCall {
        function,
        arguments,
    } = &ungrouped(expression).kind
    else {
        return None;
    };
    Some((function.case_insensitive_name(), arguments))
}

fn string_literal(expression: &Expression) -> Option<&str> {
    let ExpressionKind::StringLiteral(text) = &ungrouped(expression).kind else {
        return None;
    };
    Some(text)
}

fn reference_path(expression: &Expression) -> Option<String> {
    match &ungrouped(expression).kind {
        ExpressionKind::ContextAccess(context) => Some(context.case_insensitive_name()),
        ExpressionKind::PropertyDereference { receiver, property } => Some(format!(
            "{}.{}",
            reference_path(receiver)?,
            property.case_insensitive_name()
        )),
        ExpressionKind::IndexAccess { operand, index } => Some(format!(
            "{}.{}",
            reference_path(operand)?,
            string_literal(index)?.to_ascii_lowercase()
        )),
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => None,
    }
}

fn selected_property(expression: &Expression) -> Option<(&Expression, &str)> {
    match &ungrouped(expression).kind {
        ExpressionKind::PropertyDereference { receiver, property } => {
            Some((receiver, property.spelling.as_str()))
        }
        ExpressionKind::IndexAccess { operand, index } => Some((operand, string_literal(index)?)),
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
    }
}

fn context_name(expression: &Expression) -> Option<String> {
    let ExpressionKind::ContextAccess(context) = &ungrouped(expression).kind else {
        return None;
    };
    Some(context.case_insensitive_name())
}

fn environment_variable_name(expression: &Expression) -> Option<&str> {
    let (receiver, name) = selected_property(expression)?;
    (context_name(receiver).as_deref() == Some("env")).then_some(name)
}

fn matrix_reference_path(expression: &Expression) -> Option<String> {
    match &ungrouped(expression).kind {
        ExpressionKind::ContextAccess(context) => {
            (context.case_insensitive_name() == "matrix").then(|| "matrix".to_owned())
        }
        ExpressionKind::PropertyDereference { receiver, property } => {
            if !is_script_path_name(&property.spelling) {
                return None;
            }
            Some(format!(
                "{}.{}",
                matrix_reference_path(receiver)?,
                property.case_insensitive_name()
            ))
        }
        ExpressionKind::IndexAccess { operand, index } => {
            let base = matrix_reference_path(operand)?;
            if let ExpressionKind::IntegerLiteral(position) = &ungrouped(index).kind {
                return Some(format!("{base}[{position}]"));
            }
            let key = string_literal(index).filter(|key| is_script_path_name(key))?;
            Some(format!("{base}.{}", key.to_ascii_lowercase()))
        }
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => None,
    }
}

#[derive(Clone, Copy)]
enum Operand<'expression> {
    Whole(&'expression Expression),
    ChainPrefix {
        operator: LogicalOperator,
        operands: &'expression [Expression],
    },
}

impl<'expression> Operand<'expression> {
    fn of(expression: &'expression Expression) -> Self {
        let expression = ungrouped(expression);
        if let ExpressionKind::LogicalChain { operator, operands } = &expression.kind
            && operands.len() > 1
        {
            return Self::ChainPrefix {
                operator: *operator,
                operands,
            };
        }
        Self::Whole(expression)
    }

    fn split(self) -> Option<(LogicalOperator, Self, &'expression Expression)> {
        let Self::ChainPrefix { operator, operands } = self else {
            return None;
        };
        let (last, earlier) = operands.split_last()?;
        let left = match earlier {
            [single] => Self::of(single),
            several => Self::ChainPrefix {
                operator,
                operands: several,
            },
        };
        Some((operator, left, last))
    }

    /// `And` and `Or` return the deciding operand.
    ///
    /// - `&&`: [`And.cs`, line 41][and]
    /// - `||`: [`Or.cs`, line 41][or]
    ///
    /// [and]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Operators/And.cs#L41
    /// [or]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Operators/Or.cs#L41
    fn constant(self) -> Option<LooseJsonValue> {
        match self {
            Self::Whole(expression) => match evaluate_constant(expression) {
                ConstantValue::Known(value) => Some(value),
                ConstantValue::DependsOnRuntime => None,
            },
            Self::ChainPrefix { operator, operands } => {
                let mut last = None;
                for operand in operands {
                    let ConstantValue::Known(value) = evaluate_constant(operand) else {
                        return None;
                    };
                    let decides = match operator {
                        LogicalOperator::And => !is_truthy(&value),
                        LogicalOperator::Or => is_truthy(&value),
                    };
                    if decides {
                        return Some(value);
                    }
                    last = Some(value);
                }
                last
            }
        }
    }
}

struct Judge<'judge> {
    analysis: &'judge ExpressionAnalysis,
    insertion: Insertion,
    environment: &'judge StepEnvironment<'judge>,
    matrix: MatrixProofs,
}

impl Judge<'_> {
    fn data_argument(&self) -> bool {
        self.insertion == Insertion::ShellDataArgument
    }

    fn type_of(&self, expression: &Expression) -> Option<&ValueType> {
        self.analysis.type_of_subexpression(expression)
    }

    /// This follows `IsScalarInterpolation`.
    ///
    /// - [`script-interpolation.go`, line 35][is-scalar-interpolation]
    ///
    /// [is-scalar-interpolation]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/script-interpolation.go#L35
    fn is_scalar_interpolation(&self, expression: &Expression) -> bool {
        let rendered = match function_name(expression) {
            Some((name, [argument])) if name == "tojson" => argument,
            _ => expression,
        };
        matches!(
            self.type_of(rendered),
            Some(ValueType::Boolean | ValueType::Number | ValueType::Null)
        )
    }

    fn is_closed_argument_list(
        &self,
        subject: &ExpressionOccurrence<'_>,
        expression: &Expression,
    ) -> bool {
        let alternatives = match environment_variable_name(expression) {
            Some(name) => self
                .environment
                .literal_value(name)
                .map(|text| vec![text.to_owned()]),
            None => constant_text_alternatives(subject),
        };
        alternatives.is_some_and(|alternatives| {
            !alternatives.is_empty() && alternatives.iter().all(|text| is_safe_argument_list(text))
        })
    }

    fn verdict(&self, expression: &Expression, value_type: &ValueType) -> Verdict {
        let unsafe_scalar = if self.data_argument() {
            Verdict::Safe
        } else {
            Verdict::ScalarOutsideDataArgument
        };
        if *value_type == ValueType::String && self.is_scalar_interpolation(expression) {
            return unsafe_scalar;
        }
        match value_type {
            ValueType::Object(_) | ValueType::Array(_) => return Verdict::Safe,
            ValueType::Boolean | ValueType::Number | ValueType::Null => return unsafe_scalar,
            ValueType::Any | ValueType::String => {}
        }
        if self.insertion == Insertion::UnknownLanguage {
            return Verdict::MayChangeSyntax;
        }
        if self.is_safe(Operand::of(expression)) {
            Verdict::Safe
        } else {
            Verdict::MayChangeSyntax
        }
    }

    fn is_safe_reference(&self, expression: &Expression) -> bool {
        if self.is_scalar_interpolation(expression) {
            return self.data_argument();
        }
        if self.is_known_status_selector(expression) {
            return true;
        }
        if self.is_safe_matrix_reference(expression) {
            return true;
        }
        environment_variable_name(expression).is_some_and(|name| {
            self.environment
                .literal_value(name)
                .is_some_and(|text| ValueProof::of_text(text).holds(self.insertion))
        })
    }

    fn is_known_status_selector(&self, expression: &Expression) -> bool {
        let Some((receiver, _)) = selected_property(expression) else {
            return false;
        };
        let names_steps_or_needs =
            matches!(context_name(receiver).as_deref(), Some("steps" | "needs"));
        names_steps_or_needs && matches!(self.type_of(expression), Some(ValueType::Object(_)))
    }

    fn is_safe_matrix_reference(&self, expression: &Expression) -> bool {
        let Some(proofs) = &self.matrix else {
            return false;
        };
        if let Some(proof) = matrix_reference_path(expression).and_then(|path| proofs.get(&path)) {
            return proof.holds(self.insertion);
        }
        if !self.data_argument() {
            return false;
        }
        let base = match &ungrouped(expression).kind {
            ExpressionKind::IndexAccess { operand, .. } => matrix_reference_path(operand),
            ExpressionKind::PropertyDereference { receiver, .. } => matrix_reference_path(receiver),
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
        base.and_then(|base| proofs.get(&format!("{base}[*]")))
            .is_some_and(|proof| proof.holds(Insertion::ShellDataArgument))
    }

    /// This follows `safeScriptExpression`.
    ///
    /// - [`script-interpolation.go`, line 148][safe-script-expression]
    ///
    /// [safe-script-expression]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/script-interpolation.go#L148
    fn is_safe(&self, operand: Operand<'_>) -> bool {
        let data_argument = self.data_argument();
        if let Some(value) = operand.constant() {
            return match value {
                LooseJsonValue::Null | LooseJsonValue::Boolean(_) | LooseJsonValue::Number(_) => {
                    data_argument
                }
                LooseJsonValue::String(text) => {
                    data_argument && is_safe_argument_literal(&text) || is_safe_script_word(&text)
                }
                LooseJsonValue::Array(_) | LooseJsonValue::Object(_) => false,
            };
        }
        if let Some((operator, left, right)) = operand.split() {
            return self.is_safe_logical(operator, left, right);
        }
        let Operand::Whole(expression) = operand else {
            return false;
        };
        if self.is_safe_reference(expression) || self.is_safe_status_reference(expression) {
            return true;
        }
        if let Some(path) = reference_path(expression) {
            if ALWAYS_SAFE_REFERENCES.contains(&path.as_str()) {
                return true;
            }
            if ARGUMENT_SAFE_REFERENCES.contains(&path.as_str()) {
                return data_argument;
            }
        }
        match &expression.kind {
            ExpressionKind::Comparison { .. } | ExpressionKind::LogicalNot { .. } => data_argument,
            ExpressionKind::FunctionCall { .. } => self.is_safe_call(expression),
            ExpressionKind::NullLiteral
            | ExpressionKind::BooleanLiteral(_)
            | ExpressionKind::IntegerLiteral(_)
            | ExpressionKind::FloatLiteral(_)
            | ExpressionKind::StringLiteral(_)
            | ExpressionKind::ContextAccess(_)
            | ExpressionKind::PropertyDereference { .. }
            | ExpressionKind::IndexAccess { .. }
            | ExpressionKind::ObjectFilter { .. }
            | ExpressionKind::LogicalChain { .. }
            | ExpressionKind::Grouping { .. }
            | ExpressionKind::MissingAfterSyntaxError => false,
        }
    }

    fn is_safe_logical(
        &self,
        operator: LogicalOperator,
        left: Operand<'_>,
        right: &Expression,
    ) -> bool {
        let right = Operand::of(right);
        if let Some(value) = left.constant() {
            return if is_truthy(&value) != (operator == LogicalOperator::Or) {
                self.is_safe(right)
            } else {
                self.is_safe(left)
            };
        }
        match operator {
            LogicalOperator::And => self.is_safe_when_falsy(left) && self.is_safe(right),
            LogicalOperator::Or => self.is_safe_when_truthy(left) && self.is_safe(right),
        }
    }

    fn is_safe_call(&self, expression: &Expression) -> bool {
        let Some((name, arguments)) = function_name(expression) else {
            return false;
        };
        let data_argument = self.data_argument();
        match name.as_str() {
            "contains" | "startswith" | "endswith" | "hashfiles" | "success" | "failure"
            | "cancelled" | "always" => data_argument,
            "tojson" => match arguments {
                [argument] => {
                    matches!(
                        ungrouped(argument).kind,
                        ExpressionKind::Comparison { .. } | ExpressionKind::LogicalNot { .. }
                    ) && data_argument
                }
                _ => false,
            },
            "case" if arguments.len() >= 3 && arguments.len() % 2 == 1 => {
                let Some((fallback, pairs)) = arguments.split_last() else {
                    return false;
                };
                for pair in pairs.chunks(2) {
                    let [predicate, branch] = pair else {
                        return false;
                    };
                    match Operand::of(predicate).constant() {
                        Some(value) if !is_truthy(&value) => continue,
                        Some(_) => return self.is_safe(Operand::of(branch)),
                        None => {
                            if !self.is_safe(Operand::of(branch)) {
                                return false;
                            }
                        }
                    }
                }
                self.is_safe(Operand::of(fallback))
            }
            _ => false,
        }
    }

    fn is_safe_when_truthy(&self, operand: Operand<'_>) -> bool {
        if let Some(value) = operand.constant() {
            return !is_truthy(&value) || self.is_safe(operand);
        }
        match operand.split() {
            Some((LogicalOperator::And, _, right)) => self.is_safe_when_truthy(Operand::of(right)),
            Some((LogicalOperator::Or, left, right)) => {
                self.is_safe_when_truthy(left) && self.is_safe_when_truthy(Operand::of(right))
            }
            None => self.is_safe(operand),
        }
    }

    fn is_safe_when_falsy(&self, operand: Operand<'_>) -> bool {
        if self.data_argument() {
            return true;
        }
        if let Some(value) = operand.constant() {
            return is_truthy(&value) || self.is_safe(operand);
        }
        match operand.split() {
            Some((LogicalOperator::And, left, right)) => {
                self.is_safe_when_falsy(left) && self.is_safe_when_falsy(Operand::of(right))
            }
            Some((LogicalOperator::Or, _, right)) => self.is_safe_when_falsy(Operand::of(right)),
            None => self.is_safe(operand),
        }
    }

    /// This follows `safeScriptStatusReference`.
    ///
    /// - [`script-interpolation.go`, line 271][safe-script-status-reference]
    ///
    /// [safe-script-status-reference]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/script-interpolation.go#L271
    fn is_safe_status_reference(&self, expression: &Expression) -> bool {
        let Some((receiver, property)) = selected_property(expression) else {
            return false;
        };
        let property = property.to_ascii_lowercase();
        let (context, static_selector) = match &ungrouped(receiver).kind {
            ExpressionKind::PropertyDereference { receiver, .. } => (receiver, true),
            ExpressionKind::IndexAccess { operand, index } => {
                (operand, string_literal(index).is_some())
            }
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
            | ExpressionKind::MissingAfterSyntaxError => return false,
        };
        let Some(context) = context_name(context) else {
            return false;
        };
        let status_property = match context.as_str() {
            "steps" => matches!(property.as_str(), "conclusion" | "outcome"),
            "needs" => property == "result",
            _ => false,
        };
        status_property
            && (self.data_argument() || static_selector && self.is_safe_reference(receiver))
    }
}

fn is_literal_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || "_./:-".contains(character)
}

fn is_argument_character(character: char) -> bool {
    is_literal_character(character) || "=+,@%^~*?[]".contains(character)
}

fn is_safe_argument_literal(text: &str) -> bool {
    text.chars().all(is_argument_character)
}

fn is_safe_argument_list(text: &str) -> bool {
    text.chars()
        .all(|character| character == ' ' || character == '\t' || is_argument_character(character))
}

fn is_safe_script_word(text: &str) -> bool {
    let io_number = !text.is_empty() && text.chars().all(|character| character.is_ascii_digit());
    !text.is_empty()
        && text.chars().all(is_literal_character)
        && !io_number
        && !SHELL_KEYWORDS.contains(&text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use indoc::indoc;

    #[test]
    fn literal_words_exclude_keywords_io_numbers_and_shell_syntax() {
        for word in [
            "echo",
            "linux-x64",
            "org/repo",
            "fi-linux",
            "https://github.com/org/repo",
            "-2",
            "2.0",
            "2f",
        ] {
            assert!(is_safe_script_word(word), "{word}");
        }
        for word in SHELL_KEYWORDS.iter().copied().chain([
            "", "0", "123", "a b", "$x", "a;b", "*.txt", "a,b", "@args", "%NAME%", "a!b",
        ]) {
            assert!(!is_safe_script_word(word), "{word}");
        }
    }

    #[test]
    fn argument_literals_and_lists_accept_globs_and_reject_syntax() {
        for text in ["", "a=b", "*.go", "~/cache", "--exclude=.[^/]*"] {
            assert!(is_safe_argument_literal(text), "{text}");
        }
        assert!(!is_safe_argument_literal("a b"));
        for text in [
            "",
            "--allow-no-files --diff ",
            "--excludes .github",
            "--flag\tvalue",
            "if fi 2",
            "x=y",
        ] {
            assert!(is_safe_argument_list(text), "{text}");
        }
        for text in [
            "a; id",
            "$(id)",
            "`id`",
            indoc! {r#"
                x
                y"#},
            "x\ry",
            "x\u{a0}y",
            "x|y",
            "x>y",
            "x<y",
            "x#y",
            "x'y",
            "x\"y",
            "x\\y",
            "x!y",
            "{a,b}",
        ] {
            assert!(!is_safe_argument_list(text), "{text:?}");
        }
    }

    #[test]
    fn script_path_names_start_with_a_letter_or_underscore() {
        assert!(is_script_path_name("os_2"));
        assert!(is_script_path_name("_x"));
        assert!(!is_script_path_name("2os"));
        assert!(!is_script_path_name("node-version"));
        assert!(!is_script_path_name(""));
    }
}
