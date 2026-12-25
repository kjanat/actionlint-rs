use actionlint_workflow_documents::model::{Matrix, Templated, TemplatedMappingEntry};
use actionlint_workflow_documents::model_queries::matrix_value_matches_exclude_filter;

use crate::lowered_workflow;

fn literal<T>(value: &Templated<T>) -> &T {
    value.literal().unwrap()
}

/// The text of each `exclude` value that matches the first value of the only matrix key.
fn matching_filters<'text>(text: &'text str, matrix: &Matrix) -> Vec<&'text str> {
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
        .filter(|filter| matrix_value_matches_exclude_filter(value, filter))
        .map(|filter| &text[filter.span.start().to_usize()..filter.span.end().to_usize()])
        .collect()
}

#[test]
fn an_exclude_filter_compares_each_leaf_with_the_runner_equality() {
    let text = include_str!("fixtures/matrix-exclude-filter-leaves-workflow.yml");
    let workflow = lowered_workflow(text);
    let actual: Vec<(&str, Vec<&str>)> = workflow
        .jobs
        .as_ref()
        .unwrap()
        .jobs
        .iter()
        .map(|job| {
            let strategy = literal(job.strategy.as_ref().unwrap());
            let matrix = literal(strategy.matrix.as_ref().unwrap());
            (job.id.value.as_str(), matching_filters(text, matrix))
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: actual,
        expected: [
            (
                "object",
                vec![
                    "{ RUNNER: UBUNTU-LATEST }",
                    "{}",
                    "{ runner: \"${{ inputs.runner }}\" }",
                    "{ \"${{ inputs.key }}\": windows-latest }",
                ],
            ),
            ("array", vec!["[ubuntu]", "[]", "{ \"1\": latest }"]),
            ("keyed", vec!["[linux]"]),
            ("expression-row", vec!["{ name: windows }"]),
            ("computed-key", vec!["{ name: windows }"]),
            ("expression-leaf", vec!["{ name: windows }"]),
        ],
    );
}
