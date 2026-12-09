use crate::common::{Finding, ProjectFixture, findings, texts, workflow_findings};
use indoc::{formatdoc, indoc};

fn workflow_with_run_step(expression: &str) -> String {
    formatdoc!(
        r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: |
                      echo ${{{{ {expression} }}}}
        "#
    )
}

fn composite_with_run_step(expression: &str) -> String {
    formatdoc!(
        r#"
            name: composite
            description: test
            runs:
              using: composite
              steps:
                - shell: bash
                  run: |
                    echo ${{{{ {expression} }}}}
        "#
    )
}

fn job_step_and_composite_step_findings(
    job_step_expression: &str,
    composite_step_expression: &str,
    rule: &str,
) -> Vec<Finding> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", &workflow_with_run_step(job_step_expression));
    fixture.manifest(
        "action.yml",
        &composite_with_run_step(composite_step_expression),
    );
    findings(&fixture.build(), rule)
}

#[test]
fn expression_syntax_reports_on_job_steps_and_composite_steps() {
    let found = job_step_and_composite_step_findings(
        "1 == == 2",
        "github.ref == 'a' 'b'",
        "expression-syntax",
    );
    assert_eq!(
        texts(&found),
        [
            ("workflow.yml", "invalid-syntax", "=="),
            ("action.yml", "invalid-syntax", "'b'"),
        ]
    );
    assert_eq!(found[0].message, "a value is missing here, found \"==\"");
}

#[test]
fn expression_reference_reports_on_job_steps_and_composite_steps() {
    let expression =
        "unknown_context.x || github.nope || nope() || vars.GITHUB_TOKEN || vars['bad-name']";
    let found =
        job_step_and_composite_step_findings(expression, expression, "expression-reference");
    let expected_per_document = [
        ("unknown-variable", "unknown_context"),
        ("unknown-property", "nope"),
        ("unknown-function", "nope"),
        ("invalid-variable-name", "GITHUB_TOKEN"),
        ("invalid-variable-name", "'bad-name'"),
    ];
    for document in ["action.yml", "workflow.yml"] {
        let mut actual: Vec<(&str, &str)> = texts(&found)
            .into_iter()
            .filter(|(name, _, _)| *name == document)
            .map(|(_, code, text)| (code, text))
            .collect();
        actual.sort_unstable();
        let mut expected = expected_per_document.to_vec();
        expected.sort_unstable();
        assert_eq!(actual, expected, "{document}");
    }
    let unknown_property = found
        .iter()
        .find(|finding| finding.code == "unknown-property")
        .unwrap();
    assert_eq!(unknown_property.message, "property \"nope\" does not exist");
    let help = unknown_property.help.as_deref().unwrap_or_default();
    assert!(help.starts_with("the properties are \"action\""), "{help}");
}

#[test]
fn context_availability_reports_on_job_steps_and_composite_steps() {
    let found = job_step_and_composite_step_findings(
        "jobs.build.result || success()",
        "vars.NAME || always()",
        "context-availability",
    );
    assert_eq!(
        texts(&found),
        [
            ("workflow.yml", "unavailable-context", "jobs"),
            ("workflow.yml", "unavailable-function", "success"),
            ("action.yml", "unavailable-context", "vars"),
            ("action.yml", "unavailable-function", "always"),
        ]
    );
    assert_eq!(
        found[2].message,
        "context \"vars\" is not available in runs.steps.run"
    );
    let help = found[2].help.as_deref().unwrap_or_default();
    assert!(
        help.starts_with("the available contexts are \"github\", \"inputs\""),
        "{help}"
    );
}

#[test]
fn expression_call_reports_on_job_steps_and_composite_steps() {
    let expression = "contains('a') || format('{1}', 'a') || format('{0}', 'a', 'b') || fromJSON('{') || fromJSON('{\"a\": 1, \"A\": 2}') || success || case(true, 1, false, 2) || format('{', 1) || format('{0:x}', 1) || fromJSON('[1,]')";
    let found = job_step_and_composite_step_findings(expression, expression, "expression-call");
    for document in ["action.yml", "workflow.yml"] {
        let actual: Vec<(&str, &str)> = texts(&found)
            .into_iter()
            .filter(|(name, _, _)| *name == document)
            .map(|(_, code, text)| (code, text))
            .collect();
        assert_eq!(
            actual,
            [
                ("argument-count", "contains"),
                ("format-placeholder", "format"),
                ("unused-format-argument", "'b'"),
                ("invalid-json", "'{'"),
                ("json-member-collision", "'{\"a\": 1, \"A\": 2}'"),
                ("missing-call", "success"),
                ("argument-count", "case"),
                ("format-placeholder", "format"),
                ("format-placeholder", "format"),
                ("permissive-json", "'[1,]'"),
            ],
            "{document}"
        );
    }
    let messages: Vec<(&str, Option<&str>)> = found
        .iter()
        .filter(|finding| finding.document == "workflow.yml")
        .map(|finding| (finding.message.as_str(), finding.help.as_deref()))
        .collect();
    assert_eq!(
        messages,
        [
            ("contains() takes 2 arguments but 1 argument is given", None),
            (
                "format string \"{1}\" uses placeholder {1} but only 1 argument follows it",
                None
            ),
            (
                "format string \"{0}\" has no placeholder {1}, so this argument is never used",
                None
            ),
            (
                "fromJSON() fails on this string because an object member name is missing at byte 1",
                None
            ),
            (
                "fromJSON() object members \"a\" and \"A\" have the same name without case, so expressions read only one of them",
                None
            ),
            (
                "\"success\" names the function success, which needs parentheses to be called",
                None
            ),
            (
                "case() takes predicate and value pairs followed by a default, so its argument count is odd, but 4 arguments are given",
                None
            ),
            (
                "format string \"{\" has a brace that is neither a placeholder like {0} nor escaped as {{ or }}",
                None
            ),
            (
                "format string \"{0:x}\" uses format specifier \"x\", which the runner rejects",
                None
            ),
            (
                "the runner reads this fromJSON() argument with its lenient JSON reader, and a strict JSON parser rejects it",
                None
            ),
        ]
    );
}

#[test]
fn expression_type_reports_on_job_steps_and_composite_steps() {
    let expression = "startsWith(github.event, 'x') || github.ref.foo || case(1, 'a', 'b') || github.ref[0] || github[github.event] || github.ref.* || fromJSON('[1, 2]').*.size";
    let found = job_step_and_composite_step_findings(expression, expression, "expression-type");
    for document in ["action.yml", "workflow.yml"] {
        let actual: Vec<(&str, &str)> = texts(&found)
            .into_iter()
            .filter(|(name, _, _)| *name == document)
            .map(|(_, code, text)| (code, text))
            .collect();
        assert_eq!(
            actual,
            [
                ("argument-content-unused", "github.event"),
                ("operand-type", "foo"),
                ("argument-type", "1"),
                ("operand-type", "github.ref[0]"),
                ("operand-type", "github.event"),
                ("operand-type", "github.ref.*"),
                ("operand-type", "size"),
            ],
            "{document}"
        );
    }
    assert_eq!(
        found[0].message,
        "argument 1 of startsWith() has type object, which the runner accepts, and the result does not depend on its content"
    );
    assert_eq!(
        found[0].help.as_deref(),
        Some("pass a string, number, boolean or null as argument 1")
    );
    let found = job_step_and_composite_step_findings(
        "fromJSON(github.event) || join(github.event) || contains(github.event, 'x') || endsWith('x', github.event) || format(github.event)",
        "hashFiles(github.event)",
        "expression-type",
    );
    assert_eq!(
        texts(&found)
            .into_iter()
            .map(|(document, code, _)| (document, code))
            .collect::<Vec<_>>(),
        [
            ("workflow.yml", "argument-type"),
            ("workflow.yml", "argument-content-unused"),
            ("workflow.yml", "argument-content-unused"),
            ("workflow.yml", "argument-content-unused"),
            ("workflow.yml", "argument-content-unused"),
            ("action.yml", "argument-type"),
        ]
    );
}

#[test]
fn if_cond_reports_on_job_steps_and_composite_steps() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
                    if: ${{ github.ref }} == 'x'
                  - run: echo
                    if: ${{ false }}
        "#},
    );
    fixture.manifest(
        "action.yml",
        indoc! {r#"
            name: composite
            description: test
            runs:
              using: composite
              steps:
                - run: echo
                  shell: bash
                  if: true && 1
                - run: echo
                  shell: bash
                  if: ${{ 'text' }}
        "#},
    );
    let found = findings(&fixture.build(), "if-cond");
    assert_eq!(
        texts(&found),
        [
            (
                "workflow.yml",
                "text-around-expression",
                "${{ github.ref }} == 'x'"
            ),
            ("workflow.yml", "constant-false-condition", "${{ false }}"),
            ("action.yml", "constant-true-condition", "true && 1"),
            ("action.yml", "constant-true-condition", "${{ 'text' }}"),
        ]
    );
    assert_eq!(found[2].message, "the condition is always true");
    assert_eq!(found[2].help.as_deref(), Some("remove it"));
    assert_eq!(
        found[1].message,
        "the condition is always false, so what it guards never runs"
    );
}

#[test]
fn spans_point_into_literal_block_scalars() {
    let found = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: |
                      echo first
                      echo ${{ unknown_context }} and ${{ github.nope }}
        "#},
        "expression-reference",
    );
    assert_eq!(
        texts(&found),
        [
            ("workflow.yml", "unknown-variable", "unknown_context"),
            ("workflow.yml", "unknown-property", "nope"),
        ]
    );
}

#[test]
fn spans_point_into_double_quoted_scalars_with_escapes() {
    let found = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - name: "\t\u00e9 ${{ unknown\u005fcontext }} ${{ github.n\x6fpe }}"
                    run: echo
        "#},
        "expression-reference",
    );
    assert_eq!(
        texts(&found),
        [
            ("workflow.yml", "unknown-variable", "unknown\\u005fcontext"),
            ("workflow.yml", "unknown-property", "n\\x6fpe"),
        ]
    );
}

#[test]
fn context_typing_follows_needs_steps_matrix_and_inputs() {
    let found = workflow_findings(
        indoc! {r#"
            on:
              workflow_dispatch:
                inputs:
                  level:
                    type: number
            jobs:
              first:
                runs-on: ubuntu-latest
                outputs:
                  version: ${{ steps.read.outputs.version }}
                steps:
                  - id: read
                    run: echo
              second:
                needs: first
                runs-on: ${{ matrix.os }}
                strategy:
                  matrix:
                    os: [ubuntu-latest]
                    include:
                      - extra: 1
                steps:
                  - run: echo ${{ needs.first.outputs.version }} ${{ needs.first.outputs.missing }} ${{ needs.other.result }}
                  - run: echo ${{ steps.later.outputs.x }} ${{ matrix.extra }} ${{ matrix.missing }} ${{ inputs.level }} ${{ inputs.missing }}
                  - id: later
                    run: echo
        "#},
        "expression-reference",
    );
    assert_eq!(
        texts(&found),
        [
            ("workflow.yml", "unknown-property", "missing"),
            ("workflow.yml", "unknown-property", "other"),
            ("workflow.yml", "unknown-property", "later"),
            ("workflow.yml", "unknown-property", "missing"),
            ("workflow.yml", "unknown-property", "missing"),
        ]
    );
}

#[test]
fn composite_steps_read_declared_inputs_and_outputs_of_preceding_composite_steps() {
    let mut fixture = ProjectFixture::new();
    let workflow = fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - id: local
                    uses: ./inner
                  - run: echo ${{ steps.local.outputs.declared }} ${{ steps.local.outputs.undeclared }}
        "#},
    );
    let caller = fixture.caller_steps(workflow, "./inner")[0];
    let inner = fixture.manifest_called_by(
        "inner/action.yml",
        indoc! {r#"
            name: inner
            description: test
            inputs:
              Token:
                description: t
            outputs:
              declared:
                description: d
                value: ${{ steps.make.outputs.value }}
            runs:
              using: composite
              steps:
                - id: make
                  run: echo ${{ inputs.token }} ${{ inputs.other }}
                  shell: bash
        "#},
        caller,
    );
    fixture.resolve_all_to_manifest("./inner", inner, "inner");
    let found = findings(&fixture.build(), "expression-reference");
    assert_eq!(
        texts(&found),
        [
            ("workflow.yml", "unknown-property", "undeclared"),
            ("inner/action.yml", "unknown-property", "other"),
        ]
    );
}

#[test]
fn collection_comparison_reports_the_go_fixture_and_both_owners() {
    let found = workflow_findings(
        include_str!("testdata/collection_comparison/err-collection_identity.yaml"),
        "collection-comparison",
    );
    assert_eq!(
        texts(&found),
        [(
            "workflow.yml",
            "collection-identity-comparison",
            "matrix.a == matrix.b"
        )]
    );
    let expression = "fromJSON('[1]') != fromJSON('[1]') || github.event == github.event || github.event == fromJSON('[]') || false && fromJSON('{}') == fromJSON('{}') || github['event'] == github.event || (github.event) == github.event";
    let found =
        job_step_and_composite_step_findings(expression, expression, "collection-comparison");
    assert_eq!(
        texts(&found)
            .into_iter()
            .map(|(document, _, text)| (document, text))
            .collect::<Vec<_>>(),
        [
            ("workflow.yml", "fromJSON('[1]') != fromJSON('[1]')"),
            ("action.yml", "fromJSON('[1]') != fromJSON('[1]')"),
        ]
    );
}

#[test]
fn expression_reference_warns_about_event_properties_absent_from_the_documented_payloads() {
    let found = workflow_findings(
        indoc! {r#"
            on:
              push:
              issues:
                types: [opened]
            run-name: ${{ github.event.workflow_nope }}
            jobs:
              build:
                if: github.event.job_nope
                runs-on: ubuntu-latest
                steps:
                  - run: echo ${{ github.event.issue.nope }} ${{ github.event.head_commit.id }} ${{ github.event['also_nope'] }}
        "#},
        "expression-reference",
    );
    assert_eq!(
        texts(&found),
        [
            (
                "workflow.yml",
                "undocumented-event-property",
                "workflow_nope"
            ),
            ("workflow.yml", "undocumented-event-property", "job_nope"),
            ("workflow.yml", "undocumented-event-property", "nope"),
            ("workflow.yml", "undocumented-event-property", "'also_nope'"),
        ]
    );
    assert_eq!(
        found[2].message,
        "property \"nope\" is absent from the webhook payload documentation of \"issues\", \"push\""
    );
    assert_eq!(
        actionlint_builtin_rules::UNDOCUMENTED_EVENT_PROPERTY.default_severity,
        actionlint_diagnostic::Severity::Warning
    );
}

fn reasons_for_incompleteness(text: &str) -> Vec<String> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", text);
    let report = actionlint_analysis_engine::analyze(
        &fixture.build(),
        &actionlint_builtin_rules::builtin_rule_set().unwrap(),
    );
    report.completeness.reasons_for_incompleteness().to_vec()
}

#[test]
fn event_properties_under_an_event_outside_the_payload_catalogue_are_noted_once_per_event() {
    let text = indoc! {r#"
        on:
          push:
          schedule:
            - cron: '0 0 * * *'
          image_version:
            names: [base]
        jobs:
          build:
            if: github.event.schedule
            runs-on: ubuntu-latest
            steps:
              - run: echo ${{ github.event.nope }} ${{ github.event['also_nope'] }} ${{ github.sha }}
    "#};
    assert_eq!(workflow_findings(text, "expression-reference"), []);
    assert_eq!(
        reasons_for_incompleteness(text),
        [
            "rule expression-reference cannot check github.event properties under event \"schedule\", whose payload the webhook payload catalogue lacks in workflow.yml",
            "rule expression-reference cannot check github.event properties under event \"image_version\", whose payload the webhook payload catalogue lacks in workflow.yml",
        ]
    );
}

#[test]
fn event_properties_without_a_catalogue_gap_leave_no_note() {
    for text in [
        indoc! {r#"
            on: workflow_call
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ${{ github.event.anything }}
        "#},
        indoc! {r#"
            on:
              schedule:
                - cron: '0 0 * * *'
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ${{ github.sha }}
        "#},
        indoc! {r#"
            on:
              issues:
                types: [bogus]
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ${{ github.event.issue.title }}
        "#},
    ] {
        assert_eq!(
            reasons_for_incompleteness(text),
            [] as [String; 0],
            "{text}"
        );
    }
}

#[test]
fn an_event_without_a_payload_of_its_own_takes_every_activity_payload() {
    let found = workflow_findings(
        indoc! {r#"
            on: project_column
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ${{ github.event.project_column.name }} ${{ github.event.nope }}
        "#},
        "expression-reference",
    );
    assert_eq!(
        texts(&found),
        [("workflow.yml", "undocumented-event-property", "nope")]
    );
}
