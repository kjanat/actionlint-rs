use std::collections::{BTreeMap, BTreeSet};

use actionlint_github_actions_expressions::builtin_functions::BuiltinFunction;
use actionlint_github_actions_expressions::syntax::{Expression, ExpressionKind, LogicalOperator};
use actionlint_github_actions_expressions::taint::{TaintSource, tainted_values_reaching_result};
use actionlint_workflow_documents::model::{
    EnvironmentVariables, InterpolatedSegment, RawValue, RawValueKind, Templated,
    TemplatedMappingEntry,
};

use crate::expression_rule_support::reference_path;

/// The variables that an `env` from an expression sets have no name in the file.
const VARIABLE_WITHOUT_A_WRITTEN_NAME: &str = "";

/// Where a step finds the job token, besides `github.token` and `secrets.GITHUB_TOKEN`.
#[derive(Debug, Clone, Default)]
pub(crate) struct JobTokenHolders {
    /// Each variable of the environment, and whether it holds the job token.
    environment_variables: BTreeMap<String, bool>,
    /// The inputs of the composite action around the step, in lower case.
    action_inputs: BTreeSet<String>,
    /// The secrets that the caller of the workflow passes, in lower case.
    workflow_secrets: BTreeSet<String>,
}

impl JobTokenHolders {
    pub(crate) fn of_called_workflow(workflow_secrets: BTreeSet<String>) -> Self {
        Self {
            workflow_secrets,
            ..Self::default()
        }
    }

    pub(crate) fn inside_composite_action(&self, action_inputs: BTreeSet<String>) -> Self {
        Self {
            action_inputs,
            ..self.clone()
        }
    }

    pub(crate) fn with_environment(
        &self,
        environment: Option<&Templated<EnvironmentVariables>>,
    ) -> Self {
        let mut holders = self.clone();
        match environment {
            None => {}
            Some(Templated::Literal(variables)) => {
                for entry in &variables.value.entries {
                    match entry {
                        TemplatedMappingEntry::Named { name, value } => {
                            holders.set_variable(&name.value, self.reaches_text(value));
                        }
                        TemplatedMappingEntry::ComputedName { value, .. } => {
                            holders.add_unnamed_variable(self.reaches_text(value));
                        }
                        TemplatedMappingEntry::Inserted { value, .. } => {
                            holders.add_unnamed_variable(self.reaches_raw_value(value));
                        }
                    }
                }
            }
            Some(whole @ (Templated::SingleExpression(_) | Templated::Interpolated(_))) => {
                holders.add_unnamed_variable(self.reaches_text(whole));
            }
        }
        holders
    }

    pub(crate) fn set_variable(&mut self, name: &str, holds_the_job_token: bool) {
        self.environment_variables
            .insert(name.to_owned(), holds_the_job_token);
    }

    /// The variable counts as the most common token variable, unless an `env` sets that, and as one
    /// without a known name.
    pub(crate) fn add_variable_from_an_earlier_step(&mut self) {
        self.environment_variables
            .entry("GITHUB_TOKEN".to_owned())
            .or_insert(true);
        self.add_unnamed_variable(true);
    }

    fn add_unnamed_variable(&mut self, holds_the_job_token: bool) {
        if holds_the_job_token {
            self.set_variable(VARIABLE_WITHOUT_A_WRITTEN_NAME, true);
        }
    }

    pub(crate) fn variables_with_the_job_token(&self) -> impl Iterator<Item = &str> {
        self.environment_variables
            .iter()
            .filter(|(_, holds_the_job_token)| **holds_the_job_token)
            .map(|(name, _)| name.as_str())
    }

    /// Whether an argument such as `--env GITHUB_TOKEN` or `--secret id=token,env=GITHUB_TOKEN`
    /// can name a variable with the job token.
    pub(crate) fn an_argument_names_a_variable_with_the_job_token(&self, argument: &str) -> bool {
        let words: Vec<&str> = argument
            .split(|character: char| character != '_' && !character.is_ascii_alphanumeric())
            .collect();
        self.variables_with_the_job_token().any(|name| {
            if name == VARIABLE_WITHOUT_A_WRITTEN_NAME {
                argument.starts_with("-e") || argument.starts_with("--env")
            } else {
                words.contains(&name)
            }
        })
    }

    /// Whether the variable holds the job token, or `None` when no `env` sets it.
    pub(crate) fn variable_holds_the_job_token(&self, name: &str) -> Option<bool> {
        self.environment_variables.get(name).copied()
    }

    pub(crate) fn reaches_text<Value>(&self, value: &Templated<Value>) -> bool {
        match value {
            Templated::Literal(_) => false,
            Templated::SingleExpression(expression) => self.reaches(&expression.expression),
            Templated::Interpolated(interpolated) => {
                interpolated.segments.iter().any(|segment| match segment {
                    InterpolatedSegment::Text(_) => false,
                    InterpolatedSegment::Expression(expression) => {
                        self.reaches(&expression.expression)
                    }
                })
            }
        }
    }

    fn reaches_raw_value(&self, value: &RawValue) -> bool {
        match &value.kind {
            RawValueKind::SingleExpression(expression) => self.reaches(&expression.expression),
            RawValueKind::Interpolated(interpolated) => {
                self.reaches_text::<String>(&Templated::Interpolated(interpolated.clone()))
            }
            RawValueKind::Sequence(items) => items.iter().any(|item| self.reaches_raw_value(item)),
            RawValueKind::Mapping(entries) => entries
                .iter()
                .any(|entry| self.reaches_raw_value(&entry.value)),
            RawValueKind::Scalar(_) | RawValueKind::Unavailable => false,
        }
    }

    /// Whether the result of the expression can hold the job token.
    pub(crate) fn reaches(&self, expression: &Expression) -> bool {
        let reached_as_a_secret =
            tainted_values_reaching_result(expression)
                .into_iter()
                .any(|value| match value.source {
                    TaintSource::Secret { name } => self.is_name_of_the_job_token(&name),
                    // `github` as a whole holds `github.token`.
                    TaintSource::UntrustedEventInput { paths } => paths == ["github"],
                });
        reached_as_a_secret
            || references_reaching_result(expression)
                .iter()
                .any(|path| self.reference_holds_the_job_token(path))
    }

    fn is_name_of_the_job_token(&self, name: &str) -> bool {
        name == "github.token"
            || name == "secrets"
            || name.strip_prefix("secrets.").is_some_and(|secret| {
                secret.eq_ignore_ascii_case("GITHUB_TOKEN")
                    || self.workflow_secrets.contains(&secret.to_ascii_lowercase())
            })
    }

    fn reference_holds_the_job_token(&self, path: &[String]) -> bool {
        let [context, name] = path else {
            return false;
        };
        match context.as_str() {
            "inputs" => self.action_inputs.contains(name),
            "env" => self
                .variables_with_the_job_token()
                .any(|variable| variable.eq_ignore_ascii_case(name)),
            _ => false,
        }
    }
}

/// The runner returns the first truthy operand of `||` and the first falsy operand of `&&`, so
/// only the last operand of `&&` gives a value with text.
fn references_reaching_result(expression: &Expression) -> Vec<Vec<String>> {
    if let Some(path) = reference_path(expression) {
        return vec![path];
    }
    let operands: Vec<&Expression> = match &expression.kind {
        ExpressionKind::Grouping { inner } => vec![inner],
        ExpressionKind::LogicalChain { operator, operands } => match operator {
            LogicalOperator::Or => operands.iter().collect(),
            LogicalOperator::And => operands.last().into_iter().collect(),
        },
        ExpressionKind::FunctionCall {
            function,
            arguments,
        } => match BuiltinFunction::from_spelling(&function.spelling) {
            Some(
                BuiltinFunction::Format
                | BuiltinFunction::Join
                | BuiltinFunction::ToJson
                | BuiltinFunction::FromJson
                | BuiltinFunction::Case,
            ) => arguments.iter().collect(),
            Some(
                BuiltinFunction::Contains
                | BuiltinFunction::StartsWith
                | BuiltinFunction::EndsWith
                | BuiltinFunction::HashFiles
                | BuiltinFunction::Success
                | BuiltinFunction::Always
                | BuiltinFunction::Failure
                | BuiltinFunction::Cancelled,
            )
            | None => Vec::new(),
        },
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ContextAccess(_)
        | ExpressionKind::PropertyDereference { .. }
        | ExpressionKind::IndexAccess { .. }
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::MissingAfterSyntaxError => Vec::new(),
    };
    operands
        .into_iter()
        .flat_map(references_reaching_result)
        .collect()
}
