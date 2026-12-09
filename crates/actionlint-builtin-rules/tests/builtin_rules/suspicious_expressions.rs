use crate::common::{Finding, manifest_findings, workflow_findings};
use indoc::indoc;

fn found(findings: &[Finding]) -> Vec<(&str, &str, &str, Option<&str>)> {
    findings
        .iter()
        .map(|finding| {
            (
                finding.code.as_str(),
                finding.text.as_str(),
                finding.message.as_str(),
                finding.help.as_deref(),
            )
        })
        .collect()
}

#[test]
fn coercion_reports_an_object_compared_with_a_string_from_the_go_fixture() {
    let findings = workflow_findings(
        include_str!("../../../../tests/fixtures/go-codes/coercion/coercion-comparison.yml"),
        "coercion",
    );
    similar_asserts::assert_eq!(
        actual: found(&findings),
        expected: [(
            "comparison-relies-on-coercion",
            "github.event == 'push'",
            "comparing object and string with == relies on Actions coercion",
            Some("compare values of the types you intended"),
        )]
    );
}

#[test]
fn coercion_reports_an_array_compared_with_a_string_in_an_action_manifest_from_the_go_fixture() {
    let findings = manifest_findings(
        include_str!(
            "../../../../tests/fixtures/go-codes/coercion/coercion-in-action-manifest/action.yml"
        ),
        "coercion",
    );
    similar_asserts::assert_eq!(
        actual: found(&findings),
        expected: [(
            "comparison-relies-on-coercion",
            "fromJSON('[1]') == 'one'",
            "comparing array and string with == relies on Actions coercion",
            Some("compare values of the types you intended"),
        )]
    );
}

#[test]
fn coercion_reports_a_boolean_argument_converted_to_a_string_from_the_go_fixture() {
    let findings = workflow_findings(
        include_str!("../../../../tests/fixtures/go-codes/coercion/coercion-string-argument.yml"),
        "coercion",
    );
    similar_asserts::assert_eq!(
        actual: found(&findings),
        expected: [(
            "argument-converted-to-string",
            "github.ref_protected",
            "the first argument of startsWith() converts bool to a string",
            Some("pass a string, or test the value directly"),
        )]
    );
}

#[test]
fn coercion_reports_ordering_with_null_booleans_or_collections_and_skips_any_and_null_equality() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
                    if: github.ref_protected < 1
                  - run: echo
                    if: null >= 1
                  - run: echo
                    if: github.event > 'a'
                  - run: echo
                    if: github.event == null
                  - run: echo
                    if: fromJSON(github.event_name) == 'push'
                  - run: echo
                    if: github.run_number < 3
                  - run: echo
                    if: github.event == github.event
        "#},
        "coercion",
    );
    similar_asserts::assert_eq!(
        actual: found(&findings)
            .iter()
            .map(|(code, text, message, _)| (*code, *text, *message))
            .collect::<Vec<_>>(),
        expected: [
            (
                "comparison-relies-on-coercion",
                "github.ref_protected < 1",
                "comparing bool and number with < relies on Actions coercion",
            ),
            (
                "comparison-relies-on-coercion",
                "null >= 1",
                "comparing null and number with >= relies on Actions coercion",
            ),
            (
                "comparison-relies-on-coercion",
                "github.event > 'a'",
                "comparing object and string with > relies on Actions coercion",
            ),
        ]
    );
}

#[test]
fn coercion_reports_string_parameters_of_every_converting_function_and_skips_skipped_calls() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
                    if: endsWith('x', github.ref_protected)
                  - run: echo
                    if: contains(null, 'x')
                  - run: echo
                    if: contains(fromJSON('[1]'), true)
                  - run: echo
                    if: fromJSON(null)
                  - run: echo
                    if: hashFiles(true) != ''
                  - run: echo
                    if: join(fromJSON('[1, 2]'), true) != ''
                  - run: echo
                    if: format('{0}', true) != ''
                  - run: echo
                    if: false && startsWith(true, 'x')
                  - run: echo
                    if: github.ref_protected && startsWith(true, 'x')
                  - run: echo
                    if: startsWith(fromJSON(github.event_name), true)
        "#},
        "coercion",
    );
    similar_asserts::assert_eq!(
        actual: found(&findings)
            .iter()
            .map(|(_, text, message, _)| (*text, *message))
            .collect::<Vec<_>>(),
        expected: [
            (
                "github.ref_protected",
                "the second argument of endsWith() converts bool to a string",
            ),
            (
                "null",
                "the first argument of contains() converts null to a string",
            ),
            (
                "null",
                "the first argument of fromJSON() converts null to a string",
            ),
            (
                "true",
                "the first argument of hashFiles() converts bool to a string",
            ),
            (
                "true",
                "the second argument of join() converts bool to a string",
            ),
            (
                "true",
                "the first argument of startsWith() may convert bool to a string",
            ),
            (
                "true",
                "the second argument of startsWith() may convert bool to a string",
            ),
        ]
    );
}

#[test]
fn string_conditions_reports_a_bare_string_reference_from_the_go_fixtures() {
    let workflow = workflow_findings(
        include_str!("../../../../tests/fixtures/go-codes/string-conditions/string-conditions.yml"),
        "string-conditions",
    );
    similar_asserts::assert_eq!(
        actual: found(&workflow),
        expected: [(
            "bare-string-condition",
            "github.head_ref",
            "a bare string condition is true for every non-empty string, \"false\" and \"0\" included",
            Some("compare the string explicitly, or parse a boolean with fromJSON()"),
        )]
    );
    let manifest = manifest_findings(
        include_str!(
            "../../../../tests/fixtures/go-codes/string-conditions/string-conditions-in-action-manifest/action.yml"
        ),
        "string-conditions",
    );
    similar_asserts::assert_eq!(
        actual: manifest
            .iter()
            .map(|finding| finding.text.as_str())
            .collect::<Vec<_>>(),
        expected: ["inputs.enabled"]
    );
}

#[test]
fn string_conditions_reports_documented_event_text_and_skips_other_conditions() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                if: github.event.issue.title
                steps:
                  - run: echo
                    if: github.ref_protected
                  - run: echo
                    if: format('{0}', github.ref)
                  - run: echo
                    if: env.FLAG
        "#},
        "string-conditions",
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| finding.text.as_str())
            .collect::<Vec<_>>(),
        expected: ["github.event.issue.title", "env.FLAG"]
    );
}

#[test]
fn case_insensitive_conditions_reports_identity_compared_with_a_literal_from_the_go_fixture() {
    let findings = workflow_findings(
        include_str!(
            "../../../../tests/fixtures/go-codes/case-insensitive-conditions/case-insensitive-conditions.yml"
        ),
        "case-insensitive-conditions",
    );
    similar_asserts::assert_eq!(
        actual: found(&findings),
        expected: [(
            "case-insensitive-identity-comparison",
            "github.ref == 'refs/heads/main'",
            "the comparison ignores case, so case variants of this ref, identity, label or environment also match",
            Some("compare a value that differs in more than case"),
        )]
    );
}

#[test]
fn case_insensitive_conditions_covers_string_functions_and_skips_other_operands_and_manifests() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                if: startsWith(github.head_ref, 'release/')
                steps:
                  - run: echo
                    if: contains('dependabot[bot]', github.actor)
                  - run: echo
                    if: github.ref != github.base_ref
                  - run: echo
                    if: github.sha == 'abc'
                  - run: echo
                    if: github.ref < 'b'
                  - run: echo
                    env:
                      MAIN: ${{ github.ref == 'refs/heads/main' }}
        "#},
        "case-insensitive-conditions",
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| finding.text.as_str())
            .collect::<Vec<_>>(),
        expected: [
            "startsWith(github.head_ref, 'release/')",
            "contains('dependabot[bot]', github.actor)",
        ]
    );
    let manifest = manifest_findings(
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: echo
                  shell: bash
                  if: github.ref == 'refs/heads/main'
        "#},
        "case-insensitive-conditions",
    );
    similar_asserts::assert_eq!(actual: manifest, expected: []);
}

#[test]
fn mixed_type_comparisons_reports_a_string_compared_with_a_number_from_the_go_fixture() {
    let findings = workflow_findings(
        include_str!(
            "../../../../tests/fixtures/go-codes/mixed-type-comparisons/mixed-type-comparisons.yml"
        ),
        "mixed-type-comparisons",
    );
    similar_asserts::assert_eq!(
        actual: found(&findings),
        expected: [(
            "string-compared-with-number-or-boolean",
            "github.ref_name == 1",
            "the condition compares a string with a number or boolean, and Actions converts the string to a number",
            Some("compare with a string, or parse and validate the value with fromJSON()"),
        )]
    );
}

#[test]
fn mixed_type_comparisons_covers_both_sides_and_booleans_and_skips_other_operands() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                if: true != github.event.pull_request.title
                steps:
                  - run: echo
                    if: github.ref_name == '1'
                  - run: echo
                    if: github.ref_name > 1.5
                  - run: echo
                    env:
                      ONE: ${{ github.ref_name == 1 }}
        "#},
        "mixed-type-comparisons",
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| finding.text.as_str())
            .collect::<Vec<_>>(),
        expected: [
            "true != github.event.pull_request.title",
            "github.ref_name > 1.5",
        ]
    );
}

#[test]
fn mixed_type_matrix_filters_reports_a_filter_of_another_scalar_type_from_the_go_fixture() {
    let findings = workflow_findings(
        include_str!(
            "../../../../tests/fixtures/go-codes/mixed-type-matrix-filters/mixed-type-matrix-filters.yml"
        ),
        "mixed-type-matrix-filters",
    );
    similar_asserts::assert_eq!(
        actual: found(&findings),
        expected: [(
            "matrix-filter-compares-different-types",
            "'1'",
            "the matrix filter for \"version\" compares values of different scalar types with the loose equality of Actions",
            Some("give the vector and the filter values of one type"),
        )]
    );
}

#[test]
fn mixed_type_matrix_filters_follows_nested_values_and_expression_values() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                strategy:
                  matrix:
                    os: [ubuntu-latest]
                    config: [{ version: 1 }]
                    level: ['${{ inputs.level }}']
                    include:
                      - os: ubuntu-latest
                        config: { version: 'one' }
                      - level: true
                      - level: 'text'
                      - flag: true
                    exclude:
                      - config: { version: 1 }
                      - os: 1
                steps:
                  - run: echo
        "#},
        "mixed-type-matrix-filters",
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| finding.text.as_str())
            .collect::<Vec<_>>(),
        expected: ["{ version: 'one' }", "true", "1"]
    );
}
