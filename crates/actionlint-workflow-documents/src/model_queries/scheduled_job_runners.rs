use actionlint_github_actions_expressions::syntax::Expression;
use actionlint_github_actions_expressions::syntax::ExpressionKind;

use crate::model::EmbeddedExpression;
use crate::model::Job;
use crate::model::JobKind;
use crate::model::RawValue;
use crate::model::RawValueKind;
use crate::model::RunsOn;
use crate::model::ScalarValue;
use crate::model::Templated;
use crate::model_queries::matrix_domains::matrix_combinations_of;
use crate::model_queries::runner_knowledge::RunnerHosting;
use crate::model_queries::runner_knowledge::RunnerOperatingSystem;
use crate::model_queries::runner_knowledge::is_github_hosted_runner_label;
use crate::model_queries::runner_knowledge::operating_system_of_label;

pub type MatrixCombinationValues<'job> = Vec<(String, &'job RawValue)>;

#[derive(Debug, Clone, PartialEq)]
pub struct ScheduledJobRunner<'job> {
    pub labels: RunnerLabelsOfCombination,
    pub matrix_combination: MatrixCombinationValues<'job>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunnerLabelsOfCombination {
    Known {
        labels: Vec<String>,
        runner_group: Option<String>,
    },
    Undetermined,
}

impl ScheduledJobRunner<'_> {
    pub fn operating_system(&self) -> RunnerOperatingSystem {
        let RunnerLabelsOfCombination::Known { labels, .. } = &self.labels else {
            return RunnerOperatingSystem::Undetermined;
        };
        let mut operating_system = RunnerOperatingSystem::Undetermined;
        for label in labels {
            match (
                operating_system,
                operating_system_of_label(&label.to_ascii_lowercase()),
            ) {
                (_, RunnerOperatingSystem::Undetermined) => {}
                (RunnerOperatingSystem::Undetermined, next) => operating_system = next,
                (current, next) if current != next => return RunnerOperatingSystem::Undetermined,
                _ => {}
            }
        }
        operating_system
    }

    pub fn hosting(&self) -> RunnerHosting {
        match &self.labels {
            RunnerLabelsOfCombination::Known {
                labels,
                runner_group: None,
            } if matches!(labels.as_slice(), [label] if is_github_hosted_runner_label(label)) => {
                RunnerHosting::GitHubHosted
            }
            RunnerLabelsOfCombination::Known { .. } | RunnerLabelsOfCombination::Undetermined => {
                RunnerHosting::SelfHostedOrUndetermined
            }
        }
    }
}

/// The runners follow `Knowledge.ScheduledJobRunners` in the Go implementation: one runner for each
/// matrix combination, with `runs-on` read through the `matrix` values of that combination.
///
/// - [`scheduled_job_runners.go`, lines 15 to 54][scheduled-job-runners]
///
/// [scheduled-job-runners]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/runners/scheduled_job_runners.go#L15-L54
pub fn scheduled_runners_of_job(job: &Job) -> Option<Vec<ScheduledJobRunner<'_>>> {
    scheduled_runners_of_combinations(job, matrix_combinations_of(job).as_deref())
}

/// [`scheduled_runners_of_job`] for a caller that has the combinations of the matrix of the job, as
/// [`matrix_combinations_of`] gives them.
pub fn scheduled_runners_of_combinations<'job>(
    job: &'job Job,
    combinations_of_the_matrix: Option<&[MatrixCombinationValues<'job>]>,
) -> Option<Vec<ScheduledJobRunner<'job>>> {
    let JobKind::StepRunning(step_running) = &job.kind else {
        return None;
    };
    let runs_on = step_running.runs_on.as_ref()?;
    let without_a_matrix = [Vec::new()];
    let combinations = match &job.strategy {
        None => &without_a_matrix,
        Some(Templated::Literal(strategy)) if strategy.value.matrix.is_none() => &without_a_matrix,
        Some(_) => combinations_of_the_matrix?,
    };
    Some(
        combinations
            .iter()
            .map(|combination| ScheduledJobRunner {
                labels: runs_on_labels(runs_on, combination)
                    .unwrap_or(RunnerLabelsOfCombination::Undetermined),
                matrix_combination: combination.clone(),
            })
            .collect(),
    )
}

fn runs_on_labels(
    runs_on: &Templated<RunsOn>,
    combination: &[(String, &RawValue)],
) -> Option<RunnerLabelsOfCombination> {
    let (labels, runner_group) = match runs_on {
        Templated::Literal(runs_on) => match &runs_on.value {
            RunsOn::Labels(labels) => (labels_of_entries(labels, combination)?, None),
            RunsOn::Group { group, labels } => {
                let group = match group {
                    None => None,
                    Some(Templated::Literal(group)) => Some(group.value.clone()),
                    Some(Templated::SingleExpression(expression)) => {
                        match &matrix_value(expression, combination)?.kind {
                            RawValueKind::Scalar(ScalarValue::String(group)) => Some(group.clone()),
                            RawValueKind::Scalar(_)
                            | RawValueKind::SingleExpression(_)
                            | RawValueKind::Interpolated(_)
                            | RawValueKind::Sequence(_)
                            | RawValueKind::Mapping(_)
                            | RawValueKind::Unavailable => return None,
                        }
                    }
                    Some(Templated::Interpolated(_)) => return None,
                };
                let labels = match labels {
                    None => Vec::new(),
                    Some(Templated::Literal(labels)) => {
                        labels_of_entries(&labels.value, combination)?
                    }
                    Some(Templated::SingleExpression(expression)) => {
                        texts_of(matrix_value(expression, combination)?)?
                    }
                    Some(Templated::Interpolated(_)) => return None,
                };
                (labels, group)
            }
        },
        Templated::SingleExpression(expression) => {
            (texts_of(matrix_value(expression, combination)?)?, None)
        }
        Templated::Interpolated(_) => return None,
    };
    Some(RunnerLabelsOfCombination::Known {
        labels,
        runner_group,
    })
}

fn labels_of_entries(
    labels: &[Templated<String>],
    combination: &[(String, &RawValue)],
) -> Option<Vec<String>> {
    let mut texts = Vec::new();
    for label in labels {
        match label {
            Templated::Literal(label) => texts.push(label.value.clone()),
            Templated::SingleExpression(expression) => {
                texts.extend(texts_of(matrix_value(expression, combination)?)?);
            }
            Templated::Interpolated(_) => return None,
        }
    }
    Some(texts)
}

fn matrix_value<'job>(
    expression: &EmbeddedExpression,
    combination: &[(String, &'job RawValue)],
) -> Option<&'job RawValue> {
    let key = matrix_key_name(&expression.expression)?;
    combination
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, value)| *value)
}

fn texts_of(value: &RawValue) -> Option<Vec<String>> {
    match &value.kind {
        RawValueKind::Scalar(ScalarValue::String(text)) => Some(vec![text.clone()]),
        RawValueKind::Sequence(items) => items
            .iter()
            .map(|item| match &item.kind {
                RawValueKind::Scalar(ScalarValue::String(text)) => Some(text.clone()),
                RawValueKind::Scalar(_)
                | RawValueKind::SingleExpression(_)
                | RawValueKind::Interpolated(_)
                | RawValueKind::Sequence(_)
                | RawValueKind::Mapping(_)
                | RawValueKind::Unavailable => None,
            })
            .collect(),
        RawValueKind::Scalar(_)
        | RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Mapping(_)
        | RawValueKind::Unavailable => None,
    }
}

pub fn matrix_key_name(expression: &Expression) -> Option<String> {
    let ExpressionKind::PropertyDereference { receiver, property } = &expression.kind else {
        return None;
    };
    let ExpressionKind::ContextAccess(context) = &receiver.kind else {
        return None;
    };
    (context.case_insensitive_name() == "matrix").then(|| property.case_insensitive_name())
}
