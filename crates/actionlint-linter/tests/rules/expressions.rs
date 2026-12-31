use crate::common::Finding;
use crate::common::ProjectFixture;
use crate::common::applied_fix;
use crate::common::applied_workflow_fixes;
use crate::common::findings;
use crate::common::texts;
use crate::common::workflow_findings;
use actionlint_diagnostics::FixApplicability;
use indoc::formatdoc;
use indoc::indoc;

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
    similar_asserts::assert_eq!(
        actual: texts(&found),
        expected: [
            ("workflow.yml", "invalid-syntax", "=="),
            ("action.yml", "invalid-syntax", "'b'"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: found[0].message,
        expected: "a value is missing before \"==\""
    );
}

/// GitHub run 49587819243 rejected `${{ 1 == }}` at load: "Unexpected end of expression: '=='.
/// Located at position 3 within expression: 1 ==".
#[test]
fn expression_syntax_reports_an_early_end_at_the_last_token() {
    let found = job_step_and_composite_step_findings("1 ==", "a.b.", "expression-syntax");
    similar_asserts::assert_eq!(
        actual: texts(&found),
        expected: [
            ("workflow.yml", "invalid-syntax", "=="),
            ("action.yml", "invalid-syntax", "."),
        ]
    );
    similar_asserts::assert_eq!(
        actual: found.iter().map(|finding| finding.message.as_str()).collect::<Vec<_>>(),
        expected: [
            "a value is missing before the end of the expression",
            "a name is missing after \".\"",
        ]
    );
}

/// GitHub run 49587776384 rejected `${{ 1e999 }}` at load: "Unexpected symbol: '1e999'. Located at
/// position 1 within expression: 1e999".
#[test]
fn expression_syntax_reports_a_number_beyond_the_double_range() {
    let found = job_step_and_composite_step_findings("1e999", "1 == 1e999", "expression-syntax");
    similar_asserts::assert_eq!(
        actual: texts(&found),
        expected: [
            ("workflow.yml", "invalid-syntax", "1e999"),
            ("action.yml", "invalid-syntax", "1e999"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: found.iter().map(|finding| finding.message.as_str()).collect::<Vec<_>>(),
        expected: [
            "\"1e999\" is larger than any number an expression can hold",
            "\"1e999\" is larger than any number an expression can hold",
        ]
    );
}

#[test]
fn expression_syntax_reports_an_incomplete_operator_and_an_illegal_name_at_the_runner_token() {
    let found =
        job_step_and_composite_step_findings("github.sha & 1", "github.sha$x", "expression-syntax");
    similar_asserts::assert_eq!(
        actual: texts(&found),
        expected: [
            ("workflow.yml", "invalid-syntax", "&"),
            ("action.yml", "invalid-syntax", "sha$x"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: found.iter().map(|finding| finding.message.as_str()).collect::<Vec<_>>(),
        expected: [
            "\"&\" should be \"&&\"",
            "\"sha$x\" can't have \"$\" in it, a name is only letters, digits, \"_\" and \"-\"",
        ]
    );
}

#[test]
fn expression_syntax_quotes_a_short_expression_and_names_the_character_of_a_long_one() {
    let long = format!("github.sha::8 || '{}'", "x".repeat(60));
    let found = job_step_and_composite_step_findings("github.sha::8", &long, "expression-syntax");
    similar_asserts::assert_eq!(
        actual: found
            .iter()
            .map(|finding| (finding.message.as_str(), finding.help.as_deref()))
            .collect::<Vec<_>>(),
        expected: [
            (
                "\"sha::8\" can't have \":\" in it, a name is only letters, digits, \"_\" and \"-\"",
                None
            ),
            (
                "\"sha::8\" can't have \":\" in it, a name is only letters, digits, \"_\" and \"-\"",
                None
            ),
        ]
    );
}

#[test]
fn a_message_names_an_invisible_character_and_leaves_out_a_text_over_several_lines() {
    let invisible = job_step_and_composite_step_findings(
        "github.sha\u{200B}",
        "github.sha\u{200B}",
        "expression-syntax",
    );
    similar_asserts::assert_eq!(
        actual: invisible[0].message,
        expected: "this expression can't have U+200B in it, a name is only letters, digits, \"_\" and \"-\""
    );
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: |
                      echo ${{ (github.ref
                        ).foo }}
        "#},
    );
    similar_asserts::assert_eq!(
        actual: findings(&fixture.build(), "expression-type")
            .iter()
            .map(|finding| finding.message.as_str())
            .collect::<Vec<_>>(),
        expected: ["this value is text, so \".foo\" is always empty"]
    );
}

#[test]
fn a_job_that_would_close_a_needs_cycle_is_no_advice_for_needs() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ${{ needs.build.result }} ${{ needs.deploy.result }}
              test:
                needs: build
                runs-on: ubuntu-latest
                steps:
                  - run: echo
              deploy:
                needs: test
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    similar_asserts::assert_eq!(
        actual: findings(&fixture.build(), "expression-reference")
            .iter()
            .map(|finding| finding.message.as_str())
            .collect::<Vec<_>>(),
        expected: [
            "needs.build is always empty because job \"build\" can't need itself",
            "needs.deploy is always empty because job \"deploy\" waits for job \"build\"",
        ]
    );
}

#[test]
fn expression_syntax_asks_for_single_quotes_where_a_string_stands_in_double_quotes() {
    let found = job_step_and_composite_step_findings(
        r#"github.ref == "x""#,
        r#"github.ref == \"x\""#,
        "expression-syntax",
    );
    similar_asserts::assert_eq!(
        actual: found
            .iter()
            .map(|finding| (finding.message.as_str(), finding.help.as_deref()))
            .collect::<Vec<_>>(),
        expected: [
            (
                r#"strings inside ${{ }} need single quotes, this one has double quotes"#,
                None
            ),
            (
                r#"${{ }} can't contain "\""#,
                None
            ),
        ]
    );
}

#[test]
fn a_step_read_before_it_finishes_and_an_unknown_step_id_are_told_apart() {
    let text = workflow_with_run_step("steps.later.outputs.x || steps.nope.outputs.x");
    let text = format!("{text}      - {{id: later, run: make}}\n");
    let found = workflow_findings(&text, "expression-reference");
    similar_asserts::assert_eq!(
        actual: found
            .iter()
            .map(|finding| finding.message.as_str())
            .collect::<Vec<_>>(),
        expected: [
            "steps.later is empty until the step with id: later finishes",
            r#"Job "build" has no step with id: nope"#,
        ],
        "{text}"
    );
}

#[test]
fn a_job_read_through_needs_and_missing_from_needs_is_named_with_the_fix() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              Lint:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
              report:
                needs: test
                runs-on: ubuntu-latest
                steps:
                  - run: echo ${{ needs.lint.result }} ${{ needs.deploy.result }}
                  - run: echo ${{ (needs).lint.result }}
        "#},
    );
    let found = findings(&fixture.build(), "expression-reference");
    similar_asserts::assert_eq!(
        actual: found
            .iter()
            .map(|finding| (finding.message.as_str(), finding.help.as_deref()))
            .collect::<Vec<_>>(),
        expected: [
            (
                "Add \"Lint\" to the needs of job \"report\". Without it, needs.lint is always empty",
                None
            ),
            (
                "The workflow has no job \"deploy\"",
                Some("Job \"report\" needs \"test\"")
            ),
            (
                "Add \"Lint\" to the needs of job \"report\". Without it, needs.lint is always empty",
                None
            ),
        ]
    );
}

#[test]
fn a_name_in_needs_that_no_job_has_is_never_suggested() {
    let text = indoc! {"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo
          report:
            needs: [build, deplo]
            runs-on: ubuntu-latest
            steps:
              - run: echo ${{ needs.buid.result }} ${{ needs.deplyo.result }}
    "};
    let found = workflow_findings(text, "expression-reference");
    similar_asserts::assert_eq!(
        actual: found
            .iter()
            .map(|finding| (finding.message.as_str(), finding.help.as_deref()))
            .collect::<Vec<_>>(),
        expected: [
            ("\"buid\" should be \"build\"", None),
            (
                "The workflow has no job \"deplyo\"",
                Some("Job \"report\" needs \"build\"")
            ),
        ]
    );
    let fixes = applied_workflow_fixes(text, "expression-reference");
    similar_asserts::assert_eq!(
        actual: fixes
            .iter()
            .map(|fix| fix.fixed_text.as_str())
            .collect::<Vec<_>>(),
        expected: [text.replace("needs.buid", "needs.build").as_str()]
    );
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
        similar_asserts::assert_eq!(actual: actual, expected: expected, "{document}");
    }
    let unknown_property = found
        .iter()
        .find(|finding| finding.code == "unknown-property")
        .unwrap();
    similar_asserts::assert_eq!(
        actual: (unknown_property.message.as_str(), unknown_property.help.as_deref()),
        expected: (
            "\"github\" has no property \"nope\"",
            Some(
                "the properties are \"action\", \"action_path\", \"action_ref\", \"action_repository\", \"action_status\", \"actor\", \"actor_id\", \"api_url\", \"artifacts\", \"artifacts_list\", \"artifact_cache_size_limit\", \"base_ref\", \"env\", \"event\", \"event_name\", \"event_path\", \"graphql_url\", \"head_ref\", \"job\", \"output\", \"path\", \"ref\", \"ref_name\", \"ref_protected\", \"ref_type\", \"repository\", \"repositoryUrl\", \"repository_id\", \"repository_owner\", \"repository_owner_id\", \"repository_visibility\", \"retention_days\", \"run_attempt\", \"run_id\", \"run_number\", \"secret_source\", \"server_url\", \"sha\", \"state\", \"step_summary\", \"token\", \"triggering_actor\", \"workflow\", \"workflow_ref\", \"workflow_sha\", \"workspace\"",
            ),
        ),
    );
}

#[test]
fn context_availability_reports_on_job_steps_and_composite_steps() {
    let found = job_step_and_composite_step_findings(
        "jobs.build.result || success()",
        "vars.NAME || always()",
        "context-availability",
    );
    similar_asserts::assert_eq!(
        actual: texts(&found),
        expected: vec![
            ("workflow.yml", "unavailable-context", "jobs"),
            ("workflow.yml", "unavailable-function", "success"),
            ("action.yml", "unavailable-context", "vars"),
            ("action.yml", "unavailable-function", "always"),
        ],
    );
    similar_asserts::assert_eq!(
        actual: (found[2].message.as_str(), found[2].help.as_deref()),
        expected: (
            "runs.steps.run can't use \"vars\"",
            Some("runs.steps.run can use \"github\", \"inputs\", \"strategy\", \"matrix\", \"steps\", \"job\", \"runner\", \"env\""),
        ),
    );
}

#[test]
fn expression_call_reports_on_job_steps_and_composite_steps() {
    let expression = "contains('a') && format('{1}', 'a') && format('{0}', 'a', 'b') && fromJSON('{') && fromJSON('{\"a\": 1, \"A\": 2}') && success && case(true, 1, false, 2) && format('{', 1) && format('{0:x}', 1) && fromJSON('[1,]')";
    let found = job_step_and_composite_step_findings(expression, expression, "expression-call");
    for document in ["action.yml", "workflow.yml"] {
        let actual: Vec<(&str, &str)> = texts(&found)
            .into_iter()
            .filter(|(name, _, _)| *name == document)
            .map(|(_, code, text)| (code, text))
            .collect();
        similar_asserts::assert_eq!(
            actual: actual,
            expected: [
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
    similar_asserts::assert_eq!(
        actual: messages,
        expected: [
            ("contains() takes 2 arguments, this has 1", None),
            (
                "\"{1}\" uses {1}, but format() gets only 1 value",
                None
            ),
            (
                "\"{0}\" has no {1}, so this value is never used",
                None
            ),
            (
                "invalid JSON, an object member name is missing at byte 1",
                None
            ),
            (
                "\"a\" and \"A\" are the same name to GitHub, you can only read one of them",
                None
            ),
            (
                "function success needs parentheses",
                None
            ),
            (
                "case() needs an odd number of arguments, this has 4",
                None
            ),
            (
                "\"{\" has a loose brace, write {{ or }} to keep one in the text",
                None
            ),
            (
                "format() can't use \"x\" in \"{0:x}\"",
                None
            ),
            (
                "fromJSON() reads this, other JSON parsers won't",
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
        similar_asserts::assert_eq!(
            actual: actual,
            expected: [
                ("argument-content-unused", "github.event"),
                ("operand-type", "foo"),
                ("argument-type", "1"),
                ("operand-type", "github.ref.*"),
                ("operand-type", "size"),
            ],
            "{document}"
        );
    }
    similar_asserts::assert_eq!(
        actual: found[0].message,
        expected: "startsWith() can't read argument 1, it is an object"
    );
    similar_asserts::assert_eq!(
        actual: found[0].help.as_deref(),
        expected: Some("it needs a string, number, boolean or null")
    );
    similar_asserts::assert_eq!(
        actual: found[1].message,
        expected: "\"github.ref\" is text, so \".foo\" is always empty"
    );
    let found = job_step_and_composite_step_findings(
        "fromJSON(github.event) || join(github.event) || contains(github.event, 'x') || endsWith('x', github.event) || format(github.event)",
        "hashFiles(github.event)",
        "expression-type",
    );
    similar_asserts::assert_eq!(
        actual: texts(&found)
            .into_iter()
            .map(|(document, code, _)| (document, code))
            .collect::<Vec<_>>(),
        expected: [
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
        "#},
    );
    let found = findings(&fixture.build(), "if-cond");
    similar_asserts::assert_eq!(
        actual: texts(&found),
        expected: [
            (
                "workflow.yml",
                "text-around-expression",
                "${{ github.ref }} == 'x'"
            ),
            ("workflow.yml", "constant-false-condition", "${{ false }}"),
            ("action.yml", "constant-true-condition", "true && 1"),
        ]
    );
    similar_asserts::assert_eq!(actual: found[2].message, expected: "\"true && 1\" is always true");
    similar_asserts::assert_eq!(actual: found[2].help.as_deref(), expected: None);
    similar_asserts::assert_eq!(
        actual: found[1].message,
        expected: "\"false\" is always false, so this never runs"
    );
}

/// GitHub ran a job under `${{ '' }}` in run 51732406270 and a step under `${{ ' ' }}` in run
/// 51735184886. It skipped a step under `${{ '0' }}` in run 51732406119.
#[test]
fn if_cond_reads_a_condition_in_a_string_literal_as_its_text() {
    let found = workflow_findings(
        include_str!("fixtures/conditions-in-one-string-literal-workflow.yml"),
        "if-cond",
    );
    similar_asserts::assert_eq!(
        actual: texts(&found),
        expected: [
            ("workflow.yml", "constant-false-condition", "${{ '0' }}"),
            ("workflow.yml", "constant-true-condition", "${{ 'true' }}"),
        ]
    );
}

/// GitHub stopped at the unknown name in runs 51732396033 and 51735183167, and the step that uses
/// the composite action failed on it in run 51732406305.
#[test]
fn expression_rules_check_the_text_of_a_condition_in_a_string_literal() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!("fixtures/unknown-names-in-string-literal-conditions-workflow.yml"),
    );
    fixture.manifest(
        "action.yml",
        include_str!("fixtures/unknown-name-in-a-string-literal-condition-action.yml"),
    );
    let found = findings(&fixture.build(), "expression-reference");
    similar_asserts::assert_eq!(
        actual: texts(&found),
        expected: [
            ("workflow.yml", "unknown-variable", "job_text"),
            ("workflow.yml", "unknown-variable", "step_text"),
            ("action.yml", "unknown-variable", "composite_text"),
        ]
    );
}

/// GitHub skipped a workflow step under `"${{ false }} "` in run 51732406199 and ran a composite
/// step under it in run 51735185167.
#[test]
fn if_cond_reports_whitespace_at_the_ends_of_a_condition_as_text_only_in_a_composite_step() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!("fixtures/conditions-with-whitespace-at-their-ends-workflow.yml"),
    );
    fixture.manifest(
        "action.yml",
        include_str!("fixtures/composite-step-condition-with-a-space-at-its-end-action.yml"),
    );
    let found = findings(&fixture.build(), "if-cond");
    similar_asserts::assert_eq!(
        actual: texts(&found),
        expected: [
            ("workflow.yml", "constant-false-condition", "${{ false }}"),
            (
                "action.yml",
                "text-around-expression",
                r#""${{ false }} ""#
            ),
        ]
    );
}

#[test]
fn collection_comparison_reports_the_go_fixture_and_both_owners() {
    let found = workflow_findings(
        include_str!("testdata/collection_comparison/err-collection_identity.yaml"),
        "collection-comparison",
    );
    similar_asserts::assert_eq!(
        actual: texts(&found),
        expected: [(
            "workflow.yml",
            "collection-identity-comparison",
            "matrix.a == matrix.b"
        )]
    );
    let expression = "fromJSON('[1]') != fromJSON('[1]') || github.event == github.event || github.event == fromJSON('[]') || false && fromJSON('{}') == fromJSON('{}') || github['event'] == github.event || (github.event) == github.event";
    let found =
        job_step_and_composite_step_findings(expression, expression, "collection-comparison");
    similar_asserts::assert_eq!(
        actual: texts(&found)
            .into_iter()
            .map(|(document, _, text)| (document, text))
            .collect::<Vec<_>>(),
        expected: [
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
    similar_asserts::assert_eq!(
        actual: texts(&found),
        expected: [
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
    similar_asserts::assert_eq!(
        actual: found[2].message,
        expected: "GitHub doesn't document \"nope\" for \"issues\", \"push\""
    );
    similar_asserts::assert_eq!(
        actual: actionlint_linter::rules::UNDOCUMENTED_EVENT_PROPERTY.default_severity,
        expected: actionlint_diagnostics::Severity::Warning
    );
}

fn event_property_findings(
    trigger: &str,
    expression: &str,
) -> Vec<(String, String, Option<String>)> {
    workflow_findings(
        &formatdoc! {"
            on: {trigger}
            concurrency:
              group: ${{{{ {expression} }}}}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ok
        "},
        "expression-reference",
    )
    .into_iter()
    .map(|finding| (finding.text, finding.message, finding.help))
    .collect()
}

#[test]
fn a_fallback_for_an_event_property_is_silent_when_a_trigger_carries_the_property() {
    let number = "github.event.pull_request.number || github.ref";
    for (trigger, expression) in [
        ("pull_request", number),
        ("[push, pull_request]", number),
        ("[pull_request_target, merge_group]", number),
        ("[pull_request_review, workflow_dispatch]", number),
        ("{schedule: [{cron: '0 0 * * *'}], pull_request: }", number),
        ("[push, workflow_call]", number),
        (
            "[issues, pull_request]",
            "github.event.issue.number || github.event.pull_request.number",
        ),
        (
            "[push, workflow_dispatch]",
            "github.event.inputs.tag || github.ref_name",
        ),
        (
            "[release, workflow_dispatch]",
            "github.event.release.tag_name || github.ref_name",
        ),
        (
            "{schedule: [{cron: '0 0 * * *'}], push: }",
            "github.event.schedule || github.event.repository.name || github.event.organization.login",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: event_property_findings(trigger, expression),
            expected: [],
            "{trigger} {expression}"
        );
    }
}

#[test]
fn a_property_that_only_other_events_carry_is_always_empty() {
    let pull_request_events = "\"pull_request\", \"pull_request_review\", \"pull_request_review_comment\", \"pull_request_target\"";
    let always_empty = |property: &str| {
        format!("\"github.event.{property}\" is always empty, this workflow's events don't have it")
    };
    for trigger in [
        "push",
        "[push, workflow_dispatch]",
        "{schedule: [{cron: '0 0 * * *'}]}",
        "{schedule: [{cron: '0 0 * * *'}], push: }",
        "[push, issue_comment]",
    ] {
        similar_asserts::assert_eq!(
            actual: event_property_findings(
                trigger,
                "github.event.pull_request.number || github.ref"
            ),
            expected: [(
                "pull_request".to_owned(),
                always_empty("pull_request"),
                Some(format!(
                    "remove it and keep the value after ||, or run the workflow on one of {pull_request_events}"
                )),
            )],
            "{trigger}"
        );
    }
    for (expression, property, help) in [
        (
            "github.ref || github.event.pull_request.number",
            "pull_request",
            format!("remove it, or run the workflow on one of {pull_request_events}"),
        ),
        (
            "github.event_name == 'x' && github.event.pull_request.number || github.ref",
            "pull_request",
            format!("remove it, or run the workflow on one of {pull_request_events}"),
        ),
        (
            "format('a-{0}', (github.event.release.id) || github.event.after || 'x')",
            "release",
            "remove it and keep the value after ||, or run the workflow on \"release\"".to_owned(),
        ),
        (
            "github.event['inputs'].tag || github.event.inputs.tag || 'x'",
            "inputs",
            "remove it and keep the value after ||, or run the workflow on \"workflow_dispatch\"".to_owned(),
        ),
        (
            "github.event['pull_request'].number || github.ref",
            "'pull_request'",
            format!(
                "remove it and keep the value after ||, or run the workflow on one of {pull_request_events}"
            ),
        ),
        (
            "github['event']['pull_request'].number || github.ref",
            "'pull_request'",
            format!(
                "remove it and keep the value after ||, or run the workflow on one of {pull_request_events}"
            ),
        ),
        (
            "github.event.action || 'x'",
            "action",
            "remove it and keep the value after ||, or run the workflow on one of \"branch_protection_rule\", \"check_run\", \"check_suite\", \"deployment\" and 20 more".to_owned(),
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: event_property_findings("push", expression)
                .into_iter()
                .find(|(text, ..)| text == property),
            expected: Some((
                property.to_owned(),
                always_empty(property.trim_matches('\'')),
                Some(help)
            )),
            "{expression}"
        );
    }
}

#[derive(Debug, PartialEq, Eq)]
enum IncompletenessNoteSeen {
    Reason {
        reason: String,
        location_texts: Vec<String>,
    },
    Unevaluated {
        rules: Vec<String>,
        explanation: String,
        document: String,
        location_texts: Vec<String>,
    },
}

fn incompleteness_notes(text: &str) -> Vec<IncompletenessNoteSeen> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", text);
    let project = fixture.build();
    let report = actionlint_linter::analysis::analyze(
        &project,
        &actionlint_linter::rules::builtin_rule_set().unwrap(),
    );
    let location_texts = |locations: &[actionlint_diagnostics::Location]| -> Vec<String> {
        locations
            .iter()
            .map(|location| {
                project
                    .source(location.source)
                    .unwrap()
                    .slice(location.span)
                    .unwrap()
                    .to_owned()
            })
            .collect()
    };
    report
        .completeness
        .notes()
        .into_iter()
        .map(|note| match note {
            actionlint_diagnostics::IncompletenessNote::Reason { reason, locations } => {
                IncompletenessNoteSeen::Reason {
                    reason: reason.to_owned(),
                    location_texts: location_texts(locations),
                }
            }
            actionlint_diagnostics::IncompletenessNote::Unevaluated {
                rules,
                reason,
                locations,
            } => IncompletenessNoteSeen::Unevaluated {
                rules: rules.iter().map(ToString::to_string).collect(),
                explanation: reason.explanation.to_owned(),
                document: reason.document.to_owned(),
                location_texts: location_texts(locations),
            },
        })
        .collect()
}

#[test]
fn event_properties_under_an_event_outside_the_payload_catalogue_are_noted_once_per_event() {
    let text = indoc! {r#"
        on:
          push:
          pull_request_comment:
          image_version:
            names: [base]
        jobs:
          build:
            if: github.event.comment
            runs-on: ubuntu-latest
            steps:
              - run: echo ${{ github.event.nope }} ${{ github.event['also_nope'] }} ${{ github.sha }}
    "#};
    similar_asserts::assert_eq!(
        actual: workflow_findings(text, "expression-reference"),
        expected: vec![],
    );
    similar_asserts::assert_eq!(
        actual: incompleteness_notes(text),
        expected: vec![
            IncompletenessNoteSeen::Unevaluated {
                rules: vec!["expression-reference".to_owned()],
                explanation: "cannot check github.event properties under event \"pull_request_comment\", whose payload the webhook payload catalogue lacks".to_owned(),
                document: "workflow.yml".to_owned(),
                location_texts: vec![
                    "github.event.comment".to_owned(),
                    "github.event.nope".to_owned(),
                    "github.event['also_nope']".to_owned(),
                ],
            },
            IncompletenessNoteSeen::Unevaluated {
                rules: vec!["expression-reference".to_owned()],
                explanation: "cannot check github.event properties under event \"image_version\", whose payload the webhook payload catalogue lacks".to_owned(),
                document: "workflow.yml".to_owned(),
                location_texts: vec![
                    "github.event.comment".to_owned(),
                    "github.event.nope".to_owned(),
                    "github.event['also_nope']".to_owned(),
                ],
            },
        ],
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
        similar_asserts::assert_eq!(
            actual: incompleteness_notes(text),
            expected: vec![],
            "{text}"
        );
    }
}

/// The runner stops at the first falsy operand of `&&` and the first truthy operand of `||`:
/// runs 49976527338, 49976527299 and 49976527321.
#[test]
fn a_failing_call_in_an_operand_the_runner_never_evaluates_is_no_finding() {
    let findings = workflow_findings(
        indoc! {r#"
            on: [push, pull_request]
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - if: ${{ false && fromJSON('skipped-after-false') }}
                    run: echo
                  - if: ${{ true || fromJSON('skipped-after-true') }}
                    run: echo
                  - if: ${{ fromJSON('evaluated-first') && false }}
                    run: echo
                  - if: ${{ github.event_name == 'push' && fromJSON('evaluated-after-runtime') }}
                    run: echo
                  - run: echo ${{ false && format('{1}', 'a') || fromJSON('evaluated-after-group') }}
        "#},
        "expression-call",
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (finding.code.as_str(), finding.text.as_str()))
            .collect::<Vec<_>>(),
        expected: [
            ("invalid-json", "'evaluated-first'"),
            ("invalid-json", "'evaluated-after-runtime'"),
            ("invalid-json", "'evaluated-after-group'"),
        ]
    );
}

/// `case()` evaluates its predicates in order, and only the chosen value: runs 49977279261,
/// 49977279374 and 49977280446.
#[test]
fn a_failing_call_in_a_case_branch_that_a_constant_predicate_leaves_unchosen_is_no_finding() {
    let findings = workflow_findings(
        indoc! {r#"
            on: [push, pull_request]
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - if: ${{ case(true, 'a', fromJSON('unchosen-default')) == 'a' }}
                    run: echo
                  - if: ${{ case(false, fromJSON('unchosen-value'), true, 'b', fromJSON('after-chosen')) == 'b' }}
                    run: echo
                  - if: ${{ case(fromJSON('evaluated-predicate'), 'a', 'b') == 'a' }}
                    run: echo
                  - if: ${{ case(github.event_name == 'push', fromJSON('runtime-value'), fromJSON('runtime-default')) }}
                    run: echo
        "#},
        "expression-call",
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (finding.code.as_str(), finding.text.as_str()))
            .collect::<Vec<_>>(),
        expected: [
            ("invalid-json", "'evaluated-predicate'"),
            ("invalid-json", "'runtime-value'"),
            ("invalid-json", "'runtime-default'"),
        ]
    );
}

/// The runner evaluates the value of a strategy `${{ insert }}` when it loads the job.
#[test]
fn the_expression_of_a_strategy_insert_is_checked() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            strategy:
              ${{ insert }}: ${{ fromJSON('inserted') }}
              matrix:
                os: [linux]
            steps:
              - run: echo
          other:
            runs-on: ubuntu-latest
            strategy:
              ${{ insert }}: ${{ noSuchFunction() }}
            steps:
              - run: echo
    "#};
    let codes = |rule| {
        workflow_findings(workflow, rule)
            .into_iter()
            .map(|finding| (finding.code, finding.text))
            .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: [codes("expression-call"), codes("expression-reference")],
        expected: [
            vec![("invalid-json".to_owned(), "'inserted'".to_owned())],
            vec![("unknown-function".to_owned(), "noSuchFunction".to_owned())],
        ]
    );
}

/// An index on a scalar gives null, and the runner evaluates no index there.
///
/// - [`Index.cs`, lines 55 to 62][scalar-receiver]
///
/// [scalar-receiver]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Sdk/DTExpressions2/Expressions2/Sdk/Operators/Index.cs#L55-L62
#[test]
fn an_index_on_a_scalar_is_no_finding_and_its_index_never_runs() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo ${{ fromJSON('false')[fromJSON('skipped-on-a-boolean')] }}
              - run: echo ${{ github.ref[fromJSON('skipped-on-a-string')] }}
              - run: echo ${{ fromJSON('[1]')[fromJSON('evaluated-on-an-array')] }}
    "#};
    let codes = |rule| {
        workflow_findings(workflow, rule)
            .into_iter()
            .map(|finding| (finding.code, finding.text))
            .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: [codes("expression-type"), codes("expression-call")],
        expected: [
            Vec::new(),
            vec![(
                "invalid-json".to_owned(),
                "'evaluated-on-an-array'".to_owned()
            )],
        ]
    );
}

#[test]
fn a_failing_call_after_an_event_name_test_that_every_trigger_decides_is_no_finding() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - if: ${{ github.event_name == 'push' || fromJSON('skipped-after-the-only-event') }}
                    run: echo
                  - if: ${{ github.event_name == 'PUSH' || fromJSON('skipped-after-the-event-in-capitals') }}
                    run: echo
                  - if: ${{ github.event_name != 'push' && fromJSON('skipped-after-another-event') }}
                    run: echo
                  - if: ${{ case(github.event_name == 'issues', fromJSON('unchosen-for-another-event'), 'b') }}
                    run: echo
                  - if: ${{ github.event_name == 'push' && fromJSON('evaluated-after-the-only-event') }}
                    run: echo
        "#},
        "expression-call",
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (finding.code.as_str(), finding.text.as_str()))
            .collect::<Vec<_>>(),
        expected: [("invalid-json", "'evaluated-after-the-only-event'")]
    );
}

#[test]
fn an_event_name_test_that_a_trigger_or_a_caller_can_change_keeps_the_failing_call_after_it() {
    let findings = workflow_findings(
        indoc! {r#"
            on: [push, issues]
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - if: ${{ github.event_name == 'push' || fromJSON('evaluated-for-issues') }}
                    run: echo
        "#},
        "expression-call",
    );
    let findings_in_a_called_workflow = workflow_findings(
        indoc! {r#"
            on: [push, workflow_call]
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - if: ${{ github.event_name == 'push' || fromJSON('evaluated-for-the-caller-event') }}
                    run: echo
        "#},
        "expression-call",
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .chain(&findings_in_a_called_workflow)
            .map(|finding| (finding.code.as_str(), finding.text.as_str()))
            .collect::<Vec<_>>(),
        expected: [
            ("invalid-json", "'evaluated-for-issues'"),
            ("invalid-json", "'evaluated-for-the-caller-event'"),
        ]
    );
}

fn workflow_with_a_step_condition(condition: &str) -> String {
    formatdoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: make
                if: {condition}
    "#}
}

#[test]
fn strings_in_double_quotes_get_single_quotes_where_the_value_around_them_allows_it() {
    for (written, fixed) in [
        (
            r#"github.ref == "refs/heads/main""#,
            Some("github.ref == 'refs/heads/main'"),
        ),
        (
            r#"${{ github.ref == "a" || github.ref == "b" }}"#,
            Some("${{ github.ref == 'a' || github.ref == 'b' }}"),
        ),
        (r#"'github.ref == "main"'"#, None),
        (r#"github.ref == "it's""#, None),
    ] {
        let expected: Vec<_> = fixed
            .map(|fixed| {
                applied_fix(
                    "Put the strings in single quotes",
                    FixApplicability::Safe,
                    &workflow_with_a_step_condition(fixed),
                    &[],
                )
            })
            .into_iter()
            .collect();
        similar_asserts::assert_eq!(
            actual: applied_workflow_fixes(
                &workflow_with_a_step_condition(written),
                "expression-syntax"
            ),
            expected: expected,
            "{written}"
        );
    }
}

#[test]
fn a_condition_with_text_beside_its_expression_moves_into_the_expression() {
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(
            &workflow_with_a_step_condition("${{ github.ref == 'refs/heads/main' }} && success()"),
            "if-cond"
        ),
        expected: [applied_fix(
            "Put the whole condition inside ${{ }}",
            FixApplicability::NeedsReview,
            &workflow_with_a_step_condition(
                "${{ (github.ref == 'refs/heads/main') && success() }}"
            ),
            &[]
        )]
    );
}

#[test]
fn context_availability_composite_outputs_use_the_parent_context() {
    let found = crate::common::manifest_findings(
        indoc! {r#"
        name: Build the Shuck plugin
        description: Package the plugin from the action's own source archive.
        outputs:
          path:
            description: Path to the plugin package.
            value: ${{ github.action_path }}/artifacts
        runs:
          using: composite
          steps:
            - name: Package plugin.wasm
              id: package
              working-directory: ${{ github.action_path }}
              shell: bash
              run: mise run package
    "#},
        "context-availability",
    );
    similar_asserts::assert_eq!(actual: texts(&found), expected: [
        ("action.yml", "unavailable-context-property", "github.action_path"),
    ]);
    assert!(found[0].message.contains("outputs.<output_id>.value"));
    let help = found[0].help.as_deref().unwrap();
    assert!(help.contains("GITHUB_OUTPUT") && help.contains("steps.<id>.outputs.<name>"));
}

#[test]
fn context_availability_preserves_caller_data_and_checks_only_live_static_reads() {
    let found = crate::common::manifest_findings(indoc! {r#"
        name: example
        description: test
        inputs:
          key:
            description: test
            default: ${{ github.action_path }}-${{ github.action_ref }}-${{ github.output }}
        outputs:
          path:
            description: test
            value: >-
              ${{ ((GiTHuB)['ACTION_STATUS']) }}
              ${{ github[inputs.key] }} ${{ github.event.action_path }}
              ${{ false && github.action_path }} ${{ case(true, 'yes', github.action_status) }}
              ${{ steps.package.outputs.path }} ${{ inputs.key }} ${{ env.CALLER }}
              ${{ job.services.db.id }} ${{ runner.workspace }} ${{ runner.debug }} ${{ matrix.os }} ${{ strategy.job-index }}
              ${{ github.action_repository }} ${{ github.workspace }} ${{ github.head_ref }}
              ${{ secrets.KEY }} ${{ vars.X }} ${{ needs.other.result }} ${{ jobs.other.result }}
        runs:
          using: composite
          steps:
            - id: package
              if: github.action_status == 'success'
              shell: bash
              run: echo "path=$GITHUB_ACTION_PATH" >> "$GITHUB_OUTPUT"
    "#}, "context-availability");
    similar_asserts::assert_eq!(actual: texts(&found), expected: [
        ("action.yml", "unavailable-context-property", "github.action_path"),
        ("action.yml", "unavailable-context-property", "(GiTHuB)['ACTION_STATUS']"),
        ("action.yml", "unavailable-context", "secrets"),
        ("action.yml", "unavailable-context", "vars"),
        ("action.yml", "unavailable-context", "needs"),
        ("action.yml", "unavailable-context", "jobs"),
    ]);
}

#[test]
fn context_availability_distinguishes_job_setup_step_preparation_and_action_execution() {
    let found = workflow_findings(indoc! {r#"
        on: push
        run-name: ${{ github.workspace }}-${{ github.job }}-${{ github.token }}
        env:
          ROOT: ${{ github.workspace }}
          EVENT: ${{ github.event_path }}
        jobs:
          build:
            runs-on: ubuntu-latest
            env:
              TOKEN: ${{ github.token }}
              JOB: ${{ github.job }}
              ACTION: ${{ github.action }}
            outputs:
              last: ${{ github.output }}
            steps:
              - name: ${{ github.event_path }}
                if: github.action && github.output && github.event_path != ''
                timeout-minutes: ${{ github.event_path && 5 || 1 }}
                env:
                  EVENT: ${{ github.event_path }}
                  FILES: ${{ github.env }}-${{ github.path }}-${{ github.state }}-${{ github.step_summary }}
                run: |
                  echo "${{ github.action_path }} ${{ github.action_status }} ${{ github.action_ref }}"
                  echo "${{ github.action }} ${{ github.event_path }} ${{ github.output }}"
                  echo "${{ github.env }} ${{ github.path }} ${{ github.state }} ${{ github.step_summary }}"
              - uses: owner/repo@v1
                env:
                  REPO: ${{ github.action_repository }}
                with:
                  repo: ${{ github.action_repository }}@${{ github.action_ref }}
              - uses: ./local
                with:
                  repo: ${{ github.action_repository }}
              - uses: docker://alpine
                with:
                  args: ${{ github.action_ref }}
    "#}, "context-availability");
    let references: Vec<_> = found.iter().map(|finding| finding.text.as_str()).collect();
    similar_asserts::assert_eq!(actual: references, expected: [
        "github.workspace", "github.job", "github.token", "github.event_path", "github.action", "github.output",
        "github.event_path", "github.output", "github.env", "github.path", "github.state",
        "github.step_summary", "github.action_path", "github.action_status", "github.action_ref",
        "github.action_repository", "github.action_repository", "github.action_ref",
    ]);
}

#[test]
fn context_availability_checks_container_resources_only_when_known() {
    let found = workflow_findings(indoc! {r#"
        on: push
        jobs:
          host:
            runs-on: ubuntu-latest
            steps:
              - run: echo ${{ job.container.id }} ${{ job.container.network }} ${{ job.services.redis.id }}
          empty:
            runs-on: ubuntu-latest
            services: {}
            steps:
              - run: echo ${{ job.container.network }}
          dynamic:
            runs-on: ubuntu-latest
            services: ${{ fromJSON(vars.SERVICES) }}
            steps:
              - run: echo ${{ job.container.network }} ${{ job.services.db.id }}
          computed:
            runs-on: ubuntu-latest
            services:
              ${{ vars.NAME }}: redis
            steps:
              - run: echo ${{ job.container.network }} ${{ job.services.redis.id }}
          inserted:
            runs-on: ubuntu-latest
            services:
              ${{ insert }}: ${{ fromJSON(vars.SERVICES) }}
            steps:
              - run: echo ${{ job.container.network }} ${{ job.services.redis.id }}
          services:
            runs-on: ubuntu-latest
            services:
              redis:
                image: redis
                env:
                  STATUS: ${{ job.status }}
                  ID: ${{ job.services.redis.id }}
            steps:
              - run: |
                  echo ${{ job.container.network }} ${{ job.services.REDIS.id }} ${{ job.status }}
                  echo ${{ job.container.id }} ${{ JOB['services']['db'].ports['5432'] }}
                  echo ${{ job.services[vars.NAME].id }}
          container:
            runs-on: ubuntu-latest
            container:
              image: alpine
              env:
                ID: ${{ job.container.id }}
            services: ${{ fromJSON(vars.SERVICES) }}
            steps:
              - name: ${{ job.status }}-${{ job.container.id }}-${{ job.container.network }}-${{ job.services.db.id }}
                run: echo ${{ job.container.id }} ${{ job.container.network }} ${{ job.services.db.id }}
              - name: ${{ runner.os }}-${{ job.status }}-${{ job.container.id }}-${{ job.services.db.id }}
                run: echo late
    "#}, "context-availability");
    let references: Vec<_> = found.iter().map(|finding| finding.text.as_str()).collect();
    similar_asserts::assert_eq!(actual: references, expected: [
        "job.container.id", "job.container.network", "job.services.redis", "job.container.network",
        "job.status", "job.services.redis", "job.container.id", "JOB['services']['db']", "job.container.id",
        "job.status", "job.container.id", "job.container.network", "job.services.db",
    ]);
}

#[test]
fn context_availability_checks_only_declared_step_and_input_names_before_binding() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
        on:
          workflow_dispatch:
            inputs:
              target:
                type: string
        jobs:
          setup:
            runs-on: ubuntu-latest
            steps:
              - run: echo setup
          build:
            needs: setup
            strategy:
              matrix:
                os: [ubuntu-latest]
            runs-on: ${{ matrix.os }}
            container:
              image: alpine
              env:
                VALUE: ${{ steps.first.outcome }}-${{ steps.missing.outcome }}
            steps:
              - id: first
                name: Prepare ${{ github.action }}
                env:
                  FILES: ${{ github.artifacts }}-${{ github.artifacts_list }}
                run: echo ${{ github.artifacts }} ${{ github.artifacts_list }} ${{ runner.workspace }}
              - name: ${{ steps.first.outcome }}-${{ github.action }}
                env:
                  EVENT: ${{ github.event_path }}
                run: echo done
              - name: ${{ matrix.os }}-${{ github.action }}
                run: echo matrix
              - name: ${{ format('{0}', strategy.job-index) }}-${{ vars.X }}-${{ needs.setup.result }}-${{ inputs.target }}-${{ job.check_run_id }}-${{ github.workspace }}
                run: echo job
              - name: ${{ github.job }}-${{ runner.os }}
                run: echo runner
              - name: ${{ env.MODE }}-${{ github.token }}
                run: echo env
              - name: ${{ secrets.KEY }}-${{ github.action }}
                run: echo secrets
              - name: ${{ hashFiles('README.md') }}-${{ github.action }}
                run: echo files
    "#},
    );
    fixture.manifest(
        "action.yml",
        indoc! {r#"
        name: test
        description: test
        inputs:
          cleanup:
            description: test
        runs:
          using: node24
          main: main.js
          pre: pre.js
          pre-if: inputs.cleanup && inputs.missing
          post: post.js
          post-if: inputs['cleanup'] && github.state
    "#},
    );
    let project = fixture.build();
    let found = findings(&project, "context-availability");
    let references: Vec<_> = found.iter().map(|finding| finding.text.as_str()).collect();
    similar_asserts::assert_eq!(actual: references, expected: [
        "steps.first", "github.action", "github.artifacts", "github.artifacts_list",
        "github.action", "github.workspace", "inputs.cleanup", "inputs['cleanup']", "github.state",
    ]);
    let unknown = findings(&project, "expression-reference");
    let names: Vec<_> = unknown
        .iter()
        .map(|finding| finding.text.as_str())
        .collect();
    similar_asserts::assert_eq!(actual: names, expected: ["missing", "missing"]);
}

#[test]
fn context_availability_preserves_the_enclosing_action_during_composite_step_setup() {
    let found = crate::common::manifest_findings(
        indoc! {r#"
        name: test
        description: test
        runs:
          using: composite
          steps:
            - shell: bash
              env:
                ACTION: ${{ github.action_repository }}@${{ github.action_ref }}
                EVENT: ${{ github.event_path }}
                OUTPUT: ${{ github.output }}
              run: echo ${{ github.action_repository }} ${{ github.action_path }}
    "#},
        "context-availability",
    );
    similar_asserts::assert_eq!(actual: texts(&found), expected: [
        ("action.yml", "unavailable-context-property", "github.output"),
        ("action.yml", "unavailable-context-property", "github.action_repository"),
    ]);
    assert!(found[0].message.contains("enclosing action"));
}
