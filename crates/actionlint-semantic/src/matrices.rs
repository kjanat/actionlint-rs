use std::cell::OnceCell;
use std::hash::Hash;
use std::rc::Rc;

use actionlint_diagnostics::DistinctValues;
use actionlint_diagnostics::source_text::Span;
use actionlint_expressions::runner_values::RunnerExpressionValue;
use actionlint_expressions::runner_values::StringConversion;
use actionlint_expressions::runner_values::convert_to_predicate_string;
use actionlint_workflow::model::InterpolatedSegment;
use actionlint_workflow::model::InterpolatedText;
use actionlint_workflow::model::Job;
use actionlint_workflow::model::RawValue;
use actionlint_workflow::model::RawValueKind;
use actionlint_workflow::model::ScalarValue;
use actionlint_workflow::model_queries::MatrixCombinationValues;
use actionlint_workflow::model_queries::MatrixDomains;
use actionlint_workflow::model_queries::MatrixKeyDomain;
use actionlint_workflow::model_queries::MatrixKeyPresence;
use actionlint_workflow::model_queries::MatrixKeyValues;
use actionlint_workflow::model_queries::ScheduledJobRunner;
use actionlint_workflow::model_queries::matrix_combinations_of;
use actionlint_workflow::model_queries::matrix_domains_of;
use actionlint_workflow::model_queries::matrix_key_name;
use actionlint_workflow::model_queries::scheduled_runners_of_combinations;

use crate::documents::DocumentId;
use crate::readings::ReadingsByKey;

/// The matrix of each job of a project, for everything that reads it.
#[derive(Debug, Default)]
pub struct MatricesOfJobs<'project> {
    /// By the place of the id of the job.
    by_job: ReadingsByKey<(DocumentId, Span), MatrixOfJob<'project>>,
}

impl<'project> MatricesOfJobs<'project> {
    pub fn of_job(&self, document: DocumentId, job: &'project Job) -> Rc<MatrixOfJob<'project>> {
        self.by_job
            .get_or_read((document, job.id.span), || MatrixOfJob::new(job))
    }
}

/// What the matrix of one job gives. Each part is read when something first asks for it.
#[derive(Debug)]
pub struct MatrixOfJob<'project> {
    job: &'project Job,
    domains: OnceCell<Rc<MatrixDomains<'project>>>,
    combinations: OnceCell<Option<Vec<MatrixCombinationValues<'project>>>>,
    scheduled_runners: OnceCell<Option<Vec<ScheduledJobRunner<'project>>>>,
    texts_of_keys: ReadingsByKey<String, Option<MatrixKeyTexts>>,
    texts_in_combinations: ReadingsByKey<Vec<String>, Option<Vec<Vec<String>>>>,
    command_lines_of_shells: ReadingsByKey<Span, Option<Vec<String>>>,
}

/// The texts of a matrix key whose values are all known strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MatrixKeyTexts {
    pub(crate) lists_several_values: bool,
    /// Each text once.
    pub(crate) distinct_texts: Vec<String>,
}

impl<'project> MatrixOfJob<'project> {
    pub fn new(job: &'project Job) -> Self {
        Self {
            job,
            domains: OnceCell::new(),
            combinations: OnceCell::new(),
            scheduled_runners: OnceCell::new(),
            texts_of_keys: ReadingsByKey::default(),
            texts_in_combinations: ReadingsByKey::default(),
            command_lines_of_shells: ReadingsByKey::default(),
        }
    }

    pub fn job(&self) -> &'project Job {
        self.job
    }

    pub fn domains(&self) -> Rc<MatrixDomains<'project>> {
        Rc::clone(
            self.domains
                .get_or_init(|| Rc::new(matrix_domains_of(self.job))),
        )
    }

    /// The combinations that GitHub starts a job for, as [`matrix_combinations_of`] gives them.
    pub fn combinations(&self) -> Option<&[MatrixCombinationValues<'project>]> {
        self.combinations
            .get_or_init(|| matrix_combinations_of(self.job))
            .as_deref()
    }

    /// The runner of each combination, and of the only job without a matrix.
    pub fn scheduled_runners(&self) -> Option<&[ScheduledJobRunner<'project>]> {
        self.scheduled_runners
            .get_or_init(|| scheduled_runners_of_combinations(self.job, self.combinations()))
            .as_deref()
    }

    pub fn values_for_key(&self, key: &str) -> Option<Vec<String>> {
        Some(
            self.texts_of_key(key)
                .as_ref()
                .as_ref()?
                .distinct_texts
                .clone(),
        )
    }

    /// The texts of a key that every combination has, or `None` when one of its values is unknown
    /// or no string.
    pub(crate) fn texts_of_key(&self, key: &str) -> Rc<Option<MatrixKeyTexts>> {
        self.texts_of_keys.get_or_read(key.to_owned(), || {
            let domains = self.domains();
            let MatrixDomains::Keys(keys) = domains.as_ref() else {
                return None;
            };
            let Some(MatrixKeyDomain {
                values: MatrixKeyValues::Enumerated(values),
                presence: MatrixKeyPresence::InEveryCombination,
                ..
            }) = keys.iter().find(|domain| domain.name == key)
            else {
                return None;
            };
            Some(MatrixKeyTexts {
                lists_several_values: values.len() > 1,
                distinct_texts: distinct(values.iter().map(|value| text_of(value)))?,
            })
        })
    }

    /// The texts that these keys have together in a combination, each group of texts once.
    ///
    /// `None` when a combination lacks one of the keys or holds a value for it that is no string.
    pub fn texts_in_combinations(&self, keys: &[String]) -> Rc<Option<Vec<Vec<String>>>> {
        self.texts_in_combinations.get_or_read(keys.to_vec(), || {
            distinct(self.combinations()?.iter().map(|combination| {
                keys.iter()
                    .map(|key| text_of(value_of(combination, key)?))
                    .collect()
            }))
        })
    }

    /// Keep a value for each selected row, even when two rows have the same value.
    /// This keeps matrix and environment substitutions aligned in the script.
    pub fn template_column(
        &self,
        key: &str,
        rows: impl IntoIterator<Item = usize>,
    ) -> Option<Vec<String>> {
        let Some(combinations) = self.combinations() else {
            return self.values_for_key(key);
        };
        rows.into_iter()
            .map(|index| template_text(value_of(combinations.get(index)?, key)?))
            .collect()
    }

    pub(crate) fn interpolate(
        &self,
        text: &InterpolatedText,
        rows: impl IntoIterator<Item = usize>,
    ) -> Option<Vec<String>> {
        let combinations = self.combinations()?;
        rows.into_iter()
            .map(|row| {
                let combination = combinations.get(row)?;
                let mut value = String::new();
                for segment in &text.segments {
                    match segment {
                        InterpolatedSegment::Text(text) => value.push_str(&text.value),
                        InterpolatedSegment::Expression(expression) => {
                            let key = matrix_key_name(&expression.expression)?;
                            value.push_str(&template_text(value_of(combination, &key)?)?);
                        }
                    }
                }
                Some(value)
            })
            .collect()
    }

    /// The command lines of a `shell:` of the job, its steps or its workflow, by the place of that
    /// `shell:`.
    pub(crate) fn command_lines_of_shell(
        &self,
        shell: Span,
        read: impl FnOnce() -> Option<Vec<String>>,
    ) -> Rc<Option<Vec<String>>> {
        self.command_lines_of_shells.get_or_read(shell, read)
    }
}

fn distinct<Value: Clone + Eq + Hash>(
    values: impl Iterator<Item = Option<Value>>,
) -> Option<Vec<Value>> {
    let mut distinct = DistinctValues::default();
    for value in values {
        distinct.add(value?);
    }
    Some(distinct.into_vec())
}

fn value_of<'job>(
    combination: &MatrixCombinationValues<'job>,
    key: &str,
) -> Option<&'job RawValue> {
    combination
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| *value)
}

fn template_text(value: &RawValue) -> Option<String> {
    let RawValueKind::Scalar(scalar) = &value.kind else {
        return None;
    };
    let value = match scalar {
        ScalarValue::String(text) => return Some(text.clone()),
        ScalarValue::Number(number) => RunnerExpressionValue::Number(*number),
        ScalarValue::Boolean(value) => RunnerExpressionValue::Boolean(*value),
        ScalarValue::Null => RunnerExpressionValue::Null,
    };
    match convert_to_predicate_string(&value) {
        StringConversion::Determined(text) => Some(text),
        StringConversion::Undetermined => None,
    }
}

fn text_of(value: &RawValue) -> Option<String> {
    match &value.kind {
        RawValueKind::Scalar(ScalarValue::String(text)) => Some(text.clone()),
        RawValueKind::Scalar(_)
        | RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Sequence(_)
        | RawValueKind::Mapping(_)
        | RawValueKind::Unavailable => None,
    }
}

#[cfg(test)]
mod tests {
    use actionlint_workflow::model::DocumentKind;

    use super::*;
    use crate::DocumentRole;
    use crate::Project;
    use crate::ProjectBuilder;
    use crate::expressions::CallGraphAndTypedExpressions;

    fn project_with_shells_from_one_matrix() -> Project {
        let mut builder = ProjectBuilder::new();
        builder
            .add_document(
                "ci.yml",
                include_str!("fixtures/shells-from-one-matrix-workflow.yml"),
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        builder.build()
    }

    #[test]
    fn job_expressions_and_shells_read_one_matrix() {
        let project = project_with_shells_from_one_matrix();
        let document = &project.documents()[0];
        let graph_and_expressions = CallGraphAndTypedExpressions::new(&project);
        let call_graph = graph_and_expressions.call_graph();
        let matrix = call_graph
            .matrices_of_jobs()
            .of_job(document.id(), document.job_named("test").unwrap());
        let lazy_states = || {
            (
                matrix.domains.get().is_some(),
                matrix.combinations.get().is_some(),
            )
        };
        let before = lazy_states();
        let expression_count = graph_and_expressions
            .expressions()
            .expression_occurrences()
            .len();
        let after_the_expressions = lazy_states();
        let shell_counts: Vec<usize> = call_graph
            .step_sites()
            .iter()
            .map(|site| call_graph.possible_shells_of_step(site).len())
            .collect();
        similar_asserts::assert_eq!(
            actual: (expression_count, shell_counts),
            expected: (2, vec![2, 2])
        );
        similar_asserts::assert_eq!(
            actual: [before, after_the_expressions, lazy_states()],
            expected: [(false, false), (true, false), (true, true)]
        );
        let text = document.source().text();
        let start = text.find("${{ matrix.shell }}").unwrap();
        let shell = Span::between_offsets_saturating(start, start + "${{ matrix.shell }}".len());
        similar_asserts::assert_eq!(
            actual: matrix.command_lines_of_shell(shell, || None).as_ref(),
            expected: &Some(vec!["bash".to_owned(), "sh".to_owned()])
        );
    }

    #[test]
    fn everything_that_reads_a_matrix_shares_each_of_its_readings() {
        let project = project_with_shells_from_one_matrix();
        let document = &project.documents()[0];
        let job = document.job_named("test").unwrap();
        let matrices = MatricesOfJobs::default();
        let keys = ["shell".to_owned()];
        let [first, again] = [(); 2].map(|()| matrices.of_job(document.id(), job));
        similar_asserts::assert_eq!(
            actual: first.texts_in_combinations(&keys).as_ref(),
            expected: &Some(vec![vec!["bash".to_owned()], vec!["sh".to_owned()]])
        );
        similar_asserts::assert_eq!(
            actual: [
                Rc::ptr_eq(&first, &again),
                Rc::ptr_eq(&first.domains(), &again.domains()),
                Rc::ptr_eq(&first.texts_of_key("shell"), &again.texts_of_key("shell")),
                Rc::ptr_eq(
                    &first.texts_in_combinations(&keys),
                    &again.texts_in_combinations(&keys)
                ),
                Rc::ptr_eq(
                    &first.command_lines_of_shell(job.id.span, || None),
                    &again.command_lines_of_shell(job.id.span, || None)
                ),
                std::ptr::eq(
                    first.combinations().unwrap(),
                    again.combinations().unwrap()
                ),
                std::ptr::eq(
                    first.scheduled_runners().unwrap(),
                    again.scheduled_runners().unwrap()
                ),
            ],
            expected: [true; 7]
        );
    }
}
