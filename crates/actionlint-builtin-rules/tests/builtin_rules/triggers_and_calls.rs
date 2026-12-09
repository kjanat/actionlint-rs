use crate::common::{texts, workflow_findings};
use indoc::{formatdoc, indoc};

const JOBS: &str = indoc! {r#"
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - run: echo
"#};

fn with_triggers(triggers: &str) -> String {
    format!("{triggers}{JOBS}")
}

#[test]
fn events_reports_the_schema_store_activity_type_and_filter_fixtures() {
    let activity = workflow_findings(
        include_str!("testdata/triggers_and_calls/issue-comment-invalid-type.yaml"),
        "events",
    );
    assert_eq!(
        texts(&activity),
        [("workflow.yml", "activity-type-not-of-event", "opened")]
    );
    assert_eq!(
        activity[0].message,
        "\"opened\" is not an activity type of issue_comment, so GitHub Actions ignores it"
    );
    assert_eq!(
        activity[0].help.as_deref(),
        Some("the types are \"created\", \"edited\", \"deleted\"")
    );
    let filter = workflow_findings(
        include_str!("testdata/triggers_and_calls/image-version-unknown-key.yaml"),
        "events",
    );
    assert_eq!(
        texts(&filter),
        [("workflow.yml", "filter-not-of-event", "tags")]
    );
    assert_eq!(
        filter[0].message,
        "image_version does not support the tags filter, so GitHub Actions ignores it"
    );
}

#[test]
fn events_reads_an_event_written_in_another_case_as_that_event() {
    let findings = workflow_findings(
        indoc! {r#"
            on:
              Issue_Comment:
                types: [opened]
                tags: [v1]
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
        "events",
    );
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "activity-type-not-of-event", "opened"),
            ("workflow.yml", "filter-not-of-event", "tags"),
        ]
    );
}

#[test]
fn events_reports_types_on_an_event_without_types_and_paired_ignore_filters() {
    let findings = workflow_findings(
        &with_triggers(indoc! {r#"
                on:
                  push:
                    types: [created]
                    branches: [main]
                    branches-ignore: [dev]
                  pull_request:
                    paths: [src]
                    paths-ignore: [docs]
                    types: [opened, synchronize]
            "#}),
        "events",
    );
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "activity-type-not-of-event", "created"),
            (
                "workflow.yml",
                "filter-with-its-ignore-filter",
                "branches-ignore"
            ),
            (
                "workflow.yml",
                "filter-with-its-ignore-filter",
                "paths-ignore"
            ),
        ]
    );
    assert_eq!(
        findings[0].message,
        "push has no activity types, so GitHub Actions ignores \"created\""
    );
    assert_eq!(
        findings[1].message,
        "push has both branches and branches-ignore, and GitHub Actions accepts only one of them"
    );
    assert_eq!(
        findings[1].help.as_deref(),
        Some("negate patterns with \"!\" in branches instead")
    );
}

#[test]
fn events_requires_workflows_for_workflow_run() {
    let findings = workflow_findings(
        &with_triggers(indoc! {r#"
            on:
              workflow_run:
                types: [completed]
        "#}),
        "events",
    );
    assert_eq!(
        texts(&findings),
        [(
            "workflow.yml",
            "workflow-run-without-workflows",
            "workflow_run"
        )]
    );
    assert_eq!(
        workflow_findings(&with_triggers("on: workflow_run\n"), "events").len(),
        1
    );
    assert_eq!(
        workflow_findings(
            &with_triggers(indoc! {r#"
                on:
                  workflow_run:
                    workflows: [Build]
            "#}),
            "events"
        ),
        []
    );
}

#[test]
fn an_unreadable_workflow_run_configuration_is_reported_once_by_syntax_check() {
    let cases = [
        (
            indoc! {r#"
                on:
                  workflow_run: x
            "#},
            "x",
            "wrong-value-shape",
            "value is a string, and a mapping is expected here",
        ),
        (
            indoc! {r#"
                on:
                  workflow_run: ${{ fromJSON(vars.CONFIGURATION) }}
            "#},
            "${{ fromJSON(vars.CONFIGURATION) }}",
            "expression-not-allowed",
            "this value cannot contain an expression",
        ),
    ];
    for (triggers, text, code, message) in cases {
        let workflow = with_triggers(triggers);
        let syntax = workflow_findings(&workflow, "syntax-check");
        assert_eq!(texts(&syntax), [("workflow.yml", code, text)], "{triggers}");
        assert_eq!(syntax[0].message, message);
        assert_eq!(workflow_findings(&workflow, "events"), [], "{triggers}");
    }
}

#[test]
fn events_limits_workflow_dispatch_to_twenty_five_inputs() {
    let inputs = |count: usize| {
        (0..count)
            .map(|index| {
                format!(
                    concat!("      input{index}:\n", "        type: string\n",),
                    index = index
                )
            })
            .collect::<String>()
    };
    let findings = workflow_findings(
        &with_triggers(&formatdoc!(
            r#"
                on:
                  workflow_dispatch:
                    inputs:
                {}"#,
            inputs(26)
        )),
        "events",
    );
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].code, "too-many-workflow-dispatch-inputs");
    assert_eq!(
        findings[0].message,
        "workflow_dispatch declares 26 inputs, and GitHub Actions accepts at most 25"
    );
    assert_eq!(findings[0].help, None);
    assert_eq!(
        workflow_findings(
            &with_triggers(&formatdoc!(
                r#"
                    on:
                      workflow_dispatch:
                        inputs:
                    {}"#,
                inputs(25)
            )),
            "events"
        ),
        []
    );
}

#[test]
fn workflow_dispatch_input_reports_the_schema_store_fixtures() {
    let choice = workflow_findings(
        include_str!(
            "testdata/triggers_and_calls/workflow_dispatch-inputs-choice-without-options.yaml"
        ),
        "workflow-dispatch-input",
    );
    assert_eq!(
        texts(&choice),
        [("workflow.yml", "choice-without-options", "choice")]
    );
    assert_eq!(
        choice[0].message,
        "input \"choice\" has type choice and no options to choose from"
    );
    assert_eq!(
        actionlint_builtin_rules::CHOICE_WITHOUT_OPTIONS.default_severity,
        actionlint_diagnostic::Severity::Warning
    );
    let string_default = workflow_findings(
        include_str!(
            "testdata/triggers_and_calls/workflow_dispatch-inputs-string-default-bool.yaml"
        ),
        "workflow-dispatch-input",
    );
    assert_eq!(
        texts(&string_default),
        [("workflow.yml", "default-does-not-match-input-type", "true")]
    );
    assert_eq!(
        string_default[0].message,
        "default of input \"string\" is not a string, the type the input declares, so GitHub Actions passes it as the text \"true\""
    );
    assert_eq!(string_default[0].help, None);
    assert_eq!(
        workflow_findings(
            include_str!("testdata/triggers_and_calls/workflow_dispatch-inputs-bool-default-.yaml"),
            "workflow-dispatch-input"
        ),
        []
    );
}

#[test]
fn workflow_dispatch_input_checks_options_and_typed_defaults() {
    let findings = workflow_findings(
        &with_triggers(indoc! {r#"
                on:
                  workflow_dispatch:
                    inputs:
                      level:
                        type: choice
                        options: [low, high, low]
                        default: medium
                      count:
                        type: number
                        default: many
                      flag:
                        type: boolean
                        default: maybe
                        options: [a]
                      plain:
                        default: text
            "#}),
        "workflow-dispatch-input",
    );
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "duplicate-choice-option", "low"),
            ("workflow.yml", "default-not-among-options", "medium"),
            ("workflow.yml", "default-does-not-match-input-type", "many"),
            ("workflow.yml", "default-does-not-match-input-type", "maybe"),
            ("workflow.yml", "options-without-choice-type", "[a]"),
        ]
    );
}

#[test]
fn a_quoted_boolean_default_fails_only_a_workflow_call_input() {
    let inputs = concat!(
        "    inputs:\n",
        "      flag:\n",
        "        type: boolean\n",
        "        default: 'true'\n",
    );
    let dispatch = workflow_findings(
        &with_triggers(&formatdoc!(
            r#"
            on:
              workflow_dispatch:
            {inputs}"#
        )),
        "workflow-dispatch-input",
    );
    assert_eq!(texts(&dispatch), Vec::<(&str, &str, &str)>::new());
    let call = workflow_findings(
        &with_triggers(&formatdoc!(
            r#"
            on:
              workflow_call:
            {inputs}"#
        )),
        "workflow-call-interface",
    );
    assert_eq!(
        texts(&call),
        [(
            "workflow.yml",
            "default-does-not-match-input-type",
            "'true'"
        )]
    );
}

#[test]
fn workflow_call_interface_checks_defaults() {
    let findings = workflow_findings(
        &with_triggers(indoc! {r#"
                on:
                  workflow_call:
                    inputs:
                      count:
                        type: number
                        default: many
                      flag:
                        type: boolean
                        default: 'TRUE'
                      needed:
                        type: string
                        required: true
                        default: x
                      size:
                        type: number
                        default: 3
            "#}),
        "workflow-call-interface",
    );
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "default-does-not-match-input-type", "many"),
            (
                "workflow.yml",
                "default-does-not-match-input-type",
                "'TRUE'"
            ),
            ("workflow.yml", "default-of-required-input", "x"),
        ]
    );
    assert_eq!(
        findings[0].message,
        "default of input \"count\" must be a number, the type the input declares, and GitHub fails the run that calls this workflow"
    );
}

#[test]
fn reusable_workflow_path_reports_the_schema_store_fixture() {
    let findings = workflow_findings(
        include_str!("testdata/triggers_and_calls/reusable-workflow-uses-has-wrong-filetype.yaml"),
        "reusable-workflow-path",
    );
    assert_eq!(
        texts(&findings),
        [(
            "workflow.yml",
            "reusable-workflow-not-a-yaml-file",
            "./.github/workflows/somefile.exe"
        )]
    );
}

#[test]
fn reusable_workflow_path_requires_the_workflows_directory() {
    let call = |uses: &str| {
        workflow_findings(
            &formatdoc!(
                r#"
                on: push
                jobs:
                  call:
                    uses: {uses}
            "#
            ),
            "reusable-workflow-path",
        )
    };
    assert_eq!(
        texts(&call("owner/repo/workflows/build.yml@v1")),
        [(
            "workflow.yml",
            "reusable-workflow-outside-workflows-directory",
            "owner/repo/workflows/build.yml@v1"
        )]
    );
    assert_eq!(
        call("owner/repo/workflows/build.yml@v1")[0].message,
        "reusable workflow \"owner/repo/workflows/build.yml@v1\" lies outside .github/workflows, and GitHub Actions calls a workflow only from directly in .github/workflows"
    );
    assert_eq!(call("owner/repo/.github/workflows/build.yaml@v1"), []);
}

#[test]
fn a_job_cannot_call_a_container_image_or_a_builtin_name() {
    let call = |uses: &str, rule: &str| {
        workflow_findings(
            &formatdoc!(
                r#"
                on: push
                jobs:
                  call:
                    uses: {uses}
            "#
            ),
            rule,
        )
        .into_iter()
        .map(|finding| (finding.code, finding.text, finding.message, finding.help))
        .collect::<Vec<_>>()
    };
    let help = Some(
        "write owner/repo/.github/workflows/FILE.yml@REF, or ./.github/workflows/FILE.yml for a workflow of this repository"
            .to_owned(),
    );
    assert_eq!(
        call("docker://alpine:3", "reusable-workflow-path"),
        [(
            "job-uses-names-no-workflow".to_owned(),
            "docker://alpine:3".to_owned(),
            "job uses \"docker://alpine:3\" names a container image, and a job calls only a reusable workflow file".to_owned(),
            help
        )]
    );
    assert_eq!(call("builtin:checkout", "reusable-workflow-path"), []);
    assert_eq!(
        call("builtin:checkout", "syntax-check"),
        [(
            "invalid-uses-reference".to_owned(),
            "builtin:checkout".to_owned(),
            "repository reference has no @ref".to_owned(),
            None
        )]
    );
}

#[test]
fn reusable_workflow_path_follows_the_measured_local_reference_forms() {
    let call = |uses: &str| {
        workflow_findings(
            &formatdoc!(
                r#"
                on: push
                jobs:
                  call:
                    uses: {uses}
            "#
            ),
            "reusable-workflow-path",
        )
        .into_iter()
        .map(|finding| (finding.code, finding.message, finding.help))
        .collect::<Vec<_>>()
    };
    let outside = |uses: &str| {
        vec![(
            "reusable-workflow-outside-workflows-directory".to_owned(),
            format!(
                "reusable workflow \"{uses}\" lies outside .github/workflows, so GitHub reads it as a remote reference and rejects the file with \"invalid value workflow reference: no version specified\""
            ),
            Some("move the workflow file directly into .github/workflows".to_owned()),
        )]
    };
    let nested = |uses: &str| {
        vec![(
            "reusable-workflow-outside-workflows-directory".to_owned(),
            format!(
                "reusable workflow \"{uses}\" lies in a subdirectory of .github/workflows, and GitHub Actions calls a workflow only from directly in .github/workflows"
            ),
            Some("move the file up to .github/workflows".to_owned()),
        )]
    };
    let outside_dot = "./crates/actionlint-conformance-testing/probes/github/2026-12-08-go-comparison/probe-called-workflow-outside-workflows-directory.yml";
    let outside_dollar = "$/crates/actionlint-conformance-testing/probes/github/2026-12-08-go-comparison/probe-called-workflow-outside-workflows-directory.yml";
    let cases = [
        ("$/.github/workflows/probe-control-callee.yml", vec![]),
        ("./.github/workflows/probe-inner.yml", vec![]),
        (outside_dot, outside(outside_dot)),
        (outside_dollar, outside(outside_dollar)),
        (
            "./.github/workflows/nested/probe-nested-callee.yml",
            nested("./.github/workflows/nested/probe-nested-callee.yml"),
        ),
        (
            "$/.github/workflows/nested/probe-nested-callee.yml",
            nested("$/.github/workflows/nested/probe-nested-callee.yml"),
        ),
    ];
    for (uses, expected) in cases {
        assert_eq!(call(uses), expected, "{uses}");
    }
}

#[test]
fn an_empty_schedule_and_an_empty_workflows_filter_are_rejected() {
    let findings = workflow_findings(
        indoc! {r#"
            on:
              schedule: []
              workflow_run:
                workflows: []
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
        "events",
    );
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "schedule-without-entries", "schedule: []"),
            ("workflow.yml", "empty-workflows-filter", "workflows: []"),
        ]
    );
    assert_eq!(
        findings[0].message,
        "schedule lists no cron entry, and GitHub Actions rejects an empty schedule"
    );
    assert_eq!(
        findings[1].message,
        "workflows lists no workflow, and GitHub Actions rejects an empty workflows filter"
    );
    assert_eq!(
        workflow_findings(
            indoc! {r#"
                on:
                  schedule:
                    - cron: '0 0 * * *'
                  workflow_run:
                    workflows: [Build]
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#},
            "events",
        ),
        []
    );
    let push = workflow_findings(
        include_str!(
            "../../../actionlint-conformance-testing/probes/github/2026-12-08-go-comparison/probe-empty-workflows-filter-under-push.yml"
        ),
        "events",
    );
    assert_eq!(
        push.iter()
            .map(|finding| finding.code.as_str())
            .collect::<Vec<_>>(),
        ["filter-not-of-event"]
    );
}

#[test]
fn workflow_call_input_defaults_that_read_unset_inputs_or_yield_the_wrong_type() {
    let workflow =
        include_str!("testdata/triggers_and_calls/workflow_call-input-defaults-read-inputs.yml");
    let unset = workflow_findings(workflow, "workflow-call-interface");
    assert_eq!(
        texts(&unset),
        [
            ("workflow.yml", "default-reads-unset-input", "inputs.input2"),
            ("workflow.yml", "default-reads-unset-input", "inputs.input3"),
            (
                "workflow.yml",
                "default-reads-unset-input",
                "inputs['INPUT9']"
            ),
        ]
    );
    assert_eq!(
        unset[0].message,
        "the default of input \"input1\" reads input \"input2\", which is declared after it, and GitHub gives an empty value there"
    );
    assert_eq!(
        unset[1].message,
        "the default of input \"input3\" reads the input itself, and GitHub gives an empty value there"
    );
    let typed: Vec<(String, String)> = workflow_findings(workflow, "expression-type")
        .into_iter()
        .filter(|finding| finding.code == "result-type")
        .map(|finding| (finding.text, finding.message))
        .collect();
    assert_eq!(
        typed,
        [
            (
                "${{ inputs.input1 }}".to_owned(),
                "the default of a boolean input yields a value of type string here, and GitHub fails the run that calls this workflow".to_owned()
            ),
            (
                "${{ inputs.input1 }}".to_owned(),
                "the default of a number input yields a value of type string here, and GitHub fails the run that calls this workflow".to_owned()
            ),
        ]
    );
}
