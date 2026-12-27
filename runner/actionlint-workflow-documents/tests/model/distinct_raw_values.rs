use actionlint_workflow_documents::model::RawValue;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model::Workflow;
use actionlint_workflow_documents::model_queries::DistinctRawValues;
use actionlint_workflow_documents::model_queries::MatrixFilterResult;
use actionlint_workflow_documents::model_queries::ValuesOfAMatrixKey;
use actionlint_workflow_documents::model_queries::compare_matrix_value_with_filter;

use crate::lowered_workflow;

fn values_of_the_only_matrix_key(workflow: &Workflow) -> &[RawValue] {
    let job = &workflow.jobs.as_ref().unwrap().jobs[0];
    let matrix = job.strategy.as_ref().unwrap().literal().unwrap();
    let matrix = matrix.matrix.as_ref().unwrap().literal().unwrap();
    let TemplatedMappingEntry::Named {
        value: Templated::Literal(values),
        ..
    } = &matrix.axes[0]
    else {
        panic!("{:?}", matrix.axes[0]);
    };
    &values.value
}

#[test]
fn a_value_is_new_unless_it_equals_an_earlier_one() {
    let text = include_str!("fixtures/distinct-raw-values-workflow.yml");
    let workflow = lowered_workflow(text);
    let values = values_of_the_only_matrix_key(&workflow);
    let text_of = |value: &RawValue| {
        text[value.span.start().to_usize()..value.span.end().to_usize()].to_owned()
    };
    let mut distinct = DistinctRawValues::default();
    let repeated_values: Vec<String> = values
        .iter()
        .filter(|value| !distinct.add(value))
        .map(text_of)
        .collect();
    similar_asserts::assert_eq!(
        actual: repeated_values,
        expected: ["1.0", "-0.0", "~", "[1.0, one]", "{ b: [2], a: 1 }"]
    );
    let not_held: Vec<String> = values
        .iter()
        .filter(|value| !distinct.contains(value))
        .map(text_of)
        .collect();
    similar_asserts::assert_eq!(
        actual: not_held,
        expected: [
            ".nan",
            ".nan",
            "${{ github.ref }}",
            "${{ github.ref }}",
            "[\"${{ github.ref }}\"]",
            "[\"${{ github.ref }}\"]",
        ]
    );
}

#[test]
fn the_values_of_a_key_may_match_a_filter_unless_each_of_them_differs() {
    let text = include_str!("fixtures/distinct-raw-values-workflow.yml");
    let workflow = lowered_workflow(text);
    let values = values_of_the_only_matrix_key(&workflow);
    let mut wrong_answers = Vec::new();
    for first in 0..values.len() {
        for some_values in [
            &values[first..=first],
            &values[first..values.len().min(first + 4)],
        ] {
            let mut of_the_key = ValuesOfAMatrixKey::new(some_values);
            for filter in values {
                let expected = some_values.iter().any(|value| {
                    compare_matrix_value_with_filter(value, filter) != MatrixFilterResult::Differs
                });
                if of_the_key.one_may_match(filter) != expected {
                    wrong_answers.push((some_values, filter, expected));
                }
            }
        }
    }
    similar_asserts::assert_eq!(actual: wrong_answers, expected: vec![]);
}
