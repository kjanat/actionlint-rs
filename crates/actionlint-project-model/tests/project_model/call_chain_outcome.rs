use actionlint_diagnostic::Location;
use actionlint_project_model::{
    Action, ActionDeclaration, ActionIdentity, CallChainOutcome, DocumentId, DocumentRole,
    EvaluationPoint, Project, ProjectBuilder, UsesResolution, call_chain_outcome,
    caller_establishes_the_failure,
};
use actionlint_workflow_documents::model::DocumentKind;
use indoc::indoc;

const CALLING_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      ordinary:
        runs-on: windows-latest
        steps:
          - uses: octo/inner@v1
      skipped-job:
        if: ${{ false }}
        runs-on: windows-latest
        steps:
          - uses: octo/inner@v1
      skipped-step:
        runs-on: windows-latest
        steps:
          - if: false
            uses: octo/inner@v1
      empty-string-condition:
        runs-on: windows-latest
        steps:
          - if: ${{ '' }}
            uses: octo/inner@v1
      text-condition:
        runs-on: windows-latest
        steps:
          - if: ${{ 'always' }}
            uses: octo/inner@v1
      false-in-a-string-literal-condition:
        runs-on: windows-latest
        steps:
          - if: ${{ 'false' }}
            uses: octo/inner@v1
      success-call-condition:
        runs-on: windows-latest
        steps:
          - if: success()
            uses: octo/inner@v1
      always-call-condition:
        if: always()
        runs-on: windows-latest
        steps:
          - uses: octo/inner@v1
      tolerated-step:
        runs-on: windows-latest
        steps:
          - continue-on-error: true
            uses: octo/inner@v1
      tolerated-step-by-expression:
        runs-on: windows-latest
        steps:
          - continue-on-error: ${{ true }}
            uses: octo/inner@v1
      untolerated-step:
        runs-on: windows-latest
        steps:
          - continue-on-error: false
            uses: octo/inner@v1
      tolerated-job:
        runs-on: windows-latest
        continue-on-error: true
        steps:
          - uses: octo/inner@v1
      runtime-condition:
        if: github.event_name == 'push'
        runs-on: windows-latest
        steps:
          - uses: octo/inner@v1
      interpolated-condition:
        runs-on: windows-latest
        steps:
          - if: event ${{ github.event_name }}
            uses: octo/inner@v1
      condition-with-syntax-error:
        runs-on: windows-latest
        steps:
          - if: ${{ ( }}
            uses: octo/inner@v1
      runtime-continue-on-error:
        runs-on: windows-latest
        steps:
          - continue-on-error: ${{ github.event_name == 'push' }}
            uses: octo/inner@v1
      through-outer:
        runs-on: windows-latest
        steps:
          - uses: octo/outer@v1
      through-skipping-outer:
        runs-on: windows-latest
        steps:
          - uses: octo/skipping-outer@v1
      unresolved:
        runs-on: windows-latest
        steps:
          - uses: octo/unresolved@v1
      skipped-reusable-workflow-call:
        if: ${{ false }}
        uses: octo/flows/.github/workflows/called.yml@v1
"#};

const EXPECTED_OUTCOMES: [(&str, Option<CallChainOutcome>); 20] = [
    ("ordinary", Some(CallChainOutcome::EveryCallInTheChainRuns)),
    (
        "skipped-job",
        Some(CallChainOutcome::CallSkippedByConstantCondition),
    ),
    (
        "skipped-step",
        Some(CallChainOutcome::CallSkippedByConstantCondition),
    ),
    (
        "empty-string-condition",
        Some(CallChainOutcome::EveryCallInTheChainRuns),
    ),
    (
        "text-condition",
        Some(CallChainOutcome::CallDependsOnConditionDecidedAtRuntime),
    ),
    (
        "false-in-a-string-literal-condition",
        Some(CallChainOutcome::CallSkippedByConstantCondition),
    ),
    (
        "success-call-condition",
        Some(CallChainOutcome::EveryCallInTheChainRuns),
    ),
    (
        "always-call-condition",
        Some(CallChainOutcome::EveryCallInTheChainRuns),
    ),
    (
        "tolerated-step",
        Some(CallChainOutcome::FailureToleratedByContinueOnErrorOfStep),
    ),
    (
        "tolerated-step-by-expression",
        Some(CallChainOutcome::FailureToleratedByContinueOnErrorOfStep),
    ),
    (
        "untolerated-step",
        Some(CallChainOutcome::EveryCallInTheChainRuns),
    ),
    (
        "tolerated-job",
        Some(CallChainOutcome::FailureToleratedByContinueOnErrorOfJob),
    ),
    (
        "runtime-condition",
        Some(CallChainOutcome::CallDependsOnConditionDecidedAtRuntime),
    ),
    (
        "interpolated-condition",
        Some(CallChainOutcome::EveryCallInTheChainRuns),
    ),
    (
        "condition-with-syntax-error",
        Some(CallChainOutcome::CallDependsOnConditionDecidedAtRuntime),
    ),
    (
        "runtime-continue-on-error",
        Some(CallChainOutcome::CallDependsOnConditionDecidedAtRuntime),
    ),
    (
        "through-outer",
        Some(CallChainOutcome::EveryCallInTheChainRuns),
    ),
    (
        "through-skipping-outer",
        Some(CallChainOutcome::CallSkippedByConstantCondition),
    ),
    ("unresolved", None),
    (
        "skipped-reusable-workflow-call",
        Some(CallChainOutcome::CallSkippedByConstantCondition),
    ),
];

const INNER_ACTION: &str = indoc! {r#"
    name: Inner
    description: d
    runs:
      using: composite
      steps:
        - uses: docker://alpine:3
"#};

const OUTER_ACTION: &str = indoc! {r#"
        name: Outer
        description: d
        runs:
          using: composite
          steps:
            - uses: octo/inner@v1
    "#};

const SKIPPING_OUTER_ACTION: &str = indoc! {r#"
    name: Skipping outer
    description: d
    runs:
      using: composite
      steps:
        - if: ${{ false }}
          uses: octo/inner@v1
"#};

const CALLED_WORKFLOW: &str = indoc! {r#"
    on: workflow_call
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: echo
"#};

struct CallingProject {
    project: Project,
    inner: DocumentId,
    called_workflow: DocumentId,
    calls: Vec<(String, Location)>,
}

impl CallingProject {
    fn origin_of(&self, job: &str) -> DocumentId {
        if job == "skipped-reusable-workflow-call" {
            self.called_workflow
        } else {
            self.inner
        }
    }
}

fn job_of(call: Location) -> String {
    CALLING_WORKFLOW[..call.span.start().to_usize()]
        .lines()
        .rev()
        .find(|line| line.starts_with("  ") && !line.starts_with("   "))
        .map(|line| line.trim().trim_end_matches(':').to_owned())
        .unwrap()
}

fn action(builder: &mut ProjectBuilder, name: &str, text: &str) -> (DocumentId, Action) {
    let manifest = builder
        .add_remote_document(
            format!("github.com/octo/{name}/action.yml@v1"),
            text,
            DocumentKind::ActionManifest,
            DocumentRole::ActionReferencedByUses,
        )
        .unwrap();
    (
        manifest,
        Action {
            identity: ActionIdentity::DirectoryInProject {
                path: name.to_owned(),
            },
            declaration: ActionDeclaration::ManifestFile { manifest },
        },
    )
}

fn calling_project() -> CallingProject {
    let mut builder = ProjectBuilder::new();
    let workflow = builder
        .add_document(
            ".github/workflows/ci.yml",
            CALLING_WORKFLOW,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let (inner, inner_action) = action(&mut builder, "inner", INNER_ACTION);
    let (_, outer_action) = action(&mut builder, "outer", OUTER_ACTION);
    let (_, skipping_outer_action) = action(&mut builder, "skipping-outer", SKIPPING_OUTER_ACTION);
    let called_workflow = builder
        .add_remote_document(
            "github.com/octo/flows/.github/workflows/called.yml@v1",
            CALLED_WORKFLOW,
            DocumentKind::Workflow,
            DocumentRole::ReusableWorkflowReferencedByUses,
        )
        .unwrap();
    let inner_action = builder.add_action(inner_action).unwrap();
    let outer_action = builder.add_action(outer_action).unwrap();
    let skipping_outer_action = builder.add_action(skipping_outer_action).unwrap();
    let resolutions: Vec<_> = builder
        .uses_sites()
        .iter()
        .filter_map(|site| {
            let resolution = match site.specification.text.value.as_str() {
                "octo/inner@v1" => UsesResolution::Action(inner_action),
                "octo/outer@v1" => UsesResolution::Action(outer_action),
                "octo/skipping-outer@v1" => UsesResolution::Action(skipping_outer_action),
                "octo/flows/.github/workflows/called.yml@v1" => {
                    UsesResolution::ReusableWorkflow(called_workflow)
                }
                _ => return None,
            };
            Some((site.id, resolution))
        })
        .collect();
    for (site, resolution) in resolutions {
        builder.resolve_uses(site, resolution).unwrap();
    }
    let project = builder.build();
    let mut calls: Vec<(String, Location)> = project
        .uses_sites()
        .iter()
        .filter(|site| site.id.document == workflow)
        .map(|site| {
            let call = Location {
                source: site.location.document.source(),
                span: site.location.span,
            };
            (job_of(call), call)
        })
        .collect();
    calls.sort_by_key(|(_, call)| call.span.start());
    CallingProject {
        project,
        inner,
        called_workflow,
        calls,
    }
}

#[test]
fn each_call_chain_has_the_outcome_its_conditions_give() {
    let calling = calling_project();
    let outcomes: Vec<(&str, Option<CallChainOutcome>)> = calling
        .calls
        .iter()
        .map(|(job, call)| {
            (
                job.as_str(),
                call_chain_outcome(
                    &calling.project,
                    *call,
                    calling.origin_of(job),
                    EvaluationPoint::StepRun,
                ),
            )
        })
        .collect();
    similar_asserts::assert_eq!(actual: outcomes, expected: EXPECTED_OUTCOMES);
}

#[test]
fn only_a_finding_at_workflow_load_establishes_its_failure_through_a_call_chain_that_may_not_run() {
    let points = [
        EvaluationPoint::WorkflowLoad,
        EvaluationPoint::ActionLoadAtTheUsingStep,
        EvaluationPoint::JobSetUp,
        EvaluationPoint::StepEnvironmentOrCondition,
        EvaluationPoint::StepRun,
    ];
    let established: Vec<(EvaluationPoint, Vec<CallChainOutcome>)> = points
        .into_iter()
        .map(|point| {
            let outcomes = [
                CallChainOutcome::EveryCallInTheChainRuns,
                CallChainOutcome::FailureToleratedByContinueOnErrorOfStep,
                CallChainOutcome::FailureToleratedByContinueOnErrorOfJob,
                CallChainOutcome::CallDependsOnConditionDecidedAtRuntime,
                CallChainOutcome::CallSkippedByConstantCondition,
            ]
            .into_iter()
            .filter(|outcome| caller_establishes_the_failure(point, *outcome))
            .collect();
            (point, outcomes)
        })
        .collect();
    let only_every_call = || vec![CallChainOutcome::EveryCallInTheChainRuns];
    similar_asserts::assert_eq!(
        actual: established,
        expected: [
            (
                EvaluationPoint::WorkflowLoad,
                vec![
                    CallChainOutcome::EveryCallInTheChainRuns,
                    CallChainOutcome::FailureToleratedByContinueOnErrorOfStep,
                    CallChainOutcome::FailureToleratedByContinueOnErrorOfJob,
                    CallChainOutcome::CallDependsOnConditionDecidedAtRuntime,
                    CallChainOutcome::CallSkippedByConstantCondition,
                ],
            ),
            (EvaluationPoint::ActionLoadAtTheUsingStep, only_every_call()),
            (EvaluationPoint::JobSetUp, only_every_call()),
            (EvaluationPoint::StepEnvironmentOrCondition, only_every_call()),
            (EvaluationPoint::StepRun, only_every_call()),
        ]
    );
}
