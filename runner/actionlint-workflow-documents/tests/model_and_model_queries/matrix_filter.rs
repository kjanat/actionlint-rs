use actionlint_workflow_documents::model::Matrix;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model_queries::MatrixFilterResult;
use actionlint_workflow_documents::model_queries::compare_matrix_value_with_filter;

use crate::lowered_workflow;

fn literal<T>(value: &Templated<T>) -> &T {
    value.literal().unwrap()
}

/// The text of each `exclude` value that can match the first value of the only matrix key, with the
/// result of the comparison.
fn filters_that_can_match<'text>(
    text: &'text str,
    matrix: &Matrix,
) -> Vec<(&'text str, MatrixFilterResult)> {
    let TemplatedMappingEntry::Named { value: values, .. } = &matrix.axes[0] else {
        panic!("{:?}", matrix.axes[0]);
    };
    let value = &literal(values)[0];
    literal(matrix.exclude.as_ref().unwrap())
        .iter()
        .flat_map(literal)
        .filter_map(|entry| match entry {
            TemplatedMappingEntry::Named { value: filter, .. } => Some(filter),
            TemplatedMappingEntry::ComputedName { .. } | TemplatedMappingEntry::Inserted { .. } => {
                None
            }
        })
        .map(|filter| {
            (
                &text[filter.span.start().to_usize()..filter.span.end().to_usize()],
                compare_matrix_value_with_filter(value, filter),
            )
        })
        .filter(|(_, result)| *result != MatrixFilterResult::Differs)
        .collect()
}

#[test]
fn a_matrix_filter_compares_each_leaf_with_the_runner_equality() {
    let text = include_str!("fixtures/matrix-filter-leaves-workflow.yml");
    let workflow = lowered_workflow(text);
    let actual: Vec<(&str, Vec<(&str, MatrixFilterResult)>)> = workflow
        .jobs
        .as_ref()
        .unwrap()
        .jobs
        .iter()
        .map(|job| {
            let strategy = literal(job.strategy.as_ref().unwrap());
            let matrix = literal(strategy.matrix.as_ref().unwrap());
            (job.id.value.as_str(), filters_that_can_match(text, matrix))
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: actual,
        expected: [
            (
                "object",
                vec![
                    ("{ RUNNER: UBUNTU-LATEST }", MatrixFilterResult::Matches),
                    ("{}", MatrixFilterResult::Matches),
                    (
                        "{ runner: \"${{ inputs.runner }}\" }",
                        MatrixFilterResult::Undecidable
                    ),
                    (
                        "{ \"${{ inputs.key }}\": windows-latest }",
                        MatrixFilterResult::Undecidable
                    ),
                ],
            ),
            (
                "array",
                vec![
                    ("[ubuntu]", MatrixFilterResult::Matches),
                    ("[]", MatrixFilterResult::Matches),
                    ("{ \"1\": latest }", MatrixFilterResult::Matches),
                ],
            ),
            ("keyed", vec![("[linux]", MatrixFilterResult::Matches)]),
            (
                "expression-row",
                vec![("{ name: windows }", MatrixFilterResult::Undecidable)],
            ),
            (
                "computed-key",
                vec![("{ name: windows }", MatrixFilterResult::Undecidable)],
            ),
            (
                "expression-leaf",
                vec![("{ name: windows }", MatrixFilterResult::Undecidable)],
            ),
        ],
    );
}
