use crate::common::{Finding, ProjectFixture, findings, texts};
use indoc::indoc;

const RULE: &str = "workflow-call";

const SUPPLY_UNDER_WITH: Option<&str> = Some("supply it under \"with\"");

const PASS_UNDER_SECRETS: Option<&str> =
    Some("pass it under \"secrets\" or pass \"secrets: inherit\"");

fn found(findings: &[Finding]) -> Vec<(&str, &str, &str, &str, Option<&str>)> {
    findings
        .iter()
        .map(|finding| {
            (
                finding.document.as_str(),
                finding.code.as_str(),
                finding.text.as_str(),
                finding.message.as_str(),
                finding.help.as_deref(),
            )
        })
        .collect()
}

#[test]
fn missing_required_inputs_and_secrets_from_the_go_implementation() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflows/test.yaml",
        include_str!("testdata/workflow_call/workflow_call_missing_required_test.yaml"),
    );
    let reusable = fixture.workflow(
        "workflows/reusable.yaml",
        include_str!("testdata/workflow_call/workflow_call_missing_required_reusable.yaml"),
    );
    fixture.resolve_jobs_to_workflow("./workflows/reusable.yaml", reusable);
    similar_asserts::assert_eq!(
        actual: found(&findings(&fixture.build(), RULE)),
        expected: [
            (
                "workflows/test.yaml",
                "required-input-not-supplied",
                "./workflows/reusable.yaml",
                "input \"required1\" is required by reusable workflow \"./workflows/reusable.yaml\"",
                SUPPLY_UNDER_WITH
            ),
            (
                "workflows/test.yaml",
                "required-secret-not-supplied",
                "./workflows/reusable.yaml",
                "secret \"required1\" is required by reusable workflow \"./workflows/reusable.yaml\"",
                PASS_UNDER_SECRETS
            ),
        ]
    );
}

#[test]
fn names_compare_without_case_as_in_the_go_upper_case_project() {
    let mut fixture = ProjectFixture::new();
    for (name, text) in [
        (
            "workflows/missing.yaml",
            include_str!("testdata/workflow_call/workflow_call_upper_case_missing.yaml"),
        ),
        (
            "workflows/ok_lower.yaml",
            include_str!("testdata/workflow_call/workflow_call_upper_case_ok_lower.yaml"),
        ),
        (
            "workflows/ok_upper.yaml",
            include_str!("testdata/workflow_call/workflow_call_upper_case_ok_upper.yaml"),
        ),
        (
            "workflows/undefined.yaml",
            include_str!("testdata/workflow_call/workflow_call_upper_case_undefined.yaml"),
        ),
    ] {
        fixture.workflow(name, text);
    }
    let upper = fixture.workflow(
        "reusable/upper.yaml",
        include_str!("testdata/workflow_call/workflow_call_upper_case_reusable_upper.yaml"),
    );
    let lower = fixture.workflow(
        "reusable/lower.yaml",
        include_str!("testdata/workflow_call/workflow_call_upper_case_reusable_lower.yaml"),
    );
    fixture.resolve_jobs_to_workflow("./reusable/upper.yaml", upper);
    fixture.resolve_jobs_to_workflow("./reusable/lower.yaml", lower);
    similar_asserts::assert_eq!(
        actual: found(&findings(&fixture.build(), RULE)),
        expected: [
            (
                "workflows/missing.yaml",
                "required-input-not-supplied",
                "./reusable/upper.yaml",
                "input \"MY_INPUT_2\" is required by reusable workflow \"./reusable/upper.yaml\"",
                SUPPLY_UNDER_WITH
            ),
            (
                "workflows/missing.yaml",
                "required-secret-not-supplied",
                "./reusable/upper.yaml",
                "secret \"MY_SECRET_2\" is required by reusable workflow \"./reusable/upper.yaml\"",
                PASS_UNDER_SECRETS
            ),
            (
                "workflows/undefined.yaml",
                "input-not-declared-by-workflow",
                "MY_INPUT_3",
                "input \"MY_INPUT_3\" is not declared by reusable workflow \"./reusable/upper.yaml\"",
                Some("it declares \"MY_INPUT_1\", \"MY_INPUT_2\"")
            ),
            (
                "workflows/undefined.yaml",
                "secret-not-declared-by-workflow",
                "MY_SECRET_3",
                "secret \"MY_SECRET_3\" is not declared by reusable workflow \"./reusable/upper.yaml\"",
                Some("it declares \"MY_SECRET_1\", \"MY_SECRET_2\"")
            ),
            (
                "workflows/undefined.yaml",
                "input-not-declared-by-workflow",
                "MY_INPUT_3",
                "input \"MY_INPUT_3\" is not declared by reusable workflow \"./reusable/lower.yaml\"",
                Some("it declares \"my_input_1\", \"my_input_2\"")
            ),
            (
                "workflows/undefined.yaml",
                "secret-not-declared-by-workflow",
                "MY_SECRET_3",
                "secret \"MY_SECRET_3\" is not declared by reusable workflow \"./reusable/lower.yaml\"",
                Some("it declares \"my_secret_1\", \"my_secret_2\"")
            ),
        ]
    );
}

#[test]
fn undeclared_inputs_and_secrets_from_the_go_undefined_project() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflows/test.yaml",
        include_str!("testdata/workflow_call/workflow_call_undefined_test.yaml"),
    );
    let reusable = fixture.workflow(
        "workflows/reusable.yaml",
        include_str!("testdata/workflow_call/workflow_call_undefined_reusable.yaml"),
    );
    let empty = fixture.workflow(
        "workflows/empty_reusable.yaml",
        include_str!("testdata/workflow_call/workflow_call_undefined_empty_reusable.yaml"),
    );
    fixture.resolve_jobs_to_workflow("./workflows/reusable.yaml", reusable);
    fixture.resolve_jobs_to_workflow("./workflows/empty_reusable.yaml", empty);
    similar_asserts::assert_eq!(
        actual: found(&findings(&fixture.build(), RULE)),
        expected: [
            (
                "workflows/test.yaml",
                "input-not-declared-by-workflow",
                "aaa",
                "input \"aaa\" is not declared by reusable workflow \"./workflows/reusable.yaml\"",
                Some("it declares \"foo\"")
            ),
            (
                "workflows/test.yaml",
                "secret-not-declared-by-workflow",
                "bbb",
                "secret \"bbb\" is not declared by reusable workflow \"./workflows/reusable.yaml\"",
                Some("it declares \"piyo\"")
            ),
            (
                "workflows/test.yaml",
                "input-not-declared-by-workflow",
                "input1",
                "input \"input1\" is not declared by reusable workflow \"./workflows/empty_reusable.yaml\"",
                Some("it declares no inputs")
            ),
            (
                "workflows/test.yaml",
                "secret-not-declared-by-workflow",
                "secret1",
                "secret \"secret1\" is not declared by reusable workflow \"./workflows/empty_reusable.yaml\"",
                Some("it declares no secrets")
            ),
        ]
    );
}

#[test]
fn inputs_and_secrets_example_from_the_go_documentation() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflows/test.yaml",
        include_str!("testdata/workflow_call/example_inputs_secrets_test.yaml"),
    );
    let reusable = fixture.workflow(
        ".github/workflows/reusable.yaml",
        include_str!("testdata/workflow_call/example_inputs_secrets_reusable.yaml"),
    );
    fixture.resolve_jobs_to_workflow("./.github/workflows/reusable.yaml", reusable);
    let reusable = "\"./.github/workflows/reusable.yaml\"";
    similar_asserts::assert_eq!(
        actual: found(&findings(&fixture.build(), RULE)),
        expected: vec![
            (
                "workflows/test.yaml",
                "required-input-not-supplied",
                "./.github/workflows/reusable.yaml",
                format!("input \"name\" is required by reusable workflow {reusable}").as_str(),
                SUPPLY_UNDER_WITH
            ),
            (
                "workflows/test.yaml",
                "required-secret-not-supplied",
                "./.github/workflows/reusable.yaml",
                format!("secret \"password\" is required by reusable workflow {reusable}").as_str(),
                PASS_UNDER_SECRETS
            ),
            (
                "workflows/test.yaml",
                "input-not-declared-by-workflow",
                "user",
                format!("input \"user\" is not declared by reusable workflow {reusable}").as_str(),
                Some("it declares \"id\", \"message\", \"name\"")
            ),
            (
                "workflows/test.yaml",
                "secret-not-declared-by-workflow",
                "credentials",
                format!("secret \"credentials\" is not declared by reusable workflow {reusable}")
                    .as_str(),
                Some("it declares \"password\"")
            ),
            (
                "workflows/test.yaml",
                "input-value-does-not-match-input-type",
                "true",
                format!(
                    "value of input \"id\" must be a number, the type reusable workflow {reusable} \
                     declares for it"
                )
                .as_str(),
                None
            ),
        ]
    );
}

fn findings_for_call(caller: &str, reusable: &str) -> Vec<Finding> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("caller.yml", caller);
    let reusable = fixture.workflow("reusable.yml", reusable);
    fixture.resolve_jobs_to_workflow("./reusable.yml", reusable);
    findings(&fixture.build(), RULE)
}

#[test]
fn a_required_input_with_a_default_must_still_be_supplied_and_an_untyped_one_need_not() {
    let findings = findings_for_call(
        indoc! {r#"
            on: push
            jobs:
              call:
                uses: ./reusable.yml
        "#},
        indoc! {r#"
            on:
              workflow_call:
                inputs:
                  defaulted:
                    type: string
                    required: true
                    default: x
                  untyped:
                    required: true
            jobs:
              a:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    similar_asserts::assert_eq!(
        actual: found(&findings),
        expected: vec![(
            "caller.yml",
            "required-input-not-supplied",
            "./reusable.yml",
            "input \"defaulted\" is required by reusable workflow \"./reusable.yml\"",
            SUPPLY_UNDER_WITH
        )]
    );
}

#[test]
fn inherited_secrets_skip_the_secret_checks() {
    let findings = findings_for_call(
        indoc! {r#"
            on: push
            jobs:
              call:
                uses: ./reusable.yml
                secrets: inherit
        "#},
        indoc! {r#"
            on:
              workflow_call:
                secrets:
                  token:
                    required: true
            jobs:
              a:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    similar_asserts::assert_eq!(actual: findings, expected: []);
}

#[test]
fn computed_names_skip_the_missing_checks_but_literal_names_are_still_checked() {
    let findings = findings_for_call(
        indoc! {r#"
            on: push
            jobs:
              call:
                uses: ./reusable.yml
                with:
                  ${{ 'defaulted' }}: y
                  unknown: z
                secrets:
                  ${{ 'token' }}: s
                  stray: t
        "#},
        indoc! {r#"
            on:
              workflow_call:
                inputs:
                  defaulted:
                    type: string
                    required: true
                    default: x
                secrets:
                  token:
                    required: true
            jobs:
              a:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: vec![
            ("caller.yml", "input-not-declared-by-workflow", "unknown"),
            ("caller.yml", "secret-not-declared-by-workflow", "stray"),
        ]
    );
}

#[test]
fn a_workflow_without_a_workflow_call_trigger_is_reported_and_an_unresolved_call_is_skipped() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "caller.yml",
        indoc! {r#"
            on: push
            jobs:
              unresolved:
                uses: ./missing.yml
                with:
                  anything: x
              push-only:
                uses: ./push.yml
                with:
                  anything: x
        "#},
    );
    let push_only = fixture.workflow(
        "push.yml",
        indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    fixture.resolve_jobs_to_workflow("./push.yml", push_only);
    let findings = findings(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [(
            "caller.yml",
            "called-workflow-lacks-workflow-call-trigger",
            "./push.yml"
        )]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "workflow \"./push.yml\" lacks the workflow_call trigger, and GitHub calls only a workflow that declares it"
    );
}

#[test]
fn a_null_value_reads_as_empty_for_a_string_input_and_mismatches_a_number_or_boolean_input() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "caller.yml",
        indoc! {r#"
            on: push
            jobs:
              call:
                uses: ./reusable.yml
                with:
                  empty:
                  word: null
                  tilde: ~
                  count: null
                  verbose:
        "#},
    );
    let reusable = fixture.workflow(
        "reusable.yml",
        indoc! {r#"
            on:
              workflow_call:
                inputs:
                  empty:
                    type: string
                  word:
                    type: string
                  tilde:
                    type: string
                  count:
                    type: number
                  verbose:
                    type: boolean
            jobs:
              a:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    fixture.resolve_jobs_to_workflow("./reusable.yml", reusable);
    let findings = findings(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: found(&findings),
        expected: [
            (
                "caller.yml",
                "input-value-does-not-match-input-type",
                "null",
                "value of input \"count\" must be a number, the type reusable workflow \"./reusable.yml\" declares for it",
                None
            ),
            (
                "caller.yml",
                "input-value-does-not-match-input-type",
                "",
                "value of input \"verbose\" must be true or false, the type reusable workflow \"./reusable.yml\" declares for it",
                None
            ),
        ]
    );
}

#[test]
fn an_input_declared_with_a_null_value_stays_declared() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "caller.yml",
        indoc! {r#"
            on: push
            jobs:
              call:
                uses: ./reusable.yml
                with:
                  empty_input:
        "#},
    );
    let reusable = fixture.workflow(
        "reusable.yml",
        indoc! {r#"
            on:
              workflow_call:
                inputs:
                  empty_input:
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    fixture.resolve_jobs_to_workflow("./reusable.yml", reusable);
    similar_asserts::assert_eq!(actual: found(&findings(&fixture.build(), RULE)), expected: []);
}

#[test]
fn a_workflow_that_was_not_found_at_its_reference_has_no_contract_to_check() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "caller.yml",
        indoc! {r#"
            on: push
            jobs:
              call:
                uses: ./gone.yml
                with:
                  anything: x
        "#},
    );
    fixture.record_nothing_found("./gone.yml");
    similar_asserts::assert_eq!(actual: findings(&fixture.build(), RULE), expected: []);
}
