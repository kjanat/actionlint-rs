use crate::common::{ProjectFixture, findings, texts};
use indoc::{formatdoc, indoc};

fn expression_findings(expression: &str, rule: &str) -> Vec<(String, String, Option<String>)> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        &formatdoc!(
            r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    strategy:
                      matrix:
                        os: [ubuntu-latest]
                        task: [a]
                    steps:
                      - run: echo ${{{{ {expression} }}}}
            "#
        ),
    );
    findings(&fixture.build(), rule)
        .into_iter()
        .map(|finding| (finding.text, finding.message, finding.help))
        .collect()
}

#[test]
fn swapped_starts_with_ends_with_arguments_follows_the_go_cases() {
    let rule = "swapped-startswith-endswith-arguments";
    similar_asserts::assert_eq!(
        actual: expression_findings(
            "case(startsWith('windows-', matrix.os) && startsWith(matrix.task, 'test:tinygo:wasip'), 10, 5)",
            rule
        ),
        expected: [(
            "startsWith('windows-', matrix.os)".to_owned(),
            "startsWith() tests whether the string literal \"windows-\" starts with the second argument".to_owned(),
            Some(
                "to test the second argument for the prefix \"windows-\", swap the arguments"
                    .to_owned()
            )
        )]
    );
    let ends_with = expression_findings("endsWith('-latest', matrix.os)", rule).remove(0);
    similar_asserts::assert_eq!(
        actual: ends_with.1,
        expected: "endsWith() tests whether the string literal \"-latest\" ends with the second argument"
    );
    similar_asserts::assert_eq!(
        actual: ends_with.2.as_deref(),
        expected: Some("to test the second argument for the suffix \"-latest\", swap the arguments")
    );
    let upper_case =
        expression_findings("STARTSWITH('refs/tags/', format('{0}', github.ref))", rule).remove(0);
    similar_asserts::assert_eq!(
        actual: upper_case.1,
        expected: "STARTSWITH() tests whether the string literal \"refs/tags/\" starts with the second argument"
    );
    similar_asserts::assert_eq!(
        actual: upper_case.2.as_deref(),
        expected: Some("to test the second argument for the prefix \"refs/tags/\", swap the arguments")
    );
    for quiet in [
        "case(startsWith(matrix.os, 'windows-') && startsWith(matrix.task, 'test:tinygo:wasip'), 10, 5)",
        "endsWith(matrix.os, '-latest')",
        "startsWith('hello, world', 'hello')",
        "startsWith('42foo', 42)",
        "endsWith('true', true)",
        "startsWith('x', null)",
        "contains('push pull_request', github.event_name)",
        "false && startsWith('windows-', matrix.os)",
        "1 == 2 && startsWith('windows-', matrix.os)",
        "contains('ab', 'a') || startsWith('windows-', matrix.os)",
    ] {
        similar_asserts::assert_eq!(actual: expression_findings(quiet, rule), expected: [], "{quiet}");
    }
    let evaluated_after_a_runtime_status = "success() || startsWith('windows-', matrix.os)";
    similar_asserts::assert_eq!(
        actual: expression_findings(evaluated_after_a_runtime_status, rule)
            .into_iter()
            .map(|(text, _, _)| text)
            .collect::<Vec<_>>(),
        expected: ["startsWith('windows-', matrix.os)"]
    );
}

#[test]
fn join_literal_follows_the_go_cases() {
    let rule = "join-literal";
    let cases: [(&str, &[&str]); 9] = [
        (
            "join('[github.server_url,github.repository]', '/')",
            &["'[github.server_url,github.repository]'"],
        ),
        ("join('ordinary text', '/')", &["'ordinary text'"]),
        ("join('')", &["''"]),
        ("JOIN('x', fromJSON('broken'))", &["'x'"]),
        ("false && join('unused', '/')", &[]),
        ("join(env.VALUE, '/')", &[]),
        ("join(fromJSON('[\"a\", \"b\"]'), '/')", &[]),
        ("join(true, '/')", &[]),
        ("join('a', '/', 'extra')", &[]),
    ];
    let actual: Vec<(&str, Vec<String>)> = cases
        .iter()
        .map(|(expression, _)| {
            (
                *expression,
                expression_findings(expression, rule)
                    .into_iter()
                    .map(|(text, _, _)| text)
                    .collect(),
            )
        })
        .collect();
    let expected: Vec<(&str, Vec<String>)> = cases
        .iter()
        .map(|(expression, texts)| {
            (
                *expression,
                texts.iter().map(|text| (*text).to_owned()).collect(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

#[test]
fn unsound_ternary_reports_an_always_falsy_middle_operand() {
    let rule = "unsound-ternary";
    for (expression, middle) in [
        (
            "github.ref == 'refs/heads/main' && '' || 'fallback'",
            Some("''"),
        ),
        ("matrix.os && false || true", Some("false")),
        ("matrix.os && 0 || 1", Some("0")),
        ("matrix.os && null || 'x'", Some("null")),
        ("matrix.os && !'text' || 'x'", Some("!'text'")),
        (
            "matrix.os && ('' && matrix.task) || 'x'",
            Some("('' && matrix.task)"),
        ),
        ("matrix.os && 1 == 2 || 'x'", Some("1 == 2")),
        (
            "matrix.os && contains('abc', 'd') || 'x'",
            Some("contains('abc', 'd')"),
        ),
        (
            "matrix.os && startsWith('abc', 'b') || 'x'",
            Some("startsWith('abc', 'b')"),
        ),
        (
            "matrix.os && format('{0}', '') || 'x'",
            Some("format('{0}', '')"),
        ),
        (
            "matrix.os && fromJSON('false') || 'x'",
            Some("fromJSON('false')"),
        ),
        (
            "matrix.os && fromJSON('[0]')[0] || 'x'",
            Some("fromJSON('[0]')[0]"),
        ),
        ("matrix.os && 1 == 1 || 'x'", None),
        ("matrix.os && fromJSON('{}') || 'x'", None),
        ("matrix.os && matrix.task == 'a' || 'x'", None),
        ("matrix.os && 'yes' || 'no'", None),
        ("matrix.os && matrix.task || 'no'", None),
        ("matrix.os || '' || 'no'", None),
    ] {
        let found: Vec<String> = expression_findings(expression, rule)
            .into_iter()
            .map(|(text, _, _)| text)
            .collect();
        similar_asserts::assert_eq!(
            actual: found,
            expected: middle.into_iter().collect::<Vec<_>>(),
            "{expression}"
        );
    }
    let falsy_middle = expression_findings("matrix.os && '' || 'x'", rule).remove(0);
    similar_asserts::assert_eq!(
        actual: falsy_middle.1,
        expected: "the middle operand of a && b || c is always falsy, so the expression always yields the fallback c"
    );
    similar_asserts::assert_eq!(
        actual: falsy_middle.2.as_deref(),
        expected: Some("use case(), or give b a truthy value")
    );
}

#[test]
fn expression_lints_report_every_expression_owner() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            run-name: ${{ github.ref && '' || 'x' }}
            jobs:
              test:
                if: startsWith('refs/', github.ref)
                runs-on: ubuntu-latest
                steps:
                  - run: echo ${{ join('a') }}
        "#},
    );
    fixture.manifest(
        "action.yml",
        indoc! {r#"
            name: n
            description: d
            inputs:
              x:
                description: x
                default: ${{ endsWith('-x', github.ref) }}
            runs:
              using: composite
              steps:
                - run: echo ${{ github.ref && false || true }}
                  shell: bash
        "#},
    );
    let project = fixture.build();
    let collect = |rule: &str| -> Vec<(String, String)> {
        texts(&findings(&project, rule))
            .into_iter()
            .map(|(document, _, text)| (document.to_owned(), text.to_owned()))
            .collect()
    };
    let pair = |document: &str, text: &str| (document.to_owned(), text.to_owned());
    similar_asserts::assert_eq!(
        actual: collect("unsound-ternary"),
        expected: [pair("workflow.yml", "''"), pair("action.yml", "false")]
    );
    similar_asserts::assert_eq!(
        actual: collect("swapped-startswith-endswith-arguments"),
        expected: [
            pair("workflow.yml", "startsWith('refs/', github.ref)"),
            pair("action.yml", "endsWith('-x', github.ref)"),
        ]
    );
    similar_asserts::assert_eq!(actual: collect("join-literal"), expected: [pair("workflow.yml", "'a'")]);
}

#[test]
fn object_rendered_as_text_reports_matrix_values_that_are_objects_in_some_combinations() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!("testdata/expression_lints/matrix-rows-rendered-as-text.yml"),
    );
    fixture.manifest(
        "action.yml",
        indoc! {r#"
            name: composite
            description: composite
            runs:
              using: composite
              steps:
                - run: echo ${{ matrix.foo }}
                  shell: bash
        "#},
    );
    let found = findings(&fixture.build(), "object-rendered-as-text");
    similar_asserts::assert_eq!(
        actual: texts(&found),
        expected: [
            (
                "workflow.yml",
                "object-or-array-in-text",
                "${{ matrix.foo }}"
            ),
            (
                "workflow.yml",
                "object-or-array-in-text",
                "${{ matrix.foo }}"
            ),
            (
                "workflow.yml",
                "object-or-array-in-text",
                "${{ matrix.bar[0] }}"
            ),
            (
                "workflow.yml",
                "object-or-array-in-text",
                "${{ matrix.mixed }}"
            ),
            (
                "workflow.yml",
                "object-or-array-in-text",
                "${{ (matrix['foo']) }}"
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: found[0].message,
        expected: "this ${{ }} yields an object in some matrix combinations, and the runner writes it into the text as the word \"Object\" for them"
    );
    similar_asserts::assert_eq!(
        actual: found[0].help.as_deref(),
        expected: Some("read a property of it, or pass it through toJSON()")
    );
    similar_asserts::assert_eq!(
        actual: found[3].message,
        expected: "this ${{ }} yields an array in some matrix combinations, and the runner writes it into the text as the word \"Array\" for them"
    );
    similar_asserts::assert_eq!(
        actual: found[3].help.as_deref(),
        expected: Some("read a property of it, or pass it through toJSON()")
    );
}

#[test]
fn expression_type_reports_results_that_the_value_definition_rejects() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!("testdata/expression_lints/expression-results-that-their-value-rejects.yml"),
    );
    let found: Vec<_> = findings(&fixture.build(), "expression-type")
        .into_iter()
        .filter(|finding| finding.code == "result-type")
        .collect();
    similar_asserts::assert_eq!(
        actual: found
            .iter()
            .map(|finding| (
                finding.code.as_str(),
                finding.text.as_str(),
                finding.message.as_str(),
                finding.help.as_deref()
            ))
            .collect::<Vec<_>>(),
        expected: [
            (
                "result-type",
                "${{ matrix.runner }}",
                "this ${{ }} yields an object with the property \"foo\" for runs-on, and GitHub fails the run at startup",
                Some("give runs-on an object with the keys \"group\" and \"labels\"")
            ),
            (
                "result-type",
                "${{ matrix.quoted }}",
                "this ${{ }} yields a value of type string for timeout-minutes, and GitHub fails the run at startup",
                Some("timeout-minutes needs a number")
            ),
            (
                "result-type",
                "${{ matrix.text_env }}",
                "this ${{ }} yields a value of type string for cancel-timeout-minutes, and GitHub fails the run at startup",
                Some("cancel-timeout-minutes needs a number")
            ),
            (
                "result-type",
                "${{ matrix.text_env }}",
                "this ${{ }} yields a value of type string for env, and the runner fails the job",
                Some("env needs a mapping")
            ),
            (
                "result-type",
                "${{ matrix.object_env }}",
                "this ${{ }} yields a value of type {FOO: string} for timeout-minutes, and the runner runs the step without a timeout",
                Some("timeout-minutes needs a number")
            ),
        ]
    );
}

fn step_field_result_types(
    field: &str,
    value: &str,
) -> Vec<(String, String, String, Option<String>)> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        &formatdoc!(
            r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v6
                        {field}: {value}
            "#
        ),
    );
    fixture.manifest(
        "action.yml",
        &formatdoc!(
            r#"
                name: audit
                description: audit
                runs:
                  using: composite
                  steps:
                    - uses: actions/checkout@v6
                      {field}: {value}
            "#
        ),
    );
    findings(&fixture.build(), "expression-type")
        .into_iter()
        .filter(|finding| finding.code == "result-type")
        .map(|finding| {
            (
                finding.document,
                finding.code,
                finding.message,
                finding.help,
            )
        })
        .collect()
}

#[test]
fn expression_type_checks_step_fields_with_non_string_definitions_like_go_action_metadata_known_expressions()
 {
    let reported = |code: &str, field: &str, needed: &str, found: &str, consequence: &str| {
        let message = format!(
            "this ${{{{ }}}} yields a value of type {found} for {field}, and {consequence}"
        );
        let help = Some(format!("{field} needs {needed}"));
        vec![
            (
                "workflow.yml".to_owned(),
                code.to_owned(),
                message.clone(),
                help.clone(),
            ),
            ("action.yml".to_owned(), code.to_owned(), message, help),
        ]
    };
    let rejected = |field: &str, needed: &str, found: &str| {
        reported(
            "result-type",
            field,
            needed,
            found,
            "the runner fails the step",
        )
    };
    let ignored = |field: &str, needed: &str, found: &str| {
        reported(
            "result-type",
            field,
            needed,
            found,
            "the runner reads false if the step fails",
        )
    };
    let cases = [
        ("env", "${{ 1 }}", rejected("env", "a mapping", "number")),
        ("env", "${{ true }}", rejected("env", "a mapping", "bool")),
        ("env", "${{ null }}", rejected("env", "a mapping", "null")),
        (
            "env",
            "${{ github.ref }}",
            rejected("env", "a mapping", "string"),
        ),
        ("env", "${{ github.event }}", vec![]),
        ("env", "${{ fromJSON('{}') }}", vec![]),
        (
            "with",
            "${{ fromJSON('[]') }}",
            rejected("with", "a mapping", "array<any>"),
        ),
        (
            "with",
            "${{ github.ref }}",
            rejected("with", "a mapping", "string"),
        ),
        ("with", "${{ steps.build.outputs }}", vec![]),
        ("with", "${{ fromJSON(github.ref) }}", vec![]),
        ("continue-on-error", "${{ true }}", vec![]),
        ("continue-on-error", "${{ fromJSON('false') }}", vec![]),
        (
            "continue-on-error",
            "${{ github.event }}",
            ignored("continue-on-error", "a boolean", "object"),
        ),
        (
            "continue-on-error",
            "${{ null }}",
            ignored("continue-on-error", "a boolean", "null"),
        ),
        (
            "continue-on-error",
            "${{ 1 }}",
            ignored("continue-on-error", "a boolean", "number"),
        ),
        (
            "continue-on-error",
            "${{ github.ref }}",
            ignored("continue-on-error", "a boolean", "string"),
        ),
        (
            "continue-on-error",
            "${{ startsWith(github.ref, 'refs/tags/') }}",
            vec![],
        ),
    ];
    for (field, value, expected) in cases {
        similar_asserts::assert_eq!(
            actual: step_field_result_types(field, value),
            expected: expected,
            "{field}: {value}"
        );
    }
}

#[test]
fn expression_type_checks_job_continue_on_error_as_boolean() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                continue-on-error: ${{ github.ref }}
                steps:
                  - run: echo
              flag:
                runs-on: ubuntu-latest
                continue-on-error: ${{ github.ref == 'refs/heads/main' }}
                steps:
                  - run: echo
        "#},
    );
    let found = findings(&fixture.build(), "expression-type")
        .into_iter()
        .filter(|finding| finding.code == "result-type")
        .map(|finding| (finding.code, finding.text, finding.message, finding.help))
        .collect::<Vec<_>>();
    similar_asserts::assert_eq!(
        actual: found,
        expected: [(
            "result-type".to_owned(),
            "${{ github.ref }}".to_owned(),
            "this ${{ }} yields a value of type string for continue-on-error, and GitHub fails the run at startup".to_owned(),
            Some("continue-on-error needs a boolean".to_owned())
        )]
    );
}
