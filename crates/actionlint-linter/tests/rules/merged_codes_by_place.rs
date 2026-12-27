use crate::common::FindingVerdict;
use crate::common::ProjectFixture;
use crate::common::file_on_github;
use crate::common::finding_verdicts;
use actionlint_diagnostics::ReportedText;
use actionlint_diagnostics::Severity;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::EvaluationPoint;
use actionlint_project_model::ProjectBuilder;
use actionlint_workflow_documents::model::DocumentKind;
use indoc::formatdoc;
use indoc::indoc;

fn verdicts(
    rule: &str,
    code: &str,
    workflow: Option<&str>,
    manifest: Option<&str>,
) -> Vec<FindingVerdict> {
    let mut fixture = ProjectFixture::new();
    if let Some(workflow) = workflow {
        fixture.workflow(".github/workflows/ci.yml", workflow);
    }
    if let Some(manifest) = manifest {
        fixture.manifest("action.yml", manifest);
    }
    finding_verdicts(&fixture.build(), rule)
        .into_iter()
        .filter(|verdict| verdict.code == code)
        .collect()
}

fn rejected(code: &str, text: &str, evaluation_point: EvaluationPoint) -> FindingVerdict {
    FindingVerdict {
        code: code.to_owned(),
        text: text.to_owned(),
        severity: Severity::Error,
        reported_text: None,
        evaluation_point: Some(evaluation_point),
    }
}

fn ignored(code: &str, text: &str) -> FindingVerdict {
    FindingVerdict {
        code: code.to_owned(),
        text: text.to_owned(),
        severity: Severity::Warning,
        reported_text: Some(ReportedText::WithoutEffect),
        evaluation_point: None,
    }
}

fn accepted(code: &str, text: &str, severity: Severity) -> FindingVerdict {
    FindingVerdict {
        code: code.to_owned(),
        text: text.to_owned(),
        severity,
        reported_text: None,
        evaluation_point: None,
    }
}

#[test]
fn an_unknown_key_is_rejected_at_workflow_load_ignored_under_an_event_and_rejected_at_action_load()
{
    similar_asserts::assert_eq!(
        actual: verdicts(
            "syntax-check",
            "unknown-key",
            Some(indoc! {r#"
                on:
                  push:
                    branch: [main]
                colour: red
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo test
            "#}),
            Some(indoc! {r#"
                name: n
                description: d
                runs:
                  using: composite
                  timeout: 5
                  steps:
                    - run: echo test
                      shell: bash
            "#}),
        ),
        expected: [
            ignored("unknown-key", "branch"),
            rejected("unknown-key", "colour", EvaluationPoint::WorkflowLoad),
            rejected("unknown-key", "timeout", EvaluationPoint::ActionLoadAtTheUsingStep),
        ]
    );
}

#[test]
fn a_second_yaml_document_is_ignored_in_a_workflow_and_rejected_at_action_load() {
    similar_asserts::assert_eq!(
        actual: verdicts(
            "syntax-check",
            "additional-yaml-document",
            Some(indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo test
                ---
                name: second
            "#}),
            Some(indoc! {r#"
                name: n
                description: d
                runs:
                  using: composite
                  steps:
                    - run: echo test
                      shell: bash
                ---
                name: second
            "#}),
        ),
        expected: [
            ignored("additional-yaml-document", "---"),
            rejected("additional-yaml-document", "---", EvaluationPoint::ActionLoadAtTheUsingStep),
        ]
    );
}

#[test]
fn a_structure_defect_is_rejected_at_workflow_load_and_at_action_load() {
    let workflow = indoc! {r#"
        on: push
        concurrency:
          group: g
          queue: sometimes
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: ''
              - run: echo test
                env:
                  ${{ insert }}:
                    A: b
          shape:
            runs-on: ubuntu-latest
            steps: run
    "#};
    let manifest = indoc! {r#"
        name: n
        description: d
        inputs:
          who: null
        runs:
          using: composite
          steps:
            - uses: ''
            - run: echo test
              shell: bash
              env:
                ${{ insert }}:
                  A: b
    "#};
    let verdicts_of = |code| verdicts("syntax-check", code, Some(workflow), Some(manifest));
    let manifest_with_an_unknown_runtime = indoc! {r#"
        name: n
        description: d
        runs:
          using: python3
          main: main.py
    "#};
    similar_asserts::assert_eq!(
        actual: [
            verdicts(
                "syntax-check",
                "disallowed-value",
                Some(workflow),
                Some(manifest_with_an_unknown_runtime)
            ),
            verdicts_of("invalid-uses-reference"),
            verdicts_of("inserted-collection-not-expected"),
            verdicts_of("wrong-value-shape"),
        ],
        expected: [
            vec![
                rejected("disallowed-value", "sometimes", EvaluationPoint::WorkflowLoad),
                rejected(
                    "disallowed-value",
                    "python3",
                    EvaluationPoint::ActionLoadAtTheUsingStep
                ),
            ],
            vec![
                rejected("invalid-uses-reference", "''", EvaluationPoint::WorkflowLoad),
                rejected(
                    "invalid-uses-reference",
                    "''",
                    EvaluationPoint::ActionLoadAtTheUsingStep
                ),
            ],
            vec![
                rejected(
                    "inserted-collection-not-expected",
                    "A: b",
                    EvaluationPoint::WorkflowLoad
                ),
                rejected(
                    "inserted-collection-not-expected",
                    "A: b",
                    EvaluationPoint::ActionLoadAtTheUsingStep
                ),
            ],
            vec![
                rejected("wrong-value-shape", "run", EvaluationPoint::WorkflowLoad),
                rejected(
                    "wrong-value-shape",
                    "null",
                    EvaluationPoint::ActionLoadAtTheUsingStep
                ),
            ],
        ]
    );
}

#[test]
fn an_empty_file_and_a_yaml_anchor_are_rejected_at_workflow_load_and_at_action_load() {
    similar_asserts::assert_eq!(
        actual: [
            verdicts("syntax-check", "no-yaml-document", Some("# empty\n"), Some("# empty\n")),
            verdicts(
                "syntax-check",
                "file-dialect-violation",
                Some(indoc! {r#"
                    on: push
                    defaults:
                      run:
                        <<: { shell: bash }
                    jobs:
                      test:
                        runs-on: ubuntu-latest
                        steps:
                          - run: echo test
                "#}),
                Some(indoc! {r#"
                    name: n
                    description: d
                    runs:
                      using: composite
                      steps:
                        - &first
                          run: echo test
                          shell: bash
                "#}),
            ),
        ],
        expected: [
            vec![
                rejected("no-yaml-document", "", EvaluationPoint::WorkflowLoad),
                rejected("no-yaml-document", "", EvaluationPoint::ActionLoadAtTheUsingStep),
            ],
            vec![
                rejected("file-dialect-violation", "<<", EvaluationPoint::WorkflowLoad),
                rejected(
                    "file-dialect-violation",
                    "&first",
                    EvaluationPoint::ActionLoadAtTheUsingStep
                ),
            ],
        ]
    );
}

#[test]
fn a_result_type_is_rejected_where_github_evaluates_its_field_and_ignored_in_a_step_timeout() {
    similar_asserts::assert_eq!(
        actual: verdicts(
            "expression-type",
            "result-type",
            Some(indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    timeout-minutes: ${{ github.sha }}
                    env: ${{ github.sha }}
                    steps:
                      - run: echo test
                        timeout-minutes: ${{ github.ref }}
                      - uses: octo/action@v1
                        with: ${{ github.ref_name }}
            "#}),
            Some(indoc! {r#"
                name: n
                description: d
                runs:
                  using: composite
                  steps:
                    - run: echo test
                      shell: bash
                      env: ${{ github.sha }}
            "#}),
        ),
        expected: [
            rejected(
                "result-type",
                "${{ github.sha }}",
                EvaluationPoint::WorkflowLoad
            ),
            rejected("result-type", "${{ github.sha }}", EvaluationPoint::JobSetUp),
            ignored("result-type", "${{ github.ref }}"),
            rejected("result-type", "${{ github.ref_name }}", EvaluationPoint::StepRun),
            rejected(
                "result-type",
                "${{ github.sha }}",
                EvaluationPoint::StepEnvironmentOrCondition
            ),
        ]
    );
}

#[test]
fn a_step_that_uses_a_workflow_file_is_rejected_at_workflow_load_and_at_job_set_up_in_an_action() {
    similar_asserts::assert_eq!(
        actual: verdicts(
            "uses-reference",
            "step-uses-names-a-workflow-file",
            Some(indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: octo/flows/.github/workflows/called.yml@v1
            "#}),
            Some(indoc! {r#"
                name: n
                description: d
                runs:
                  using: composite
                  steps:
                    - uses: octo/flows/.github/workflows/called.yml@v1
            "#}),
        ),
        expected: [
            rejected(
                "step-uses-names-a-workflow-file",
                "octo/flows/.github/workflows/called.yml@v1",
                EvaluationPoint::WorkflowLoad
            ),
            rejected(
                "step-uses-names-a-workflow-file",
                "octo/flows/.github/workflows/called.yml@v1",
                EvaluationPoint::JobSetUp
            ),
        ]
    );
}

#[test]
fn a_job_container_and_a_service_without_an_image_are_rejected_at_workflow_load() {
    similar_asserts::assert_eq!(
        actual: verdicts(
            "container-image",
            "container-without-image",
            Some(indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    container:
                      options: --cpus 1
                    services:
                      database:
                        options: --cpus 1
                    steps:
                      - run: echo test
            "#}),
            None,
        ),
        expected: [
            rejected(
                "container-without-image",
                "options: --cpus 1",
                EvaluationPoint::WorkflowLoad
            ),
            rejected(
                "container-without-image",
                "options: --cpus 1",
                EvaluationPoint::WorkflowLoad
            ),
        ]
    );
}

#[test]
fn queue_max_with_cancel_in_progress_is_rejected_at_workflow_load_as_text_and_from_an_expression() {
    similar_asserts::assert_eq!(
        actual: verdicts(
            "concurrency-group",
            "queue-maximum-with-cancel-in-progress",
            Some(indoc! {r#"
                on: push
                concurrency:
                  group: g
                  queue: max
                  cancel-in-progress: true
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    concurrency:
                      group: h
                      queue: max
                      cancel-in-progress: ${{ true }}
                    steps:
                      - run: echo test
            "#}),
            None,
        ),
        expected: [
            rejected(
                "queue-maximum-with-cancel-in-progress",
                "max",
                EvaluationPoint::WorkflowLoad
            ),
            rejected(
                "queue-maximum-with-cancel-in-progress",
                "${{ true }}",
                EvaluationPoint::WorkflowLoad
            ),
        ]
    );
}

#[test]
fn a_workspace_path_is_information_in_a_workflow_and_a_warning_in_an_action() {
    similar_asserts::assert_eq!(
        actual: verdicts(
            "workspace-relative-uses",
            "workspace-path-without-a-known-checkout",
            Some(indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo test
                      - uses: ./inner
            "#}),
            Some(indoc! {r#"
                name: n
                description: d
                runs:
                  using: composite
                  steps:
                    - uses: ./inner
            "#}),
        ),
        expected: [
            accepted(
                "workspace-path-without-a-known-checkout",
                "./inner",
                Severity::Information
            ),
            accepted(
                "workspace-path-without-a-known-checkout",
                "./inner",
                Severity::Warning
            ),
        ]
    );
}

#[test]
fn a_registry_image_without_the_docker_prefix_is_accepted_locally_and_rejected_in_a_remote_action()
{
    let manifest = indoc! {r#"
        name: n
        description: d
        runs:
          using: docker
          image: alpine:3
    "#};
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "action.yml",
            manifest,
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    builder
        .add_remote_document(
            &file_on_github("octo/image", "action.yml", "v1"),
            manifest,
            DocumentKind::ActionManifest,
            DocumentRole::ActionReferencedByUses,
        )
        .unwrap();
    similar_asserts::assert_eq!(
        actual: finding_verdicts(&builder.build(), "syntax-check"),
        expected: [
            accepted(
                "container-image-without-docker-prefix",
                "alpine:3",
                Severity::Warning
            ),
            rejected(
                "container-image-without-docker-prefix",
                "alpine:3",
                EvaluationPoint::StepRun
            ),
        ]
    );
}

#[test]
fn a_template_nested_past_the_runner_limit_is_rejected_at_workflow_load_and_at_action_load() {
    let nested = |depth: usize| format!("{}x{}", "[".repeat(depth), "]".repeat(depth));
    let workflow = formatdoc! {r#"
        on: push
        env:
          NESTED: {nested}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo test
    "#, nested = nested(60)};
    let manifest = formatdoc! {r#"
        name: n
        description: d
        inputs:
          who:
            default: {nested}
        runs:
          using: composite
          steps:
            - run: echo test
              shell: bash
    "#, nested = nested(110)};
    let verdicts: Vec<(Severity, Option<ReportedText>, Option<EvaluationPoint>)> = verdicts(
        "syntax-check",
        "template-limit-exceeded",
        Some(&workflow),
        Some(&manifest),
    )
    .into_iter()
    .map(|verdict| {
        (
            verdict.severity,
            verdict.reported_text,
            verdict.evaluation_point,
        )
    })
    .collect();
    similar_asserts::assert_eq!(
        actual: verdicts,
        expected: [
            (Severity::Error, None, Some(EvaluationPoint::WorkflowLoad)),
            (
                Severity::Error,
                None,
                Some(EvaluationPoint::ActionLoadAtTheUsingStep)
            ),
        ]
    );
}
