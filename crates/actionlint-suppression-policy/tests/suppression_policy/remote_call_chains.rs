use actionlint_diagnostic::{
    Blocking, Completeness, Diagnostic, DiagnosticCode, Location, RuleId, Severity,
};
use actionlint_project_model::{
    Action, ActionDeclaration, ActionIdentity, DocumentId, DocumentKind, DocumentRole, Project,
    ProjectBuilder, UsesResolution,
};
use actionlint_rule_api::{
    DeclaredCode, GithubProbeMeasurement, GithubProbeOutcome, GithubProbePush, GithubRunEffect,
    PinnedSourceLine, RuleDeclaration, RunEffectEvidence,
};
use actionlint_source_text::{ByteOffset, Span};
use actionlint_suppression_policy::{
    CallChainOutcome, RemoteFindingVisibility, SuppressionPolicy, apply_policy, call_chain_outcome,
    caller_establishes_the_failure,
};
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

const EXPECTED_OUTCOMES: [Option<CallChainOutcome>; 17] = [
    Some(CallChainOutcome::EveryCallInTheChainRuns),
    Some(CallChainOutcome::CallSkippedByConstantCondition),
    Some(CallChainOutcome::CallSkippedByConstantCondition),
    Some(CallChainOutcome::CallSkippedByConstantCondition),
    Some(CallChainOutcome::EveryCallInTheChainRuns),
    Some(CallChainOutcome::FailureToleratedByContinueOnErrorOfStep),
    Some(CallChainOutcome::FailureToleratedByContinueOnErrorOfStep),
    Some(CallChainOutcome::EveryCallInTheChainRuns),
    Some(CallChainOutcome::FailureToleratedByContinueOnErrorOfJob),
    Some(CallChainOutcome::CallDependsOnConditionDecidedAtRuntime),
    Some(CallChainOutcome::CallDependsOnConditionDecidedAtRuntime),
    Some(CallChainOutcome::CallDependsOnConditionDecidedAtRuntime),
    Some(CallChainOutcome::CallDependsOnConditionDecidedAtRuntime),
    Some(CallChainOutcome::EveryCallInTheChainRuns),
    Some(CallChainOutcome::CallSkippedByConstantCondition),
    None,
    Some(CallChainOutcome::CallSkippedByConstantCondition),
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
    calls: Vec<Location>,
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
    let mut calls: Vec<Location> = project
        .uses_sites()
        .iter()
        .filter(|site| site.id.document == workflow)
        .map(|site| Location {
            source: site.location.document.source(),
            span: site.location.span,
        })
        .collect();
    calls.sort_by_key(|call| call.span.start());
    CallingProject {
        project,
        inner,
        called_workflow,
        calls,
    }
}

fn declaration(effect: GithubRunEffect) -> RuleDeclaration {
    RuleDeclaration::new(
        RuleId::new("remote-check").unwrap(),
        "test rule",
        "DocumentFile",
        vec![DeclaredCode {
            code: DiagnosticCode::new("remote-failure").unwrap(),
            default_severity: Severity::Error,
            effect_on_github_run: effect,
        }],
    )
    .unwrap()
}

fn remote_finding(origin: DocumentId, calls: &[Location]) -> Diagnostic {
    let span = Span::new(
        ByteOffset::from_usize(0).unwrap(),
        ByteOffset::from_usize(4).unwrap(),
    )
    .unwrap();
    calls.iter().fold(
        Diagnostic::new(
            RuleId::new("remote-check").unwrap(),
            DiagnosticCode::new("remote-failure").unwrap(),
            Severity::Error,
            Location {
                source: origin.source(),
                span,
            },
            "remote failure",
        ),
        |diagnostic, call| diagnostic.with_reported_through(*call),
    )
}

fn blocking_per_call(calling: &CallingProject, effect: GithubRunEffect) -> Vec<bool> {
    let rules = [declaration(effect)];
    calling
        .calls
        .iter()
        .enumerate()
        .map(|(index, call)| {
            let origin = if index == calling.calls.len() - 1 {
                calling.called_workflow
            } else {
                calling.inner
            };
            let outcome = apply_policy(
                &calling.project,
                &rules,
                vec![remote_finding(origin, &[*call])],
                &Completeness::complete(),
                &SuppressionPolicy {
                    remote_findings: RemoteFindingVisibility::EveryFinding,
                    ..SuppressionPolicy::default()
                },
            )
            .unwrap();
            outcome.diagnostics[0].blocking() == Blocking::BlocksTheCheck
        })
        .collect()
}

const MEASURED: RunEffectEvidence = RunEffectEvidence::MeasuredOnGithub {
    measurements: &[GithubProbeMeasurement {
        push: GithubProbePush {
            repository: "kjanat/actionlint-rs",
            commit: "2c1224374f02a962afccc78042d8d9202dcb4f56",
        },
        workflow_file: ".github/workflows/probe-unknown-key-at-workflow-root.yml",
        run: 48019666809,
        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
        github_message: None,
    }],
};

#[test]
fn each_call_chain_has_the_outcome_its_conditions_give() {
    let calling = calling_project();
    let outcomes: Vec<Option<CallChainOutcome>> = calling
        .calls
        .iter()
        .enumerate()
        .map(|(index, call)| {
            let origin = if index == calling.calls.len() - 1 {
                calling.called_workflow
            } else {
                calling.inner
            };
            call_chain_outcome(&calling.project, *call, origin)
        })
        .collect();
    assert_eq!(outcomes, EXPECTED_OUTCOMES);
}

#[test]
fn a_remote_failure_reached_by_a_step_blocks_only_through_a_call_that_always_runs() {
    let calling = calling_project();
    let expected: Vec<bool> = EXPECTED_OUTCOMES
        .iter()
        .map(|outcome| *outcome == Some(CallChainOutcome::EveryCallInTheChainRuns))
        .collect();
    assert_eq!(
        blocking_per_call(
            &calling,
            GithubRunEffect::StepOrJobFailsWhenReached(MEASURED)
        ),
        expected
    );
}

#[test]
fn a_remote_workflow_load_failure_blocks_through_every_call_and_an_action_one_through_running_calls()
 {
    let calling = calling_project();
    let last = EXPECTED_OUTCOMES.len() - 1;
    let expected: Vec<bool> = EXPECTED_OUTCOMES
        .iter()
        .enumerate()
        .map(|(index, outcome)| match outcome {
            Some(_) if index == last => true,
            Some(outcome) => *outcome == CallChainOutcome::EveryCallInTheChainRuns,
            None => false,
        })
        .collect();
    assert_eq!(
        blocking_per_call(&calling, GithubRunEffect::RunFailsAtLoadOrStartup(MEASURED)),
        expected
    );
}

#[test]
fn a_remote_failure_without_a_measurement_or_a_call_never_blocks() {
    let calling = calling_project();
    let runner_source = RunEffectEvidence::ActionsRunnerSource(PinnedSourceLine {
        repository: "actions/runner",
        commit: "34c96b712197f3952e87e3c45135824c8d3b96ab",
        file: "src/Runner.Worker/Handlers/ContainerActionHandler.cs",
        line: 36,
    });
    for effect in [
        GithubRunEffect::RunFailsAtLoadOrStartup(runner_source),
        GithubRunEffect::NoEffectOnTheRun,
    ] {
        assert!(
            blocking_per_call(&calling, effect)
                .iter()
                .all(|blocks| !blocks)
        );
        for outcome in EXPECTED_OUTCOMES.into_iter().flatten() {
            for origin in [DocumentKind::Workflow, DocumentKind::ActionManifest] {
                assert!(!caller_establishes_the_failure(effect, origin, outcome));
            }
        }
    }
    let outcome = apply_policy(
        &calling.project,
        &[declaration(GithubRunEffect::RunFailsAtLoadOrStartup(
            MEASURED,
        ))],
        vec![remote_finding(calling.inner, &[])],
        &Completeness::complete(),
        &SuppressionPolicy::default(),
    )
    .unwrap();
    assert_eq!(
        outcome.diagnostics[0].blocking(),
        Blocking::ReportedWithoutBlocking
    );
}

#[test]
fn a_remote_finding_without_run_effect_is_hidden_and_counted_unless_every_finding_is_shown() {
    let calling = calling_project();
    let rules = [declaration(GithubRunEffect::NoEffectOnTheRun)];
    let finding = || vec![remote_finding(calling.inner, &[calling.calls[0]])];
    let hidden = apply_policy(
        &calling.project,
        &rules,
        finding(),
        &Completeness::complete(),
        &SuppressionPolicy::default(),
    )
    .unwrap();
    assert_eq!(hidden.diagnostics, Vec::new());
    assert_eq!(hidden.hidden_remote_findings, 1);
    let shown = apply_policy(
        &calling.project,
        &rules,
        finding(),
        &Completeness::complete(),
        &SuppressionPolicy {
            remote_findings: RemoteFindingVisibility::EveryFinding,
            ..SuppressionPolicy::default()
        },
    )
    .unwrap();
    assert_eq!(shown.hidden_remote_findings, 0);
    assert_eq!(
        shown.diagnostics[0].blocking(),
        Blocking::ReportedWithoutBlocking
    );
    let failing = apply_policy(
        &calling.project,
        &[declaration(GithubRunEffect::RunFailsAtLoadOrStartup(
            MEASURED,
        ))],
        finding(),
        &Completeness::complete(),
        &SuppressionPolicy::default(),
    )
    .unwrap();
    assert_eq!(failing.hidden_remote_findings, 0);
    assert_eq!(failing.diagnostics.len(), 1);
}
