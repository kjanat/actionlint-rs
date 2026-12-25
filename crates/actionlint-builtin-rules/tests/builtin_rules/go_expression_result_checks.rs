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
            "this ${{ }} yields a value of type string for matrix, and GitHub fails the run at startup",
            Some("matrix needs an object of axes"),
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
            "this ${{ }} yields a value of type string for a matrix axis, and GitHub fails the run at startup",
            Some("a matrix axis needs an array of values"),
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
            "this ${{ }} yields a value of type string for matrix include or exclude, and GitHub fails the run at startup",
            Some("include and exclude need an array of objects"),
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
            "this ${{ }} yields an array whose item 0 is a number for matrix include or exclude, and GitHub fails the run at startup",
            Some("give each item of include and exclude as an object of axis values"),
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
            "this ${{ }} yields a value of type string for ports, and the runner fails the job",
            Some("ports needs an array of strings"),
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
            "this ${{ }} yields a value of type array<number> for concurrency.group, and GitHub fails the run at startup",
            Some("concurrency.group needs a string"),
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
            "this ${{ }} yields a value of type array<number> for environment, and GitHub fails the run at startup",
            Some("environment needs a string or an object"),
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
            "this ${{ }} yields an object without the property \"group\" for concurrency, and GitHub fails the run at startup",
            Some("add \"group\" to the object"),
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
            "this ${{ }} yields an object with the property \"foo\" for defaults.run, and the runner fails the job",
            Some("give defaults.run only the properties \"shell\" and \"working-directory\""),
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
            "this ${{ }} yields an object with an empty property name for env, and the runner fails the job",
            Some("give every variable a name"),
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
            "this ${{ }} yields a value of type object for env, and the runner fails the step",
            Some("env needs a string"),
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
            "GitHub truncates max-parallel 1.5 to 1",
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
            "max-parallel 0 is not greater than zero, so GitHub runs every combination at once",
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
            "runs-on lists no label, and the job waits for a runner until it is cancelled",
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
            "runs-on lists no label, and the job waits for a runner until it is cancelled",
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
            "concurrency sets queue: max together with cancel-in-progress: true through an expression, and GitHub fails the run at startup",
            Some("remove cancel-in-progress or use queue: single"),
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
            "concurrency sets queue: max together with cancel-in-progress: true through an expression, and GitHub fails the run at startup",
            Some("remove cancel-in-progress or use queue: single"),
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
            "this ${{ }} yields a value of type string for defaults.run, and the runner fails the job",
            Some("defaults.run needs an object"),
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
            "this ${{ }} yields an empty shell for a matrix combination, and the runner fails the job",
            Some("give the shell a text in every matrix combination"),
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
            "this ${{ }} yields an object without the property \"name\" for environment, and GitHub fails the run at startup",
            Some("add \"name\" to the object"),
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
            "concurrency sets queue: max together with cancel-in-progress: true through an expression, and GitHub fails the run at startup",
            Some("remove cancel-in-progress or use queue: single"),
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
            "concurrency sets queue: max together with cancel-in-progress: true, and GitHub Actions rejects the two together",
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
            "concurrency sets queue: max together with cancel-in-progress: true through an expression, and GitHub fails the run at startup",
            Some("remove cancel-in-progress or use queue: single"),
        )],
    );
}
