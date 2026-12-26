use crate::file_on_github;
use actionlint_project_model::Action;
use actionlint_project_model::ActionDeclaration;
use actionlint_project_model::ActionIdentity;
use actionlint_project_model::CallChainOutcome;
use actionlint_project_model::CallChains;
use actionlint_project_model::DocumentId;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::EvaluationPoint;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::UsesSite;
use actionlint_project_model::UsesSiteId;
use actionlint_project_model::caller_establishes_the_failure;
use actionlint_workflow_documents::model::DocumentKind;

const CALLING_WORKFLOW: &str =
    include_str!("fixtures/calls-under-each-kind-of-condition-workflow.yml");

const EXPECTED_OUTCOMES: [(&str, Option<CallChainOutcome>); 18] = [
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
        "tolerated-step-with-a-runtime-condition",
        Some(CallChainOutcome::FailureToleratedByContinueOnErrorOfStep),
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

const INNER_ACTION: &str = include_str!("fixtures/action-with-one-container-step-action.yml");

const OUTER_ACTION: &str = include_str!("fixtures/action-that-calls-the-inner-action-action.yml");

const SKIPPING_OUTER_ACTION: &str =
    include_str!("fixtures/action-that-skips-its-call-of-the-inner-action-action.yml");

const CALLED_WORKFLOW: &str = include_str!("fixtures/called-workflow-with-one-script-workflow.yml");

struct CallingProject {
    project: Project,
    inner: DocumentId,
    called_workflow: DocumentId,
    calls: Vec<(String, UsesSiteId)>,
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

fn job_of(call: &UsesSite<'_>) -> String {
    CALLING_WORKFLOW[..call.location.span.start().to_usize()]
        .lines()
        .rev()
        .find(|line| line.starts_with("  ") && !line.starts_with("   "))
        .map(|line| line.trim().trim_end_matches(':').to_owned())
        .unwrap()
}

fn action(builder: &mut ProjectBuilder, name: &str, text: &str) -> (DocumentId, Action) {
    let manifest = builder
        .add_remote_document(
            &file_on_github(&format!("octo/{name}"), "action.yml", "v1"),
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
            &file_on_github("octo/flows", ".github/workflows/called.yml", "v1"),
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
    let mut sites = project.uses_sites();
    sites.retain(|site| site.id.document == workflow);
    sites.sort_by_key(|site| site.location.span.start());
    let calls = sites.iter().map(|site| (job_of(site), site.id)).collect();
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
    let call_chains = CallChains::new(&calling.project);
    let outcomes: Vec<(&str, Option<CallChainOutcome>)> = calling
        .calls
        .iter()
        .map(|(job, call)| {
            (
                job.as_str(),
                call_chains.call_chain_outcome(
                    &calling.project.uses_site(*call).unwrap(),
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
