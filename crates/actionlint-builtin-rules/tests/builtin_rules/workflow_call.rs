use crate::common::{Finding, ProjectFixture, findings, texts};
use indoc::{formatdoc, indoc};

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
    assert_eq!(
        found(&findings(&fixture.build(), RULE)),
        [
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
    assert_eq!(
        found(&findings(&fixture.build(), RULE)),
        [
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
    assert_eq!(
        found(&findings(&fixture.build(), RULE)),
        [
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
    let findings = findings(&fixture.build(), RULE);
    let codes: Vec<(&str, &str)> = findings
        .iter()
        .map(|finding| (finding.code.as_str(), finding.text.as_str()))
        .collect();
    assert_eq!(
        codes,
        [
            (
                "required-input-not-supplied",
                "./.github/workflows/reusable.yaml"
            ),
            (
                "required-secret-not-supplied",
                "./.github/workflows/reusable.yaml"
            ),
            ("input-not-declared-by-workflow", "user"),
            ("secret-not-declared-by-workflow", "credentials"),
            ("input-value-does-not-match-input-type", "true"),
        ]
    );
    assert_eq!(
        findings[4].message,
        "value of input \"id\" must be a number, the type reusable workflow \"./.github/workflows/reusable.yaml\" declares for it"
    );
    assert!(
        findings[0]
            .message
            .starts_with("input \"name\" is required")
    );
    assert_eq!(findings[0].help.as_deref(), SUPPLY_UNDER_WITH);
    assert!(
        findings[1]
            .message
            .starts_with("secret \"password\" is required")
    );
    assert_eq!(findings[1].help.as_deref(), PASS_UNDER_SECRETS);
    assert_eq!(
        findings[2].help.as_deref(),
        Some("it declares \"id\", \"message\", \"name\"")
    );
    assert_eq!(
        findings[3].help.as_deref(),
        Some("it declares \"password\"")
    );
}

const REUSABLE: &str = indoc! {r#"
    on:
      workflow_call:
        inputs:
          defaulted:
            type: string
            required: true
            default: x
          untyped:
            required: true
          optional:
            type: boolean
        secrets:
          token:
            required: true
    jobs:
      a:
        runs-on: ubuntu-latest
        steps:
          - run: echo
"#};

fn findings_for_calls(jobs: &str) -> Vec<Finding> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "caller.yml",
        &formatdoc!(
            r#"
        on: push
        jobs:
        {jobs}"#
        ),
    );
    let reusable = fixture.workflow("reusable.yml", REUSABLE);
    fixture.resolve_jobs_to_workflow("./reusable.yml", reusable);
    findings(&fixture.build(), RULE)
}

#[test]
fn a_required_input_with_a_default_must_still_be_supplied_and_an_untyped_one_need_not() {
    let findings = findings_for_calls(concat!(
        "  call:\n",
        "    uses: ./reusable.yml\n",
        "    secrets: inherit\n",
    ));
    assert_eq!(
        findings
            .iter()
            .map(|finding| (finding.message.as_str(), finding.help.as_deref()))
            .collect::<Vec<_>>(),
        [(
            "input \"defaulted\" is required by reusable workflow \"./reusable.yml\"",
            SUPPLY_UNDER_WITH
        )]
    );
}

#[test]
fn inherited_secrets_skip_the_secret_checks() {
    let findings = findings_for_calls(concat!(
        "  call:\n",
        "    uses: ./reusable.yml\n",
        "    with:\n",
        "      defaulted: y\n",
        "    secrets: inherit\n",
    ));
    assert_eq!(findings, []);
}

#[test]
fn computed_names_skip_the_missing_checks_but_literal_names_are_still_checked() {
    let findings = findings_for_calls(concat!(
        "  call:\n",
        "    uses: ./reusable.yml\n",
        "    with:\n",
        "      ${{ 'defaulted' }}: y\n",
        "      unknown: z\n",
        "    secrets:\n",
        "      ${{ 'token' }}: s\n",
        "      stray: t\n",
    ));
    let codes: Vec<(&str, &str)> = findings
        .iter()
        .map(|finding| (finding.code.as_str(), finding.text.as_str()))
        .collect();
    assert_eq!(
        codes,
        [
            ("input-not-declared-by-workflow", "unknown"),
            ("secret-not-declared-by-workflow", "stray"),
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
    assert_eq!(
        texts(&findings),
        [(
            "caller.yml",
            "called-workflow-lacks-workflow-call-trigger",
            "./push.yml"
        )]
    );
    assert_eq!(
        findings[0].message,
        "workflow \"./push.yml\" lacks the workflow_call trigger, and GitHub calls only a workflow that declares it"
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
    assert_eq!(
        found(&findings),
        [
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
    assert_eq!(found(&findings(&fixture.build(), RULE)), []);
}
