use crate::common::{
    AppliedFix, Finding, ProjectFixture, applied_fix, applied_fixes, findings, texts,
};
use actionlint_diagnostic::FixApplicability;
use actionlint_project_model::Project;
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
fn a_required_input_with_a_default_must_still_be_supplied() {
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

/// GitHub rejects the caller at the line of `uses` for each callee.
///
/// ```yaml
/// jobs:
///   probe:
///     uses: ./.github/workflows/probe-workflow-with-yaml-error-callee.yml
/// ```
///
/// GitHub said "error parsing called workflow" with "You have an error in your yaml syntax" for a
/// callee with an unclosed flow mapping, and with "No event triggers defined in `on`" for an empty
/// callee.
#[test]
fn a_call_of_a_workflow_with_a_yaml_syntax_error_or_of_an_empty_file_is_rejected_at_the_call() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "caller.yml",
        indoc! {r#"
            on: push
            jobs:
              broken:
                uses: ./broken.yml
                with:
                  anything: x
              empty:
                uses: ./empty.yml
        "#},
    );
    let broken = fixture.workflow(
        "broken.yml",
        indoc! {r#"
            on:
              workflow_call:
            jobs:
              probe:
                runs-on: ubuntu-latest
                steps:
                  - run: echo [unclosed
                    name: {
        "#},
    );
    let empty = fixture.workflow("empty.yml", "");
    fixture.resolve_jobs_to_workflow("./broken.yml", broken);
    fixture.resolve_jobs_to_workflow("./empty.yml", empty);
    let found = crate::common::findings_with_related_location_texts(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: found
            .iter()
            .map(|finding| {
                (
                    finding.finding.code.as_str(),
                    finding.finding.text.as_str(),
                    finding.finding.message.as_str(),
                    finding.finding.help.as_deref(),
                    finding.related_location_texts.clone(),
                )
            })
            .collect::<Vec<_>>(),
        expected: [
            (
                "called-workflow-has-yaml-syntax-error",
                "./broken.yml",
                "reusable workflow \"./broken.yml\" has a YAML syntax error, and GitHub rejects the workflow that calls it",
                Some("fix the YAML syntax error in the called workflow"),
                vec![("broken.yml".to_owned(), "{".to_owned())],
            ),
            (
                "called-file-holds-no-workflow",
                "./empty.yml",
                "file \"./empty.yml\" holds no workflow, and GitHub rejects the workflow that calls it",
                Some("give the called file the on.workflow_call trigger and jobs"),
                vec![],
            ),
        ]
    );
}

/// GitHub rejects the caller at the line of `uses` when it fails to load the called file: runs
/// 49587896510 and 49587896691.
#[test]
fn a_call_of_a_workflow_that_github_fails_to_load_is_rejected_at_the_call() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "caller.yml",
        indoc! {r#"
            on: push
            jobs:
              unknown-input-type:
                uses: ./input-type.yml
                with:
                  undeclared: x
              calls-a-missing-file:
                uses: ./calls-missing.yml
              calls-a-broken-file:
                uses: ./calls-broken.yml
              loads:
                uses: ./loads.yml
        "#},
    );
    let input_type = fixture.workflow(
        "input-type.yml",
        indoc! {r#"
            on:
              workflow_call:
                inputs:
                  name:
                    type: text
            jobs:
              probe:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    let calls_missing = fixture.workflow(
        "calls-missing.yml",
        indoc! {r#"
            on: workflow_call
            jobs:
              nested:
                uses: ./missing.yml
        "#},
    );
    let calls_broken = fixture.workflow(
        "calls-broken.yml",
        indoc! {r#"
            on: workflow_call
            jobs:
              nested:
                uses: ./calls-missing.yml
        "#},
    );
    let loads = fixture.workflow(
        "loads.yml",
        indoc! {r#"
            on: workflow_call
            jobs:
              probe:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    fixture.resolve_jobs_to_workflow("./input-type.yml", input_type);
    fixture.resolve_jobs_to_workflow("./calls-missing.yml", calls_missing);
    fixture.resolve_jobs_to_workflow("./calls-broken.yml", calls_broken);
    fixture.resolve_jobs_to_workflow("./loads.yml", loads);
    fixture.resolve_jobs_to_missing_workflow_file("./missing.yml");
    let found = crate::common::findings_with_related_location_texts(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: found
            .iter()
            .filter(|finding| finding.finding.document == "caller.yml")
            .map(|finding| {
                (
                    finding.finding.code.as_str(),
                    finding.finding.text.as_str(),
                    finding.finding.message.as_str(),
                    finding.finding.help.as_deref(),
                    finding.related_location_texts.clone(),
                )
            })
            .collect::<Vec<_>>(),
        expected: [
            (
                "called-workflow-fails-to-load",
                "./input-type.yml",
                "reusable workflow \"./input-type.yml\" has an error that GitHub rejects at load, and GitHub rejects the workflow that calls it",
                Some("check the called workflow file and fix its error"),
                vec![("input-type.yml".to_owned(), "text".to_owned())],
            ),
            (
                "called-workflow-fails-to-load",
                "./calls-missing.yml",
                "reusable workflow \"./calls-missing.yml\" calls \"./missing.yml\", which fails to load, and GitHub rejects the workflow that calls it",
                Some("check the called workflow file and fix its call"),
                vec![("calls-missing.yml".to_owned(), "./missing.yml".to_owned())],
            ),
            (
                "called-workflow-fails-to-load",
                "./calls-broken.yml",
                "reusable workflow \"./calls-broken.yml\" calls \"./calls-missing.yml\", which fails to load, and GitHub rejects the workflow that calls it",
                Some("check the called workflow file and fix its call"),
                vec![(
                    "calls-broken.yml".to_owned(),
                    "./calls-missing.yml".to_owned()
                )],
            ),
        ]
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

/// GitHub run 49587842110 rejected a workflow file with a null `workflow_call` input at load.
#[test]
fn a_call_of_a_workflow_with_a_null_input_is_rejected_at_the_call() {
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
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [(
            "caller.yml",
            "called-workflow-fails-to-load",
            "./reusable.yml"
        )]
    );
}

#[test]
fn a_workflow_that_was_not_found_at_its_reference_has_no_declared_inputs_to_check() {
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

const REUSABLE_WITH_INPUTS_AND_SECRETS: &str = indoc! {r#"
    on:
      workflow_call:
        inputs:
          retry-count:
            type: number
          label-a:
            type: string
          label-b:
            type: string
        secrets:
          deploy_token:
            required: false
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: echo
"#};

fn project_calling_the_reusable_workflow(caller: &str) -> Project {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("caller.yml", caller);
    let reusable = fixture.workflow("reusable.yml", REUSABLE_WITH_INPUTS_AND_SECRETS);
    fixture.resolve_jobs_to_workflow("./reusable.yml", reusable);
    fixture.build()
}

fn caller_passing(with: &str, secrets: &str) -> String {
    formatdoc! {r#"
        on: push
        jobs:
          call:
            uses: ./reusable.yml
            with:
              {with}
            secrets:
              {secrets}
    "#}
}

fn applied_caller_fixes(caller: &str) -> Vec<AppliedFix> {
    applied_fixes(
        "caller.yml",
        caller,
        project_calling_the_reusable_workflow,
        RULE,
    )
}

#[test]
fn an_undeclared_input_or_secret_close_to_one_declared_name_is_renamed() {
    similar_asserts::assert_eq!(
        actual: applied_caller_fixes(&caller_passing("retry_count: 3", "deploy-tokn: x")),
        expected: [
            applied_fix(
                r#"Rename "retry_count" to "retry-count""#,
                FixApplicability::Safe,
                &caller_passing("retry-count: 3", "deploy-tokn: x"),
                &["secret-not-declared-by-workflow"]
            ),
            applied_fix(
                r#"Rename "deploy-tokn" to "deploy_token""#,
                FixApplicability::NeedsReview,
                &caller_passing("retry_count: 3", "deploy_token: x"),
                &["input-not-declared-by-workflow"]
            ),
        ]
    );
}

#[test]
fn two_undeclared_inputs_close_to_one_declared_input_get_renames_that_need_review() {
    let with = |first: &str, second: &str| format!("{first}: 3\n      {second}: 4");
    similar_asserts::assert_eq!(
        actual: applied_caller_fixes(&caller_passing(
            &with("retry_count", "retry-cont"),
            "deploy_token: x"
        )),
        expected: [
            applied_fix(
                r#"Rename "retry_count" to "retry-count""#,
                FixApplicability::NeedsReview,
                &caller_passing(&with("retry-count", "retry-cont"), "deploy_token: x"),
                &["input-not-declared-by-workflow"]
            ),
            applied_fix(
                r#"Rename "retry-cont" to "retry-count""#,
                FixApplicability::NeedsReview,
                &caller_passing(&with("retry_count", "retry-count"), "deploy_token: x"),
                &["input-not-declared-by-workflow"]
            ),
        ]
    );
}

#[test]
fn an_undeclared_input_equally_close_to_two_declared_inputs_gets_no_rename() {
    let caller = caller_passing("label-c: x", "deploy_token: x");
    similar_asserts::assert_eq!(
        actual: texts(&findings(&project_calling_the_reusable_workflow(&caller), RULE)),
        expected: [("caller.yml", "input-not-declared-by-workflow", "label-c")]
    );
    similar_asserts::assert_eq!(actual: applied_caller_fixes(&caller), expected: []);
}

#[test]
fn a_string_expression_for_a_number_input_is_wrapped_in_from_json_after_review() {
    similar_asserts::assert_eq!(
        actual: applied_caller_fixes(&caller_passing(
            "retry-count: ${{ github.run_number }}",
            "deploy_token: x"
        )),
        expected: [applied_fix(
            r#"Write "${{ fromJSON(github.run_number) }}""#,
            FixApplicability::NeedsReview,
            &caller_passing("retry-count: ${{ fromJSON(github.run_number) }}", "deploy_token: x"),
            &[]
        )]
    );
}
