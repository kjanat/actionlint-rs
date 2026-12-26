use indoc::{formatdoc, indoc};

use crate::common::workflow_findings;

/// The rule, code, text, statement and help of each finding of one rule.
fn reported(workflow: &str, rule: &str) -> Vec<(String, String, String, Option<String>)> {
    workflow_findings(workflow, rule)
        .into_iter()
        .map(|finding| (finding.code, finding.text, finding.message, finding.help))
        .collect()
}

fn finding(
    code: &str,
    text: &str,
    statement: &str,
    help: Option<&str>,
) -> (String, String, String, Option<String>) {
    (
        code.to_owned(),
        text.to_owned(),
        statement.to_owned(),
        help.map(str::to_owned),
    )
}

#[test]
fn a_matrix_expression_that_yields_no_object_is_a_result_type_error() {
    similar_asserts::assert_eq!(
        actual: reported(
            include_str!(
                "../../../../tests/fixtures/go-codes/expression/matrix-expression-not-object.yml"
            ),
            "expression-type",
        ),
        expected: [finding(
            "result-type",
            "${{ github.sha }}",
            "matrix needs an object of axes, \"github.sha\" gives a value of type string, so the run fails",
            None,
        )]
    );
}

#[test]
fn a_matrix_axis_expression_that_yields_no_array_is_a_result_type_error() {
    similar_asserts::assert_eq!(
        actual: reported(
            include_str!("../../../../tests/fixtures/go-codes/expression/matrix-row-not-array.yml"),
            "expression-type",
        ),
        expected: [finding(
            "result-type",
            "${{ github.sha }}",
            "a matrix axis needs an array of values, \"github.sha\" gives a value of type string, so the run fails",
            None,
        )]
    );
}

#[test]
fn an_include_expression_that_yields_no_array_is_a_result_type_error() {
    similar_asserts::assert_eq!(
        actual: reported(
            include_str!(
                "../../../../tests/fixtures/go-codes/expression/matrix-include-not-object.yml"
            ),
            "expression-type",
        ),
        expected: [finding(
            "result-type",
            "${{ github.sha }}",
            "include and exclude need an array of objects, \"github.sha\" gives a value of type string, so the run fails",
            None,
        )]
    );
}

#[test]
fn an_include_expression_whose_item_is_no_object_is_a_result_type_error() {
    similar_asserts::assert_eq!(
        actual: reported(
            include_str!(
                "../../../../tests/fixtures/go-codes/expression/matrix-include-element-not-object.yml"
            ),
            "expression-type",
        ),
        expected: [finding(
            "result-type",
            "${{ fromJSON('[1]') }}",
            "include and exclude need objects, item 1 of \"fromJSON('[1]')\" has type number, so the run fails",
            None,
        )]
    );
}

#[test]
fn a_container_ports_expression_that_yields_no_array_is_a_result_type_error() {
    similar_asserts::assert_eq!(
        actual: reported(
            include_str!("../../../../tests/fixtures/go-codes/expression/schema-not-array.yml"),
            "expression-type",
        ),
        expected: [finding(
            "result-type",
            "${{ github.sha }}",
            "ports needs an array of strings, \"github.sha\" gives a value of type string, so the job fails",
            None,
        )]
    );
}

#[test]
fn a_concurrency_group_expression_that_yields_an_array_is_a_result_type_error() {
    similar_asserts::assert_eq!(
        actual: reported(
            include_str!(
                "../../../../tests/fixtures/go-codes/expression/schema-scalar-wrong-type.yml"
            ),
            "expression-type",
        ),
        expected: [finding(
            "result-type",
            "${{ fromJSON('[1]') }}",
            "concurrency.group needs a string, \"fromJSON('[1]')\" gives a value of type array<number>, so the run fails",
            None,
        )]
    );
}

#[test]
fn an_environment_expression_that_yields_an_array_is_a_result_type_error() {
    similar_asserts::assert_eq!(
        actual: reported(
            include_str!(
                "../../../../tests/fixtures/go-codes/expression/schema-union-unsupported-type.yml"
            ),
            "expression-type",
        ),
        expected: [finding(
            "result-type",
            "${{ fromJSON('[1]') }}",
            "environment needs a string or an object, \"fromJSON('[1]')\" gives a value of type array<number>, so the run fails",
            None,
        )]
    );
}

#[test]
fn a_concurrency_expression_that_yields_an_object_without_group_is_a_result_type_error() {
    similar_asserts::assert_eq!(
        actual: reported(
            include_str!(
                "../../../../tests/fixtures/go-codes/expression/schema-required-property.yml"
            ),
            "expression-type",
        ),
        expected: [finding(
            "result-type",
            "${{ fromJSON('{\"cancel-in-progress\":true}') }}",
            "concurrency needs the property \"group\", \"fromJSON('{\"cancel-in-progress\":true}')\" gives an object without it, so the run fails",
            None,
        )]
    );
}

#[test]
fn a_defaults_run_expression_that_yields_an_unknown_property_is_a_result_type_error() {
    similar_asserts::assert_eq!(
        actual: reported(
            include_str!(
                "../../../../tests/fixtures/go-codes/expression/schema-unknown-property.yml"
            ),
            "expression-type",
        ),
        expected: [finding(
            "result-type",
            "${{ fromJSON('{\"foo\":\"x\"}') }}",
            "defaults.run takes only \"shell\" and \"working-directory\", \"fromJSON('{\"foo\":\"x\"}')\" also gives \"foo\", so the job fails",
            None,
        )]
    );
}

#[test]
fn an_env_expression_that_yields_an_empty_variable_name_is_a_result_type_error() {
    similar_asserts::assert_eq!(
        actual: reported(
            include_str!(
                "../../../../tests/fixtures/go-codes/expression/schema-empty-property-name.yml"
            ),
            "expression-type",
        ),
        expected: [finding(
            "result-type",
            "${{ fromJSON('{\"\":\"x\"}') }}",
            "\"fromJSON('{\"\":\"x\"}')\" gives env a variable without a name, so the job fails",
            None,
        )]
    );
}

#[test]
fn an_env_value_expression_that_yields_an_object_is_a_result_type_error() {
    similar_asserts::assert_eq!(
        actual: reported(
            include_str!("../../../../tests/fixtures/go-codes/expression/object-in-template.yml"),
            "expression-type",
        ),
        expected: [finding(
            "result-type",
            "${{ github.event }}",
            "env needs a string, \"github.event\" gives a value of type object, so the step fails",
            None,
        )]
    );
}

#[test]
fn a_max_parallel_expression_with_a_fraction_is_truncated() {
    similar_asserts::assert_eq!(
        actual: reported(
            include_str!(
                "../../../../tests/fixtures/go-codes/expression/max-parallel-fraction.yml"
            ),
            "numeric-values",
        ),
        expected: [finding(
            "truncated",
            "${{ 1.5 }}",
            "GitHub rounds max-parallel: 1.5 down to 1",
            None,
        )]
    );
}

#[test]
fn a_max_parallel_expression_of_zero_is_not_positive() {
    similar_asserts::assert_eq!(
        actual: reported(
            include_str!("../../../../tests/fixtures/go-codes/expression/max-parallel-zero.yml"),
            "numeric-values",
        ),
        expected: [finding(
            "non-positive",
            "${{ 0 }}",
            "max-parallel: 0 sets no limit, every matrix combination runs at once",
            None,
        )]
    );
}

#[test]
fn a_runs_on_expression_that_yields_an_empty_array_lists_no_label() {
    similar_asserts::assert_eq!(
        actual: reported(
            include_str!(
                "../../../../tests/fixtures/go-codes/expression/schema-empty-label-list.yml"
            ),
            "runner-label",
        ),
        expected: [finding(
            "empty-runner-label-list",
            "${{ fromJSON('[]') }}",
            "runs-on has no label, so the job never starts",
            None,
        )]
    );
}

#[test]
fn a_runs_on_labels_expression_that_yields_an_empty_array_lists_no_label() {
    similar_asserts::assert_eq!(
        actual: reported(
            include_str!(
                "../../../../tests/fixtures/go-codes/expression/runs-on-labels-empty-array.yml"
            ),
            "runner-label",
        ),
        expected: [finding(
            "empty-runner-label-list",
            "${{ fromJSON('[]') }}",
            "runs-on has no label, so the job never starts",
            None,
        )]
    );
}

#[test]
fn cancel_in_progress_true_from_an_expression_with_queue_max_is_an_error() {
    similar_asserts::assert_eq!(
        actual: reported(
            include_str!(
                "../../../../tests/fixtures/go-codes/expression/queue-max-with-cancel-in-progress-expression.yml"
            ),
            "concurrency-group",
        ),
        expected: [finding(
            "queue-maximum-with-cancel-in-progress",
            "${{ true }}",
            "this expression combines queue: max with cancel-in-progress: true",
            None,
        )]
    );
}

#[test]
fn a_concurrency_expression_with_queue_max_and_cancel_in_progress_true_is_an_error() {
    similar_asserts::assert_eq!(
        actual: reported(
            include_str!(
                "../../../../tests/fixtures/go-codes/expression/schema-queue-max-with-cancel-in-progress.yml"
            ),
            "concurrency-group",
        ),
        expected: [finding(
            "queue-maximum-with-cancel-in-progress",
            "${{ fromJSON('{\"group\":\"g\",\"queue\":\"max\",\"cancel-in-progress\":true}') }}",
            "this expression combines queue: max with cancel-in-progress: true",
            None,
        )]
    );
}

#[test]
fn a_defaults_run_expression_that_yields_text_is_a_result_type_error() {
    similar_asserts::assert_eq!(
        actual: reported(
            indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    defaults:
                      run: ${{ github.sha }}
                    steps:
                      - run: echo hi
            "#},
            "expression-type",
        ),
        expected: [finding(
            "result-type",
            "${{ github.sha }}",
            "defaults.run needs an object, \"github.sha\" gives a value of type string, so the job fails",
            None,
        )]
    );
}

/// GitHub failed a job at "Set up job" with "Unexpected value ''" for an empty shell from its
/// matrix.
///
/// - [run 51732678213][empty-from-matrix]
///
/// [empty-from-matrix]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678213
#[test]
fn a_default_shell_that_is_empty_in_a_matrix_combination_is_a_result_type_error() {
    let reported_with = |matrix: &str, shell: &str| {
        reported(
            &formatdoc! {r#"
                on: push
                jobs:
                  test:
                    strategy:
                      matrix: {matrix}
                    runs-on: ubuntu-latest
                    defaults:
                      run:
                        shell: {shell}
                        working-directory: ${{{{ matrix.shell || '.' }}}}
                    steps:
                      - run: echo hi
            "#},
            "expression-type",
        )
    };
    let finding_at = |text: &str| {
        vec![finding(
            "result-type",
            text,
            "the shell is empty for one matrix combination, so the job fails",
            None,
        )]
    };
    similar_asserts::assert_eq!(
        actual: [
            reported_with("{shell: ['']}", "${{ matrix.shell }}"),
            reported_with("{shell: [bash, '']}", "${{ matrix.shell }}"),
            reported_with(
                "{shell: [''], arguments: ['']}",
                "${{ matrix.shell }}${{ matrix.arguments }}"
            ),
            reported_with("{shell: ['']}", "bash ${{ matrix.shell }}{0}"),
            reported_with("{shell: [bash]}", "${{ matrix.shell }}"),
        ],
        expected: [
            finding_at("${{ matrix.shell }}"),
            finding_at("${{ matrix.shell }}"),
            finding_at("${{ matrix.shell }}"),
            Vec::new(),
            Vec::new(),
        ]
    );
}

#[test]
fn an_environment_expression_that_yields_an_object_without_name_is_a_result_type_error() {
    similar_asserts::assert_eq!(
        actual: reported(
            indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    environment: ${{ fromJSON('{"url":"https://example.com"}') }}
                    steps:
                      - run: echo hi
            "#},
            "expression-type",
        ),
        expected: [finding(
            "result-type",
            "${{ fromJSON('{\"url\":\"https://example.com\"}') }}",
            "environment needs the property \"name\", \"fromJSON('{\"url\":\"https://example.com\"}')\" gives an object without it, so the run fails",
            None,
        )]
    );
}

#[test]
fn values_the_runner_accepts_give_no_result_type_finding() {
    similar_asserts::assert_eq!(
        actual: reported(
            indoc! {r#"
                on: push
                concurrency: ${{ fromJSON('{"Group":"g"}') }}
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    defaults:
                      run: ${{ fromJSON('{"Shell":"bash"}') }}
                    env: ${{ fromJSON('{"NAME":"x"}') }}
                    strategy:
                      matrix:
                        os: ${{ fromJSON('["a"]') }}
                        include: ${{ fromJSON('[{"os":"b"}]') }}
                    steps:
                      - run: echo hi
                        env:
                          COUNT: ${{ 1 }}
            "#},
            "expression-type",
        ),
        expected: []
    );
}

#[test]
fn a_queue_expression_of_max_with_cancel_in_progress_true_is_an_error_at_the_queue() {
    similar_asserts::assert_eq!(
        actual: reported(
            indoc! {r#"
                on: push
                concurrency:
                  group: build
                  queue: ${{ format('{0}', 'max') }}
                  cancel-in-progress: true
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo hi
            "#},
            "concurrency-group",
        ),
        expected: [finding(
            "queue-maximum-with-cancel-in-progress",
            "${{ format('{0}', 'max') }}",
            "this expression combines queue: max with cancel-in-progress: true",
            None,
        )]
    );
}

#[test]
fn an_empty_labels_expression_next_to_a_group_lists_no_label_only_without_the_group() {
    similar_asserts::assert_eq!(
        actual: reported(
            indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on:
                      group: runners
                      labels: ${{ fromJSON('[]') }}
                    steps:
                      - run: echo hi
            "#},
            "runner-label",
        ),
        expected: []
    );
}

#[test]
fn a_string_literal_expression_reads_as_the_text_it_holds() {
    similar_asserts::assert_eq!(
        actual: reported(
            indoc! {r#"
                on: push
                concurrency:
                  group: build
                  queue: ${{ 'max' }}
                  cancel-in-progress: true
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo hi
            "#},
            "concurrency-group",
        ),
        expected: [finding(
            "queue-maximum-with-cancel-in-progress",
            "${{ 'max' }}",
            "queue: max and cancel-in-progress: true can't be used together",
            None,
        )]
    );
}

/// GitHub loads `cancel-in-progress: ${{ true }}` next to `queue: max` and fails the run at
/// startup.
#[test]
fn a_boolean_literal_expression_stays_an_expression() {
    similar_asserts::assert_eq!(
        actual: reported(
            include_str!(
                "../../../../crates/actionlint-conformance-testing/probes/github/2026-12-09-concurrency-queue-max-with-cancel-in-progress-from-an-expression/probe-cancel-in-progress-true-from-an-expression-with-queue-max.yml"
            ),
            "concurrency-group",
        ),
        expected: vec![finding(
            "queue-maximum-with-cancel-in-progress",
            "${{ true }}",
            "this expression combines queue: max with cancel-in-progress: true",
            None,
        )],
    );
}
