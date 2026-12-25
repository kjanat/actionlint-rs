use std::collections::BTreeMap;
use std::ops::Range;

use actionlint_github_actions_expressions::syntax::{
    Expression, ExpressionKind, LogicalOperator, parse_expression, scan_template_expressions,
};
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::{
    EnvironmentVariables, InterpolatedSegment, Templated, TemplatedMappingEntry,
};

use crate::expression_rule_support::receiver_and_span_of_a_named_property;

/// `gh` reads the first of these variables that is set.
///
/// - [`gh help environment`][gh-environment]
///
/// [gh-environment]: https://cli.github.com/manual/gh_help_environment
pub(crate) const TOKEN_VARIABLES_OF_THE_GITHUB_COMMAND_LINE: [&str; 2] =
    ["GH_TOKEN", "GITHUB_TOKEN"];

/// `gh` works on the repository in this variable when no option names one.
///
/// - [`gh help environment`][gh-environment]
///
/// [gh-environment]: https://cli.github.com/manual/gh_help_environment
pub(crate) const REPOSITORY_VARIABLE_OF_THE_GITHUB_COMMAND_LINE: &str = "GH_REPO";

/// What the file shows about a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeldValue {
    JobToken,
    /// The name of the repository of the workflow, or of its wiki.
    OwnRepository,
    Other,
    NotShownByTheFile,
}

impl HeldValue {
    pub(crate) fn can_be_the_job_token(self) -> bool {
        match self {
            Self::JobToken | Self::NotShownByTheFile => true,
            Self::OwnRepository | Self::Other => false,
        }
    }
}

/// The variables and inputs through which a step finds the job token, besides `github.token` and
/// `secrets.GITHUB_TOKEN`.
#[derive(Debug, Clone, Default)]
pub(crate) struct JobTokenHolders {
    /// The caller of a reusable workflow can pass its job token in any secret.
    a_caller_can_pass_the_secrets: bool,
    environment_variables: BTreeMap<String, HeldValue>,
    /// The inputs of the composite action around the step, in lower case.
    action_inputs: BTreeMap<String, HeldValue>,
}

impl JobTokenHolders {
    pub(crate) fn of_workflow(another_workflow_can_call_it: bool) -> Self {
        Self {
            a_caller_can_pass_the_secrets: another_workflow_can_call_it,
            ..Self::default()
        }
    }

    pub(crate) fn inside_composite_action(
        &self,
        action_inputs: BTreeMap<String, HeldValue>,
    ) -> Self {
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
        let entries = match environment {
            None => return holders,
            Some(Templated::Literal(variables)) => variables.value.entries.as_slice(),
            Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => {
                holders.doubt_every_variable();
                return holders;
            }
        };
        for entry in entries {
            if let TemplatedMappingEntry::Named { name, value } = entry {
                holders
                    .environment_variables
                    .insert(name.value.clone(), self.value_of(value));
            } else {
                holders.doubt_every_variable();
            }
        }
        holders
    }

    /// Something that the file leaves open can set the variable.
    pub(crate) fn doubt_variable(&mut self, name: &str) {
        self.environment_variables
            .insert(name.to_owned(), HeldValue::NotShownByTheFile);
    }

    fn doubt_every_variable(&mut self) {
        for held in self.environment_variables.values_mut() {
            *held = HeldValue::NotShownByTheFile;
        }
        for name in TOKEN_VARIABLES_OF_THE_GITHUB_COMMAND_LINE {
            self.doubt_variable(name);
        }
        self.doubt_variable(REPOSITORY_VARIABLE_OF_THE_GITHUB_COMMAND_LINE);
    }

    /// What the variable holds, or `None` when nothing in the file sets it.
    pub(crate) fn variable(&self, name: &str) -> Option<HeldValue> {
        self.environment_variables.get(name).copied()
    }

    pub(crate) fn variables_with_the_job_token(&self) -> impl Iterator<Item = &str> {
        self.environment_variables
            .iter()
            .filter(|(_, held)| **held == HeldValue::JobToken)
            .map(|(name, _)| name.as_str())
    }

    pub(crate) fn value_of<Value>(&self, value: &Templated<Value>) -> HeldValue {
        match value {
            Templated::Literal(_) => HeldValue::Other,
            Templated::SingleExpression(expression) => {
                self.value_of_expression(&expression.expression)
            }
            Templated::Interpolated(interpolated) => match interpolated.segments.as_slice() {
                [
                    InterpolatedSegment::Expression(repository),
                    InterpolatedSegment::Text(suffix),
                ] if suffix.value.trim_end() == ".wiki"
                    && self.value_of_expression(&repository.expression)
                        == HeldValue::OwnRepository =>
                {
                    HeldValue::OwnRepository
                }
                segments => what_a_text_holds(segments.iter().map(|segment| match segment {
                    InterpolatedSegment::Text(_) => HeldValue::Other,
                    InterpolatedSegment::Expression(expression) => {
                        self.value_of_expression(&expression.expression)
                    }
                })),
            },
        }
    }

    pub(crate) fn value_of_expression(&self, expression: &Expression) -> HeldValue {
        if let Some(path) = path_of_a_named_value(expression) {
            return self.named_value(&path);
        }
        let children: Vec<HeldValue> = expression
            .children()
            .into_iter()
            .map(|child| self.value_of_expression(child))
            .collect();
        let gives_one_of_its_children = matches!(
            expression.kind,
            ExpressionKind::Grouping { .. }
                | ExpressionKind::LogicalChain {
                    operator: LogicalOperator::Or,
                    ..
                }
        );
        match children.as_slice() {
            [HeldValue::JobToken, ..] if gives_one_of_its_children => HeldValue::JobToken,
            [first, others @ ..]
                if gives_one_of_its_children && others.iter().all(|other| other == first) =>
            {
                *first
            }
            _ => what_a_text_holds(children.into_iter()),
        }
    }

    /// The outputs of steps and jobs count as other values. The steps that can put the job token
    /// there are scripts and actions without known permissions.
    fn named_value(&self, path: &str) -> HeldValue {
        let input_or_variable = if let Some(input) = path.strip_prefix("inputs.") {
            self.action_inputs.get(input).copied()
        } else {
            path.strip_prefix("env.").and_then(|name| {
                self.environment_variables
                    .iter()
                    .find(|(variable, _)| variable.eq_ignore_ascii_case(name))
                    .map(|(_, held)| *held)
            })
        };
        match path {
            "github.token" | "secrets.github_token" => HeldValue::JobToken,
            "github.repository"
            | "github.event.repository.full_name"
            | "github.event.pull_request.base.repo.full_name"
            | "github.event.pull_request.head.repo.full_name"
            | "github.event.workflow_run.head_repository.full_name" => HeldValue::OwnRepository,
            _ if self.a_caller_can_pass_the_secrets && path.starts_with("secrets.") => {
                HeldValue::NotShownByTheFile
            }
            _ if [
                "github.", "job.", "matrix.", "needs.", "runner.", "secrets.", "steps.", "vars.",
            ]
            .iter()
            .any(|context| path.starts_with(context)) =>
            {
                HeldValue::Other
            }
            _ => input_or_variable.unwrap_or(HeldValue::NotShownByTheFile),
        }
    }

    /// Whether the value has text, or `None` when an expression can give an empty one. A secret
    /// counts as set.
    pub(crate) fn has_text(&self, value: &Templated<String>) -> Option<bool> {
        let can_be_empty = match value {
            Templated::Literal(text) => return Some(!text.value.trim().is_empty()),
            Templated::SingleExpression(expression) => {
                !path_of_a_named_value(&expression.expression)
                    .is_some_and(|path| path.starts_with("secrets."))
                    && !matches!(
                        self.value_of(value),
                        HeldValue::JobToken | HeldValue::OwnRepository
                    )
            }
            Templated::Interpolated(interpolated) => {
                !interpolated.segments.iter().any(|segment| {
                    matches!(segment, InterpolatedSegment::Text(text) if !text.value.trim().is_empty())
                })
            }
        };
        (!can_be_empty).then_some(true)
    }

    /// Whether an expression in a text of the file can give the job token.
    pub(crate) fn text_can_hold_the_job_token(&self, text: &str) -> bool {
        expressions_in(text)
            .iter()
            .any(|(_, expression)| self.value_of_expression(expression).can_be_the_job_token())
    }
}

/// A text that joins the job token with other text is no token.
fn what_a_text_holds(mut parts: impl Iterator<Item = HeldValue>) -> HeldValue {
    if parts.any(HeldValue::can_be_the_job_token) {
        HeldValue::NotShownByTheFile
    } else {
        HeldValue::Other
    }
}

/// The expressions of a text with the place of each `${{ }}`.
pub(crate) fn expressions_in(text: &str) -> Vec<(Range<usize>, Expression)> {
    let byte_range = |span: Span| span.start().to_usize()..span.end().to_usize();
    scan_template_expressions(text)
        .terminated_expressions
        .into_iter()
        .filter_map(|template| {
            let expression = parse_expression(text.get(byte_range(template.inner_span))?);
            Some((byte_range(template.delimited_span), expression.expression))
        })
        .collect()
}

/// The lower-case path of a value such as `steps.build.outputs['version']`, with a dot between its
/// names.
fn path_of_a_named_value(expression: &Expression) -> Option<String> {
    if let ExpressionKind::ContextAccess(context) = &expression.kind {
        return Some(context.case_insensitive_name());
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
    Some(format!("{}.{name}", path_of_a_named_value(receiver)?))
}
