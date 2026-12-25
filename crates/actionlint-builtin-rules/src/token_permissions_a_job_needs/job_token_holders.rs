use std::collections::{BTreeMap, BTreeSet};

use actionlint_github_actions_expressions::builtin_functions::BuiltinFunction;
use actionlint_github_actions_expressions::syntax::{Expression, ExpressionKind, LogicalOperator};
use actionlint_github_actions_expressions::taint::{TaintSource, tainted_values_reaching_result};
use actionlint_workflow_documents::model::{
    EnvironmentVariables, InterpolatedSegment, RawValue, RawValueKind, Templated,
    TemplatedMappingEntry,
};

use crate::expression_rule_support::receiver_and_span_of_a_named_property;

/// The variables that an `env` from an expression sets have no name in the file.
const VARIABLE_WITHOUT_A_WRITTEN_NAME: &str = "";

/// `gh` works on the repository in this variable when no option names one.
///
/// - [`gh help environment`][gh-environment]
///
/// [gh-environment]: https://cli.github.com/manual/gh_help_environment
pub(crate) const REPOSITORY_VARIABLE_OF_THE_GITHUB_COMMAND_LINE: &str = "GH_REPO";

/// An output of a step that holds the job token.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum OutputWithTheJobToken {
    /// In lower case, as an expression reads it without case.
    Named(String),
    WithoutAKnownName,
}

/// Where a step finds the job token, besides `github.token` and `secrets.GITHUB_TOKEN`.
#[derive(Debug, Clone, Default)]
pub(crate) struct JobTokenHolders {
    /// Each variable of the environment, and whether it holds the job token.
    environment_variables: BTreeMap<String, bool>,
    /// The inputs of the composite action around the step, in lower case.
    action_inputs: BTreeSet<String>,
    /// The secrets that the caller of the workflow passes, in lower case.
    workflow_secrets: BTreeSet<String>,
    /// The outputs of each earlier step, under its ID in lower case.
    step_outputs: BTreeMap<String, BTreeSet<OutputWithTheJobToken>>,
    names_another_repository_for_the_github_command_line: bool,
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
            step_outputs: BTreeMap::new(),
            ..self.clone()
        }
    }

    pub(crate) fn add_step_outputs(
        &mut self,
        step_id: &str,
        outputs: BTreeSet<OutputWithTheJobToken>,
    ) {
        if !outputs.is_empty() {
            self.step_outputs
                .insert(step_id.to_ascii_lowercase(), outputs);
        }
    }

    /// The repository of the workflow is the default of `gh`.
    pub(crate) fn set_repository_of_the_github_command_line(&mut self, is_the_own: bool) {
        self.names_another_repository_for_the_github_command_line = !is_the_own;
    }

    pub(crate) fn github_command_line_works_on_the_own_repository(&self) -> bool {
        !self.names_another_repository_for_the_github_command_line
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
                            if name.value == REPOSITORY_VARIABLE_OF_THE_GITHUB_COMMAND_LINE {
                                holders.set_repository_of_the_github_command_line(
                                    is_the_repository_of_the_workflow(value),
                                );
                            }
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
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        match path.as_slice() {
            ["inputs", name] => self.action_inputs.contains(*name),
            ["env", name] => self
                .variables_with_the_job_token()
                .any(|variable| variable.eq_ignore_ascii_case(name)),
            ["steps"] => !self.step_outputs.is_empty(),
            ["steps", step] | ["steps", step, "outputs"] => self.step_outputs.contains_key(*step),
            ["steps", step, "outputs", name] => {
                self.step_outputs.get(*step).is_some_and(|outputs| {
                    outputs.contains(&OutputWithTheJobToken::WithoutAKnownName)
                        || outputs.contains(&OutputWithTheJobToken::Named((*name).to_owned()))
                })
            }
            _ => false,
        }
    }
}

/// Whether the value is one expression that gives the name of the repository of the workflow, or
/// that of the pull request or the run that started it.
pub(crate) fn is_the_repository_of_the_workflow<Value>(value: &Templated<Value>) -> bool {
    let Templated::SingleExpression(expression) = value else {
        return false;
    };
    references_reaching_result(&expression.expression)
        .iter()
        .any(|path| {
            let path: Vec<&str> = path.iter().map(String::as_str).collect();
            matches!(
                path.as_slice(),
                ["github", "repository"]
                    | ["github", "event", "repository", "full_name"]
                    | [
                        "github",
                        "event",
                        "pull_request",
                        "head" | "base",
                        "repo",
                        "full_name"
                    ]
                    | [
                        "github",
                        "event",
                        "workflow_run",
                        "head_repository",
                        "full_name"
                    ]
            )
        })
}

/// The lower-case names of a value such as `steps.build.outputs['version']`.
fn path_of_a_named_value(expression: &Expression) -> Option<Vec<String>> {
    if let ExpressionKind::ContextAccess(context) = &expression.kind {
        return Some(vec![context.case_insensitive_name()]);
    }
    let (receiver, _) = receiver_and_span_of_a_named_property(expression)?;
    let name = if let ExpressionKind::PropertyDereference { property, .. } = &expression.kind {
        property.case_insensitive_name()
    } else if let ExpressionKind::IndexAccess { index, .. } = &expression.kind
        && let ExpressionKind::StringLiteral(name) = &index.kind
    {
        name.to_lowercase()
    } else {
        return None;
    };
    let mut path = path_of_a_named_value(receiver)?;
    path.push(name);
    Some(path)
}

/// The runner returns the first truthy operand of `||` and the first falsy operand of `&&`, so
/// only the last operand of `&&` gives a value with text.
fn references_reaching_result(expression: &Expression) -> Vec<Vec<String>> {
    if let Some(path) = path_of_a_named_value(expression) {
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
