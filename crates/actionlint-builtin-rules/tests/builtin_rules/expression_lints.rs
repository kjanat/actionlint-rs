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
    assert_eq!(
        expression_findings(
            "case(startsWith('windows-', matrix.os) && startsWith(matrix.task, 'test:tinygo:wasip'), 10, 5)",
            rule
        ),
        [(
            "startsWith('windows-', matrix.os)".to_owned(),
            "startsWith() tests whether the string literal \"windows-\" starts with the second argument".to_owned(),
            Some(
                "to test the second argument for the prefix \"windows-\", swap the arguments"
                    .to_owned()
            )
        )]
    );
    let ends_with = expression_findings("endsWith('-latest', matrix.os)", rule).remove(0);
    assert_eq!(
        ends_with.1,
        "endsWith() tests whether the string literal \"-latest\" ends with the second argument"
    );
    assert_eq!(
        ends_with.2.as_deref(),
        Some("to test the second argument for the suffix \"-latest\", swap the arguments")
    );
    let upper_case =
        expression_findings("STARTSWITH('refs/tags/', format('{0}', github.ref))", rule).remove(0);
    assert_eq!(
        upper_case.1,
        "STARTSWITH() tests whether the string literal \"refs/tags/\" starts with the second argument"
    );
    assert_eq!(
        upper_case.2.as_deref(),
        Some("to test the second argument for the prefix \"refs/tags/\", swap the arguments")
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
    ] {
        assert_eq!(expression_findings(quiet, rule), [], "{quiet}");
    }
}

#[test]
fn join_literal_follows_the_go_cases() {
    let rule = "join-literal";
    for (expression, count) in [
        ("join('[github.server_url,github.repository]', '/')", 1),
        ("join('ordinary text', '/')", 1),
        ("join('')", 1),
        ("JOIN('x', fromJSON('broken'))", 1),
        ("false && join('unused', '/')", 0),
        ("join(env.VALUE, '/')", 0),
        ("join(fromJSON('[\"a\", \"b\"]'), '/')", 0),
        ("join(true, '/')", 0),
        ("join('a', '/', 'extra')", 0),
    ] {
        assert_eq!(
            expression_findings(expression, rule).len(),
            count,
            "{expression}"
        );
    }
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
        ("matrix.os && 'yes' || 'no'", None),
        ("matrix.os && matrix.task || 'no'", None),
        ("matrix.os || '' || 'no'", None),
    ] {
        let found: Vec<String> = expression_findings(expression, rule)
            .into_iter()
            .map(|(text, _, _)| text)
            .collect();
        assert_eq!(
            found,
            middle.into_iter().collect::<Vec<_>>(),
            "{expression}"
        );
    }
    let falsy_middle = expression_findings("matrix.os && '' || 'x'", rule).remove(0);
    assert_eq!(
        falsy_middle.1,
        "the middle operand of a && b || c is always falsy, so the expression always yields the fallback c"
    );
    assert_eq!(
        falsy_middle.2.as_deref(),
        Some("use case(), or give b a truthy value")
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
    assert_eq!(
        collect("unsound-ternary"),
        [pair("workflow.yml", "''"), pair("action.yml", "false")]
    );
    assert_eq!(
        collect("swapped-startswith-endswith-arguments"),
        [
            pair("workflow.yml", "startsWith('refs/', github.ref)"),
            pair("action.yml", "endsWith('-x', github.ref)"),
        ]
    );
    assert_eq!(collect("join-literal"), [pair("workflow.yml", "'a'")]);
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
    assert_eq!(
        texts(&found),
        [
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
    assert_eq!(
        found[0].message,
        "this ${{ }} yields an object in some matrix combinations, and the runner writes it into the text as the word \"Object\" for them"
    );
    assert_eq!(
        found[0].help.as_deref(),
        Some("read a property of it, or pass it through toJSON()")
    );
    assert_eq!(
        found[3].message,
        "this ${{ }} yields an array in some matrix combinations, and the runner writes it into the text as the word \"Array\" for them"
    );
    assert_eq!(
        found[3].help.as_deref(),
        Some("read a property of it, or pass it through toJSON()")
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
    assert_eq!(
        found
            .iter()
            .map(|finding| (
                finding.text.as_str(),
                finding.message.as_str(),
                finding.help.as_deref()
            ))
            .collect::<Vec<_>>(),
        [
            (
                "${{ matrix.runner }}",
                "this ${{ }} yields an object with the property \"foo\", which the runner rejects when it evaluates runs-on",
                Some("give runs-on an object with the keys \"group\" and \"labels\"")
            ),
            (
                "${{ matrix.quoted }}",
                "this ${{ }} yields a value of type string, which the runner rejects when it evaluates timeout-minutes",
                Some("timeout-minutes needs a number")
            ),
            (
                "${{ matrix.text_env }}",
                "this ${{ }} yields a value of type string, which the runner rejects when it evaluates cancel-timeout-minutes",
                Some("cancel-timeout-minutes needs a number")
            ),
            (
                "${{ matrix.text_env }}",
                "this ${{ }} yields a value of type string, which the runner rejects when it evaluates env",
                Some("env needs a mapping")
            ),
            (
                "${{ matrix.object_env }}",
                "this ${{ }} yields a value of type {FOO: string}, which the runner rejects when it evaluates timeout-minutes",
                Some("timeout-minutes needs a number")
            ),
        ]
    );
}

fn step_field_result_types(field: &str, value: &str) -> Vec<(String, String, Option<String>)> {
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
        .map(|finding| (finding.document, finding.message, finding.help))
        .collect()
}

#[test]
fn expression_type_checks_step_fields_with_non_string_definitions_like_go_action_metadata_known_expressions()
 {
    let rejected = |field: &str, needed: &str, found: &str| {
        let message = format!(
            "this ${{{{ }}}} yields a value of type {found}, which the runner rejects when it evaluates {field}"
        );
        let help = Some(format!("{field} needs {needed}"));
        vec![
            ("workflow.yml".to_owned(), message.clone(), help.clone()),
            ("action.yml".to_owned(), message, help),
        ]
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
            rejected("continue-on-error", "a boolean", "object"),
        ),
        (
            "continue-on-error",
            "${{ null }}",
            rejected("continue-on-error", "a boolean", "null"),
        ),
        (
            "continue-on-error",
            "${{ 1 }}",
            rejected("continue-on-error", "a boolean", "number"),
        ),
        (
            "continue-on-error",
            "${{ github.ref }}",
            rejected("continue-on-error", "a boolean", "string"),
        ),
        (
            "continue-on-error",
            "${{ startsWith(github.ref, 'refs/tags/') }}",
            vec![],
        ),
    ];
    for (field, value, expected) in cases {
        assert_eq!(
            step_field_result_types(field, value),
            expected,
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
        .map(|finding| (finding.text, finding.message, finding.help))
        .collect::<Vec<_>>();
    assert_eq!(
        found,
        [(
            "${{ github.ref }}".to_owned(),
            "this ${{ }} yields a value of type string, which the runner rejects when it evaluates continue-on-error".to_owned(),
            Some("continue-on-error needs a boolean".to_owned())
        )]
    );
}
