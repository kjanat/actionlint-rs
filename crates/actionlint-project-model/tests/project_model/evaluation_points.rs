use actionlint_diagnostics::GithubRejection;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::EvaluationPoint;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::evaluation_point;
use actionlint_workflow_documents::model::DocumentKind;
use indoc::indoc;

const WORKFLOW: &str = indoc! {r#"
    on:
      workflow_call:
        outputs:
          out:
            value: ${{ jobs.build.outputs.out }}
    env:
      WORKFLOW_VARIABLE: workflow-env
    defaults:
      run:
        shell: defaults-shell
    jobs:
      build:
        if: job-condition
        runs-on: runner-label
        env:
          JOB_VARIABLE: job-env
        container: job-container
        steps:
          - if: step-condition
            env:
              STEP_VARIABLE: step-env
            run: step-script
            shell: step-shell
          - uses: octo/download@v1
          - uses: docker://alpine:download
          - uses: ./local-action
          - uses: $/self-action
      call:
        uses: octo/flows/.github/workflows/called.yml@v1
        with:
          input: called-input
"#};

const MANIFEST: &str = indoc! {r#"
    name: n
    description: d
    inputs:
      who:
        default: input-default
    runs:
      using: composite
      steps:
        - if: inner-condition
          env:
            INNER_VARIABLE: inner-env
          run: inner-script
          shell: bash
        - uses: octo/inner-download@v1
"#};

fn span_of(text: &str, part: &str) -> Span {
    let start = text.find(part).unwrap();
    Span::new(
        ByteOffset::from_usize(start).unwrap(),
        ByteOffset::from_usize(start + part.len()).unwrap(),
    )
    .unwrap()
}

#[test]
fn a_rejection_where_github_evaluates_the_place_has_the_evaluation_point_of_its_span() {
    let mut builder = ProjectBuilder::new();
    let workflow = builder
        .add_document(
            ".github/workflows/ci.yml",
            WORKFLOW,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let manifest = builder
        .add_document(
            "action.yml",
            MANIFEST,
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let project = builder.build();
    let point_of = |document, text: &str, part: &str| {
        (
            part.to_owned(),
            evaluation_point(
                project.document(document).unwrap(),
                span_of(text, part),
                GithubRejection::WhereGithubEvaluatesThePlace,
            ),
        )
    };
    let in_workflow = |part| point_of(workflow, WORKFLOW, part);
    let in_manifest = |part| point_of(manifest, MANIFEST, part);
    let expected = |part: &str, point| (part.to_owned(), point);
    similar_asserts::assert_eq!(
        actual: [
            in_workflow("jobs.build.outputs.out"),
            in_workflow("workflow-env"),
            in_workflow("defaults-shell"),
            in_workflow("job-condition"),
            in_workflow("runner-label"),
            in_workflow("job-env"),
            in_workflow("job-container"),
            in_workflow("step-condition"),
            in_workflow("step-env"),
            in_workflow("step-script"),
            in_workflow("step-shell"),
            in_workflow("octo/download@v1"),
            in_workflow("docker://alpine:download"),
            in_workflow("./local-action"),
            in_workflow("$/self-action"),
            in_workflow("called-input"),
            in_manifest("input-default"),
            in_manifest("inner-condition"),
            in_manifest("inner-env"),
            in_manifest("inner-script"),
            in_manifest("octo/inner-download@v1"),
        ],
        expected: [
            expected("jobs.build.outputs.out", EvaluationPoint::JobSetUp),
            expected("workflow-env", EvaluationPoint::JobSetUp),
            expected("defaults-shell", EvaluationPoint::JobSetUp),
            expected("job-condition", EvaluationPoint::JobSetUp),
            expected("runner-label", EvaluationPoint::WorkflowLoad),
            expected("job-env", EvaluationPoint::JobSetUp),
            expected("job-container", EvaluationPoint::JobSetUp),
            expected("step-condition", EvaluationPoint::StepEnvironmentOrCondition),
            expected("step-env", EvaluationPoint::StepEnvironmentOrCondition),
            expected("step-script", EvaluationPoint::StepRun),
            expected("step-shell", EvaluationPoint::StepRun),
            expected("octo/download@v1", EvaluationPoint::JobSetUp),
            expected("docker://alpine:download", EvaluationPoint::JobSetUp),
            expected("./local-action", EvaluationPoint::StepRun),
            expected("$/self-action", EvaluationPoint::JobSetUp),
            expected("called-input", EvaluationPoint::WorkflowLoad),
            expected("input-default", EvaluationPoint::StepRun),
            expected("inner-condition", EvaluationPoint::StepEnvironmentOrCondition),
            expected("inner-env", EvaluationPoint::StepEnvironmentOrCondition),
            expected("inner-script", EvaluationPoint::StepRun),
            expected("octo/inner-download@v1", EvaluationPoint::JobSetUp),
        ]
    );
}

#[test]
fn a_rejection_when_github_loads_the_file_is_read_at_workflow_load_or_at_action_load() {
    let mut builder = ProjectBuilder::new();
    let workflow = builder
        .add_document(
            ".github/workflows/ci.yml",
            WORKFLOW,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let manifest = builder
        .add_document(
            "action.yml",
            MANIFEST,
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let project = builder.build();
    let point_of = |document, text: &str, part: &str| {
        evaluation_point(
            project.document(document).unwrap(),
            span_of(text, part),
            GithubRejection::WhenGithubLoadsTheFile,
        )
    };
    similar_asserts::assert_eq!(
        actual: [
            point_of(workflow, WORKFLOW, "step-env"),
            point_of(manifest, MANIFEST, "inner-env"),
        ],
        expected: [
            EvaluationPoint::WorkflowLoad,
            EvaluationPoint::ActionLoadAtTheUsingStep,
        ]
    );
}
