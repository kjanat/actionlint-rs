use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::DistinctValues;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::runner_values::ValuesByName;
use actionlint_github_actions_expressions::runner_values::equals_ordinal_ignore_case;
use actionlint_github_actions_expressions::runner_values::ordinal_ignore_case_key;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::MatrixStrategy;
use actionlint_rule_analysis::subjects::MatrixStrategyView;
use actionlint_workflow_documents::model::Matrix as MatrixDeclaration;
use actionlint_workflow_documents::model::MatrixCombination;
use actionlint_workflow_documents::model::RawValue;
use actionlint_workflow_documents::model::RawValueKind;
use actionlint_workflow_documents::model::ScalarValue;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;

/// The Go implementation ships this rule disabled.
///
/// - [`rules.md`, line 791][mixed-type-matrix-filters-disabled]
///
/// [mixed-type-matrix-filters-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L791
pub struct MixedTypeMatrixFilters;

pub const MATRIX_FILTER_COMPARES_DIFFERENT_TYPES: RuleCode =
    RuleCode::new("matrix-filter-compares-different-types", Severity::Warning);

impl Rule for MixedTypeMatrixFilters {
    type Subject = MatrixStrategy;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "mixed-type-matrix-filters",
        "Report a matrix include or exclude value whose scalar type differs from the \
                      vector values it is compared with",
        &[&MATRIX_FILTER_COMPARES_DIFFERENT_TYPES],
    )
    .disabled_until_the_configuration_enables_it();

    /// The runner matches an include or exclude value with the loose equality of expressions.
    ///
    /// - [`MatrixBuilder.cs`, line 609][matrix-filter-comparison]
    ///
    /// [matrix-filter-comparison]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/MatrixBuilder.cs#L609
    fn check<'project>(
        &self,
        subject: &MatrixStrategyView<'project>,
        _context: &RuleContext<'project, MatrixStrategy>,
        report: &mut Reporter,
    ) {
        let Some(strategy) = subject.strategy.literal() else {
            return;
        };
        let Some(Templated::Literal(matrix)) = &strategy.matrix else {
            return;
        };
        let Some(vectors) = literal_vectors(&matrix.value) else {
            return;
        };
        let vectors_by_name: ValuesByName<(&str, ValuesOfAVector<'_>)> = vectors
            .into_iter()
            .map(|(name, values)| (name, (name, ValuesOfAVector::new(values))))
            .collect();
        for filter in literal_filters(&matrix.value) {
            for pair in filter {
                let TemplatedMappingEntry::Named { name, value } = pair else {
                    continue;
                };
                let Some((vector_name, values)) = vectors_by_name.first(&name.value) else {
                    continue;
                };
                if values.one_may_differ_in_type_from(value) {
                    report.report(
                        &MATRIX_FILTER_COMPARES_DIFFERENT_TYPES,
                        value.span,
                        DiagnosticWording::stating(format!(
                            "{} is another type than the values in matrix \"{vector_name}\", so GitHub converts them to compare them",
                            text_or_kind_of(value)
                        )),
                    );
                }
            }
        }
    }
}

fn literal_vectors(matrix: &MatrixDeclaration) -> Option<Vec<(&str, &[RawValue])>> {
    let literal_filters =
        |filters: Option<&Templated<Vec<Templated<MatrixCombination>>>>| match filters {
            Some(Templated::Literal(_)) | None => true,
            Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => false,
        };
    if !literal_filters(matrix.include.as_ref()) || !literal_filters(matrix.exclude.as_ref()) {
        return None;
    }
    matrix
        .axes
        .iter()
        .map(|axis| match axis {
            TemplatedMappingEntry::Named {
                name,
                value: Templated::Literal(values),
            } => Some((name.value.as_str(), values.value.as_slice())),
            TemplatedMappingEntry::Named {
                value: Templated::SingleExpression(_) | Templated::Interpolated(_),
                ..
            }
            | TemplatedMappingEntry::ComputedName { .. }
            | TemplatedMappingEntry::Inserted { .. } => None,
        })
        .collect()
}

fn literal_filters(matrix: &MatrixDeclaration) -> Vec<&MatrixCombination> {
    [matrix.include.as_ref(), matrix.exclude.as_ref()]
        .into_iter()
        .flatten()
        .flat_map(|filters| match filters {
            Templated::Literal(filters) => filters.value.as_slice(),
            Templated::SingleExpression(_) | Templated::Interpolated(_) => &[],
        })
        .filter_map(|filter| match filter {
            Templated::Literal(filter) => Some(&filter.value),
            Templated::SingleExpression(_) | Templated::Interpolated(_) => None,
        })
        .collect()
}

fn text_or_kind_of(value: &RawValue) -> String {
    match &value.kind {
        RawValueKind::Scalar(ScalarValue::Null) => "null".to_owned(),
        RawValueKind::Scalar(ScalarValue::Boolean(value)) => value.to_string(),
        RawValueKind::Scalar(ScalarValue::Number(value)) => value.to_string(),
        RawValueKind::Scalar(ScalarValue::String(value)) => format!("text \"{value}\""),
        RawValueKind::Sequence(_) => "this list".to_owned(),
        RawValueKind::Mapping(_) => "this mapping".to_owned(),
        RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Unavailable => "this value".to_owned(),
    }
}

fn is_unknown(value: &RawValue) -> bool {
    match &value.kind {
        RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Unavailable => true,
        RawValueKind::Scalar(_) | RawValueKind::Sequence(_) | RawValueKind::Mapping(_) => false,
    }
}

/// The types in a value, on which alone [`filter_may_compare_different_types`] depends.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum TypesInAValue {
    Scalar(ScalarKind),
    Sequence(Vec<Self>),
    Mapping(Vec<(Option<String>, Self)>),
    Expression,
    Unavailable,
}

impl TypesInAValue {
    fn of(value: &RawValue) -> Self {
        match &value.kind {
            RawValueKind::Scalar(scalar) => Self::Scalar(scalar_kind(scalar)),
            RawValueKind::Sequence(items) => Self::Sequence(items.iter().map(Self::of).collect()),
            RawValueKind::Mapping(entries) => Self::Mapping(
                entries
                    .iter()
                    .map(|entry| {
                        let key = entry.literal_key().map(ordinal_ignore_case_key);
                        (key, Self::of(&entry.value))
                    })
                    .collect(),
            ),
            RawValueKind::SingleExpression(_) | RawValueKind::Interpolated(_) => Self::Expression,
            RawValueKind::Unavailable => Self::Unavailable,
        }
    }
}

struct ValuesOfAVector<'project> {
    /// The first value with each combination of types.
    with_distinct_types: Vec<&'project RawValue>,
}

impl<'project> ValuesOfAVector<'project> {
    fn new(values: &'project [RawValue]) -> Self {
        let mut types = DistinctValues::default();
        Self {
            with_distinct_types: values
                .iter()
                .filter(|value| types.add(TypesInAValue::of(value)))
                .collect(),
        }
    }

    /// Whether [`filter_may_compare_different_types`] is true for one of the values.
    fn one_may_differ_in_type_from(&self, filter: &RawValue) -> bool {
        self.with_distinct_types
            .iter()
            .any(|value| filter_may_compare_different_types(value, filter))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ScalarKind {
    Null,
    Boolean,
    Number,
    String,
}

fn scalar_kind(scalar: &ScalarValue) -> ScalarKind {
    match scalar {
        ScalarValue::Null => ScalarKind::Null,
        ScalarValue::Boolean(_) => ScalarKind::Boolean,
        ScalarValue::Number(_) => ScalarKind::Number,
        ScalarValue::String(_) => ScalarKind::String,
    }
}

enum Member<'value> {
    Found(&'value RawValue),
    Missing,
}

fn member_by_name<'value>(container: &'value RawValue, name: &str) -> Member<'value> {
    match &container.kind {
        RawValueKind::Mapping(entries) => entries
            .iter()
            .find(|entry| {
                entry
                    .literal_key()
                    .is_some_and(|key| equals_ordinal_ignore_case(key, name))
            })
            .map_or(Member::Missing, |entry| Member::Found(&entry.value)),
        RawValueKind::Sequence(items) => name
            .parse::<usize>()
            .ok()
            .and_then(|position| items.get(position))
            .map_or(Member::Missing, Member::Found),
        RawValueKind::Scalar(_)
        | RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Unavailable => Member::Missing,
    }
}

fn sequence_item_is_unknown(container: &RawValue, position: usize) -> bool {
    match &container.kind {
        RawValueKind::Sequence(items) => items.get(position).is_some_and(is_unknown),
        RawValueKind::Scalar(_)
        | RawValueKind::Mapping(_)
        | RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Unavailable => false,
    }
}

/// The comparison follows `FilterMayCompareDifferentTypes` of the Go implementation.
///
/// - [`comparisons.go`, line 61][go-filter-comparison]
///
/// [go-filter-comparison]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/workflows/matrix/comparisons.go#L61
fn filter_may_compare_different_types(axis: &RawValue, filter: &RawValue) -> bool {
    if is_unknown(filter) {
        return false;
    }
    match &axis.kind {
        RawValueKind::Unavailable => return false,
        RawValueKind::SingleExpression(_) | RawValueKind::Interpolated(_) => {
            return unknown_type_mismatch(filter);
        }
        RawValueKind::Scalar(_) | RawValueKind::Sequence(_) | RawValueKind::Mapping(_) => {}
    }
    match &filter.kind {
        RawValueKind::Mapping(entries) => entries.iter().any(|entry| {
            let Some(name) = entry.literal_key() else {
                return false;
            };
            if name
                .parse::<usize>()
                .is_ok_and(|position| sequence_item_is_unknown(axis, position))
            {
                return false;
            }
            match member_by_name(axis, name) {
                Member::Found(actual) => filter_may_compare_different_types(actual, &entry.value),
                Member::Missing => missing_type_mismatch(&entry.value),
            }
        }),
        RawValueKind::Sequence(items) => {
            for (position, expected) in items.iter().enumerate() {
                if is_unknown(expected) || sequence_item_is_unknown(axis, position) {
                    return false;
                }
                let mismatch = match member_by_name(axis, &position.to_string()) {
                    Member::Found(actual) => filter_may_compare_different_types(actual, expected),
                    Member::Missing => missing_type_mismatch(expected),
                };
                if mismatch {
                    return true;
                }
            }
            false
        }
        RawValueKind::Scalar(expected) => match &axis.kind {
            RawValueKind::Scalar(actual) => scalar_kind(actual) != scalar_kind(expected),
            RawValueKind::Sequence(_)
            | RawValueKind::Mapping(_)
            | RawValueKind::SingleExpression(_)
            | RawValueKind::Interpolated(_)
            | RawValueKind::Unavailable => false,
        },
        RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Unavailable => false,
    }
}

fn missing_type_mismatch(filter: &RawValue) -> bool {
    match &filter.kind {
        RawValueKind::Scalar(ScalarValue::Null)
        | RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Unavailable => false,
        RawValueKind::Mapping(entries) => entries
            .iter()
            .any(|entry| missing_type_mismatch(&entry.value)),
        RawValueKind::Sequence(items) => items.iter().any(missing_type_mismatch),
        RawValueKind::Scalar(
            ScalarValue::Boolean(_) | ScalarValue::Number(_) | ScalarValue::String(_),
        ) => true,
    }
}

fn unknown_type_mismatch(filter: &RawValue) -> bool {
    match &filter.kind {
        RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Unavailable => false,
        RawValueKind::Mapping(entries) => entries
            .iter()
            .any(|entry| unknown_type_mismatch(&entry.value)),
        RawValueKind::Sequence(items) => {
            for item in items {
                if is_unknown(item) {
                    return false;
                }
                if unknown_type_mismatch(item) {
                    return true;
                }
            }
            false
        }
        RawValueKind::Scalar(scalar) => match scalar_kind(scalar) {
            ScalarKind::Boolean | ScalarKind::Number => true,
            ScalarKind::Null | ScalarKind::String => false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actionlint_source_text::SourceId;
    use actionlint_source_text::SourceText;
    use actionlint_workflow_documents::document_reading::read_document;
    use actionlint_workflow_documents::model::Document;
    use actionlint_workflow_documents::model::DocumentKind;

    fn values_of_the_only_vector(text: &str) -> Vec<RawValue> {
        let source = SourceText::new(SourceId::new(0), "ci.yml", text).unwrap();
        let Some(Document::WorkflowFile(workflow)) =
            read_document(&source, DocumentKind::Workflow).model
        else {
            panic!("no workflow");
        };
        let job = &workflow.jobs.as_ref().unwrap().jobs[0];
        let strategy = job.strategy.as_ref().unwrap().literal().unwrap();
        let matrix = strategy.matrix.as_ref().unwrap().literal().unwrap();
        literal_vectors(matrix).unwrap()[0].1.to_vec()
    }

    #[test]
    fn a_filter_differs_in_type_from_a_vector_when_it_does_from_one_of_its_values() {
        let values = values_of_the_only_vector(include_str!(
            "fixtures/matrix-vector-with-values-of-each-type-workflow.yml"
        ));
        let mut wrong_answers = Vec::new();
        for first in 0..values.len() {
            for some_values in [&values[first..=first], &values[first..]] {
                let of_the_vector = ValuesOfAVector::new(some_values);
                for filter in &values {
                    let expected = some_values
                        .iter()
                        .any(|value| filter_may_compare_different_types(value, filter));
                    if of_the_vector.one_may_differ_in_type_from(filter) != expected {
                        wrong_answers.push((some_values, filter, expected));
                    }
                }
            }
        }
        similar_asserts::assert_eq!(actual: wrong_answers, expected: vec![]);
    }

    #[test]
    fn a_filter_is_compared_with_one_of_many_values_with_the_same_types() {
        let compared = [10, 1000].map(|count| {
            let written: Vec<String> = (0..count)
                .map(|number| format!("{{ name: v{number}, number: {number} }}, {number}"))
                .collect();
            let workflow = include_str!("fixtures/matrix-vector-to-fill-workflow.yml")
                .replace("VALUES", &written.join(", "));
            let values = values_of_the_only_vector(&workflow);
            (
                values.len(),
                ValuesOfAVector::new(&values).with_distinct_types.len(),
            )
        });
        similar_asserts::assert_eq!(actual: compared, expected: [(20, 2), (2000, 2)]);
    }
}
