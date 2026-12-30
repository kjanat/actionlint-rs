use crate::common::AppliedFix;
use crate::common::Finding;
use crate::common::ProjectFixture;
use crate::common::applied_fix;
use crate::common::applied_fixes;
use crate::common::findings;
use crate::common::texts;
use actionlint_diagnostics::FixApplicability;
use actionlint_semantic::Project;
use indoc::formatdoc;
use indoc::indoc;

const RULE: &str = "workflow-call";

const SUPPLY_UNDER_WITH: Option<&str> = None;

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
                "workflow \"./workflows/reusable.yaml\" needs input \"required1\"",
                SUPPLY_UNDER_WITH
            ),
            (
                "workflows/test.yaml",
                "required-secret-not-supplied",
                "./workflows/reusable.yaml",
                "workflow \"./workflows/reusable.yaml\" needs secret \"required1\"",
                Some(r#"add required1 under secrets, or pass every secret with "secrets: inherit""#)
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
                "workflow \"./reusable/upper.yaml\" needs input \"MY_INPUT_2\"",
                SUPPLY_UNDER_WITH
            ),
            (
                "workflows/missing.yaml",
                "required-secret-not-supplied",
                "./reusable/upper.yaml",
                "workflow \"./reusable/upper.yaml\" needs secret \"MY_SECRET_2\"",
                Some(r#"add MY_SECRET_2 under secrets, or pass every secret with "secrets: inherit""#)
            ),
            (
                "workflows/undefined.yaml",
                "input-not-declared-by-workflow",
                "MY_INPUT_3",
                "workflow \"./reusable/upper.yaml\" has no input \"MY_INPUT_3\"",
                Some("it declares \"MY_INPUT_1\", \"MY_INPUT_2\"")
            ),
            (
                "workflows/undefined.yaml",
                "secret-not-declared-by-workflow",
                "MY_SECRET_3",
                "workflow \"./reusable/upper.yaml\" has no secret \"MY_SECRET_3\"",
                Some("it declares \"MY_SECRET_1\", \"MY_SECRET_2\"")
            ),
            (
                "workflows/undefined.yaml",
                "input-not-declared-by-workflow",
                "MY_INPUT_3",
                "workflow \"./reusable/lower.yaml\" has no input \"MY_INPUT_3\"",
                Some("it declares \"my_input_1\", \"my_input_2\"")
            ),
            (
                "workflows/undefined.yaml",
                "secret-not-declared-by-workflow",
                "MY_SECRET_3",
                "workflow \"./reusable/lower.yaml\" has no secret \"MY_SECRET_3\"",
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
                "workflow \"./workflows/reusable.yaml\" has no input \"aaa\"",
                Some("it declares \"foo\"")
            ),
            (
                "workflows/test.yaml",
                "secret-not-declared-by-workflow",
                "bbb",
                "workflow \"./workflows/reusable.yaml\" has no secret \"bbb\"",
                Some("it declares \"piyo\"")
            ),
            (
                "workflows/test.yaml",
                "input-not-declared-by-workflow",
                "input1",
                "workflow \"./workflows/empty_reusable.yaml\" has no input \"input1\"",
                Some("it declares no inputs")
            ),
            (
                "workflows/test.yaml",
                "secret-not-declared-by-workflow",
                "secret1",
                "workflow \"./workflows/empty_reusable.yaml\" has no secret \"secret1\"",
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
                "called-workflow-fails-to-load",
                "./.github/workflows/reusable.yaml",
                r#"workflow "./.github/workflows/reusable.yaml" can't start"#,
                None
            ),
            (
                "workflows/test.yaml",
                "required-input-not-supplied",
                "./.github/workflows/reusable.yaml",
                format!("workflow {reusable} needs input \"name\"").as_str(),
                SUPPLY_UNDER_WITH
            ),
            (
                "workflows/test.yaml",
                "required-secret-not-supplied",
                "./.github/workflows/reusable.yaml",
                format!("workflow {reusable} needs secret \"password\"").as_str(),
                Some(r#"add password under secrets, or pass every secret with "secrets: inherit""#)
            ),
            (
                "workflows/test.yaml",
                "input-not-declared-by-workflow",
                "user",
                format!("workflow {reusable} has no input \"user\"").as_str(),
                Some("it declares \"id\", \"message\", \"name\"")
            ),
            (
                "workflows/test.yaml",
                "secret-not-declared-by-workflow",
                "credentials",
                format!("workflow {reusable} has no secret \"credentials\"")
                    .as_str(),
                Some("it declares \"password\"")
            ),
            (
                "workflows/test.yaml",
                "called-workflow-fails-to-load",
                "./.github/workflows/reusable.yaml",
                r#"workflow "./.github/workflows/reusable.yaml" can't start"#,
                None
            ),
            (
                "workflows/test.yaml",
                "input-value-does-not-match-input-type",
                "true",
                "input \"id\" must be a number, this is \"true\"",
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
            "workflow \"./reusable.yml\" needs input \"defaulted\"",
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
        expected: "workflow \"./push.yml\" has no workflow_call trigger"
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
                "workflow \"./broken.yml\" can't start",
                None,
                vec![("broken.yml".to_owned(), "{".to_owned())],
            ),
            (
                "called-file-holds-no-workflow",
                "./empty.yml",
                "\"./empty.yml\" isn't a workflow",
                Some("it needs an on.workflow_call trigger and jobs"),
                vec![],
            ),
        ]
    );
}

type FindingWithRelatedTexts<'finding> = (
    &'finding str,
    &'finding str,
    &'finding str,
    Option<&'finding str>,
    Vec<(String, String)>,
);

fn caller_findings_with_related_texts<'finding>(
    found: &'finding [crate::common::FindingWithRelatedLocationTexts],
    caller: &str,
) -> Vec<FindingWithRelatedTexts<'finding>> {
    found
        .iter()
        .filter(|finding| finding.finding.document == caller)
        .map(|finding| {
            (
                finding.finding.code.as_str(),
                finding.finding.text.as_str(),
                finding.finding.message.as_str(),
                finding.finding.help.as_deref(),
                finding.related_location_texts.clone(),
            )
        })
        .collect()
}

fn related(document: &str, text: &str) -> Vec<(String, String)> {
    vec![(document.to_owned(), text.to_owned())]
}

/// GitHub rejects the caller at the line of `uses` when it fails to load the called file: runs
/// 49587896510 and 49587896691.
#[test]
fn a_call_of_a_workflow_that_github_fails_to_load_is_rejected_at_the_call() {
    let mut fixture = ProjectFixture::new();
    let caller = ".github/workflows/caller.yml";
    fixture.workflow(
        caller,
        indoc! {r#"
            on: push
            jobs:
              unknown-input-type:
                uses: ./.github/workflows/input-type.yml
              calls-a-missing-file:
                uses: ./.github/workflows/calls-missing.yml
              calls-a-broken-file:
                uses: ./.github/workflows/calls-broken.yml
              loads:
                uses: ./.github/workflows/loads.yml
        "#},
    );
    let input_type = fixture.workflow(
        ".github/workflows/input-type.yml",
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
        ".github/workflows/calls-missing.yml",
        indoc! {r#"
            on: workflow_call
            jobs:
              nested:
                uses: ./.github/workflows/missing.yml
        "#},
    );
    let calls_broken = fixture.workflow(
        ".github/workflows/calls-broken.yml",
        indoc! {r#"
            on: workflow_call
            jobs:
              nested:
                uses: ./.github/workflows/calls-missing.yml
        "#},
    );
    let loads = fixture.workflow(
        ".github/workflows/loads.yml",
        indoc! {r#"
            on: workflow_call
            jobs:
              probe:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    fixture.resolve_jobs_to_workflow("./.github/workflows/input-type.yml", input_type);
    fixture.resolve_jobs_to_workflow("./.github/workflows/calls-missing.yml", calls_missing);
    fixture.resolve_jobs_to_workflow("./.github/workflows/calls-broken.yml", calls_broken);
    fixture.resolve_jobs_to_workflow("./.github/workflows/loads.yml", loads);
    fixture.resolve_jobs_to_missing_workflow_file("./.github/workflows/missing.yml");
    let found = crate::common::findings_with_related_location_texts(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: caller_findings_with_related_texts(&found, caller),
        expected: [
            (
                "called-workflow-fails-to-load",
                "./.github/workflows/input-type.yml",
                r#"workflow "./.github/workflows/input-type.yml" can't start"#,
                None,
                related(".github/workflows/input-type.yml", "text"),
            ),
            (
                "called-workflow-fails-to-load",
                "./.github/workflows/calls-missing.yml",
                r#"workflow "./.github/workflows/calls-missing.yml" can't start"#,
                None,
                related(".github/workflows/calls-missing.yml", "./.github/workflows/missing.yml"),
            ),
            (
                "called-workflow-fails-to-load",
                "./.github/workflows/calls-broken.yml",
                r#"workflow "./.github/workflows/calls-broken.yml" can't start"#,
                None,
                related(".github/workflows/calls-missing.yml", "./.github/workflows/missing.yml"),
            ),
        ]
    );
}

#[test]
fn a_call_of_a_workflow_that_another_rule_rejects_at_load_is_rejected_at_the_call() {
    let mut fixture = ProjectFixture::new();
    let caller = ".github/workflows/ci.yml";
    fixture.workflow(
        caller,
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              needs-cycle:
                uses: ./.github/workflows/needs-cycle.yml
              expression-syntax:
                uses: ./.github/workflows/expression-syntax.yml
        "#},
    );
    let needs_cycle = fixture.workflow(
        ".github/workflows/needs-cycle.yml",
        indoc! {r#"
            on: workflow_call
            permissions: {}
            jobs:
              a:
                needs: b
                runs-on: ubuntu-latest
                steps:
                  - run: echo
              b:
                needs: a
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    let expression_syntax = fixture.workflow(
        ".github/workflows/expression-syntax.yml",
        indoc! {r#"
            on: workflow_call
            permissions: {}
            jobs:
              a:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ${{ github.sha & 1 }}
        "#},
    );
    fixture.resolve_jobs_to_workflow("./.github/workflows/needs-cycle.yml", needs_cycle);
    fixture.resolve_jobs_to_workflow(
        "./.github/workflows/expression-syntax.yml",
        expression_syntax,
    );
    let found = crate::common::findings_with_related_location_texts(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: caller_findings_with_related_texts(&found, caller),
        expected: [
            (
                "called-workflow-fails-to-load",
                "./.github/workflows/needs-cycle.yml",
                r#"workflow "./.github/workflows/needs-cycle.yml" can't start"#,
                None,
                related(
                    ".github/workflows/needs-cycle.yml",
                    indoc! {r#"
                        a:
                            needs: b
                            runs-on: ubuntu-latest
                            steps:
                              - run: echo
                          b:
                            needs: a
                            runs-on: ubuntu-latest
                            steps:
                              - run: echo
                    "#}
                    .trim_end()
                ),
            ),
            (
                "called-workflow-fails-to-load",
                "./.github/workflows/expression-syntax.yml",
                r#"workflow "./.github/workflows/expression-syntax.yml" can't start"#,
                None,
                related(".github/workflows/expression-syntax.yml", "&"),
            ),
        ]
    );
}

#[test]
fn a_called_workflow_beyond_the_yaml_nesting_limit_of_this_linter_has_no_yaml_syntax_error() {
    let mut fixture = ProjectFixture::new();
    let caller = ".github/workflows/ci.yml";
    fixture.workflow(
        caller,
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              deep:
                uses: ./.github/workflows/deep.yml
              calls-deep:
                uses: ./.github/workflows/calls-deep.yml
        "#},
    );
    let deep = fixture.workflow(
        ".github/workflows/deep.yml",
        &formatdoc!(
            r#"
                on: workflow_call
                permissions: {{}}
                env: {}1{}
                jobs:
                  a:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#,
            "[".repeat(300),
            "]".repeat(300)
        ),
    );
    let calls_deep = fixture.workflow(
        ".github/workflows/calls-deep.yml",
        indoc! {r#"
            on: workflow_call
            permissions: {}
            jobs:
              nested:
                uses: ./.github/workflows/deep.yml
        "#},
    );
    fixture.resolve_jobs_to_workflow("./.github/workflows/deep.yml", deep);
    fixture.resolve_jobs_to_workflow("./.github/workflows/calls-deep.yml", calls_deep);
    let found = crate::common::findings_with_related_location_texts(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: caller_findings_with_related_texts(&found, caller)
            .into_iter()
            .map(|(code, text, ..)| (code, text))
            .collect::<Vec<_>>(),
        expected: [
            ("called-workflow-fails-to-load", "./.github/workflows/deep.yml"),
            ("called-workflow-fails-to-load", "./.github/workflows/calls-deep.yml"),
        ]
    );
}

#[test]
fn a_call_of_a_workflow_whose_alias_is_recursive_is_rejected_as_a_file_that_fails_to_load() {
    let mut fixture = ProjectFixture::new();
    let caller = ".github/workflows/ci.yml";
    fixture.workflow(
        caller,
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              call:
                uses: ./.github/workflows/called.yml
        "#},
    );
    let called = fixture.workflow(
        ".github/workflows/called.yml",
        indoc! {r#"
            on: workflow_call
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                env: &e [*e]
                steps:
                  - run: echo
        "#},
    );
    fixture.resolve_jobs_to_workflow("./.github/workflows/called.yml", called);
    let found = crate::common::findings_with_related_location_texts(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: caller_findings_with_related_texts(&found, caller),
        expected: [(
            "called-workflow-fails-to-load",
            "./.github/workflows/called.yml",
            r#"workflow "./.github/workflows/called.yml" can't start"#,
            None,
            related(".github/workflows/called.yml", "*e"),
        )]
    );
}

/// GitHub loads a workflow whose `${{ insert }}` repeats a key, and fails the run at startup.
/// The call still reads the inputs that the called workflow declares.
#[test]
fn a_call_of_a_workflow_that_fails_only_at_startup_loads_and_reports_an_undeclared_input() {
    let mut fixture = ProjectFixture::new();
    let caller = ".github/workflows/ci.yml";
    fixture.workflow(
        caller,
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              call:
                uses: ./.github/workflows/called.yml
                with:
                  undeclared: x
        "#},
    );
    let called = fixture.workflow(
        ".github/workflows/called.yml",
        indoc! {r#"
            on: workflow_call
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                strategy:
                  matrix:
                    os: [literal]
                    ${{ insert }}:
                      os: [inserted]
                steps:
                  - run: echo
        "#},
    );
    fixture.resolve_jobs_to_workflow("./.github/workflows/called.yml", called);
    let found = crate::common::findings_with_related_location_texts(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: caller_findings_with_related_texts(&found, caller),
        expected: [(
            "input-not-declared-by-workflow",
            "undeclared",
            "workflow \"./.github/workflows/called.yml\" has no input \"undeclared\"",
            Some("it declares no inputs"),
            vec![],
        )]
    );
}

/// GitHub loads a called workflow whose input default has another type than the input, and fails
/// the run that calls it at startup.
///
/// ```yaml
/// inputs:
///   qty:
///     type: number
///     default: '5'
/// ```
#[test]
fn a_call_of_a_workflow_with_a_default_of_another_type_than_its_input_is_not_a_load_failure() {
    let mut fixture = ProjectFixture::new();
    let caller = ".github/workflows/ci.yml";
    fixture.workflow(
        caller,
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              call:
                uses: ./.github/workflows/called.yml
        "#},
    );
    let called = fixture.workflow(
        ".github/workflows/called.yml",
        indoc! {r#"
            on:
              workflow_call:
                inputs:
                  qty:
                    type: number
                    default: '5'
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    fixture.resolve_jobs_to_workflow("./.github/workflows/called.yml", called);
    let found = crate::common::findings_with_related_location_texts(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: caller_findings_with_related_texts(&found, caller),
        expected: []
    );
}

/// GitHub loads a called workflow whose boolean input default reads a string input, and fails the
/// run that calls it before any job runs.
#[test]
fn a_call_of_a_workflow_whose_input_default_has_a_result_of_another_type_is_not_a_load_failure() {
    let caller = ".github/workflows/probe-boolean-input-default-from-a-string-input.yml";
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        caller,
        include_str!(
            "../../../../tests/actionlint-conformance/probes/github/2026-12-08-input-default-order/probe-boolean-input-default-from-a-string-input.yml"
        ),
    );
    let called = fixture.workflow(
        ".github/workflows/probe-boolean-input-default-from-a-string-input-callee.yml",
        include_str!(
            "../../../../tests/actionlint-conformance/probes/github/2026-12-08-input-default-order/probe-boolean-input-default-from-a-string-input-callee.yml"
        ),
    );
    fixture.resolve_jobs_to_workflow(
        "./.github/workflows/probe-boolean-input-default-from-a-string-input-callee.yml",
        called,
    );
    let project = fixture.build();
    similar_asserts::assert_eq!(
        actual: (
            texts(&findings(&project, "expression-type")),
            caller_findings_with_related_texts(
                &crate::common::findings_with_related_location_texts(&project, RULE),
                caller
            ),
        ),
        expected: (
            vec![(
                ".github/workflows/probe-boolean-input-default-from-a-string-input-callee.yml",
                "input-default-result-type",
                "${{ inputs.text }}"
            )],
            vec![],
        )
    );
}

#[test]
fn a_call_of_a_workflow_that_fails_to_load_still_reports_an_undeclared_input() {
    let mut fixture = ProjectFixture::new();
    let caller = ".github/workflows/ci.yml";
    fixture.workflow(
        caller,
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              call:
                uses: ./.github/workflows/called.yml
                with:
                  undeclared: x
        "#},
    );
    let called = fixture.workflow(
        ".github/workflows/called.yml",
        indoc! {r#"
            on: workflow_call
            permissions: {}
            jobs:
              a:
                needs: a
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    fixture.resolve_jobs_to_workflow("./.github/workflows/called.yml", called);
    let found = crate::common::findings_with_related_location_texts(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: caller_findings_with_related_texts(&found, caller)
            .into_iter()
            .map(|(code, text, ..)| (code, text))
            .collect::<Vec<_>>(),
        expected: [
            ("called-workflow-fails-to-load", "./.github/workflows/called.yml"),
            ("input-not-declared-by-workflow", "undeclared"),
        ]
    );
}

/// GitHub run 50150877100 started a call with 400 nines for a `number` input, and the called job
/// never ran a step.
#[test]
fn a_plain_number_past_the_range_of_a_double_for_a_number_input_hangs_the_called_job() {
    let nines = "9".repeat(400);
    let caller = formatdoc! {r#"
        on: push
        jobs:
          call:
            uses: ./reusable.yml
            with:
              large: {nines}
              negative: -{nines}
              infinity: .inf
              largest: 1.7976931348623157e308
    "#};
    let findings = findings_for_call(
        &caller,
        indoc! {r#"
            on:
              workflow_call:
                inputs:
                  large:
                    type: number
                  negative:
                    type: number
                  infinity:
                    type: number
                  largest:
                    type: number
            jobs:
              a:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    let negative = format!("-{nines}");
    similar_asserts::assert_eq!(
        actual: found(&findings),
        expected: [
            (
                "caller.yml",
                "number-input-value-past-the-range-of-a-double",
                nines.as_str(),
                "input \"large\" gets a number that is too big, so the called job never starts its steps",
                None
            ),
            (
                "caller.yml",
                "number-input-value-past-the-range-of-a-double",
                negative.as_str(),
                "input \"negative\" gets a number that is too big, so the called job never starts its steps",
                None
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
                "input \"count\" must be a number, this is \"null\"",
                None
            ),
            (
                "caller.yml",
                "input-value-does-not-match-input-type",
                "",
                "input \"verbose\" must be true or false",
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
                uses: octo/repo/.github/workflows/gone.yml@v1
                with:
                  anything: x
        "#},
    );
    fixture.record_unavailable(
        "octo/repo/.github/workflows/gone.yml@v1",
        &actionlint_semantic::ReferenceUnavailability::WorkflowFileMissing,
    );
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
