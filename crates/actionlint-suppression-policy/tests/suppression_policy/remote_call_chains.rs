use actionlint_diagnostic::{
    Blocking, Completeness, Diagnostic, DiagnosticCode, Location, RuleId, Severity,
};
use actionlint_project_model::{
    Action, ActionDeclaration, ActionIdentity, DocumentId, DocumentKind, DocumentRole, Project,
    ProjectBuilder, UsesResolution,
};
use actionlint_rule_api::{DeclaredCode, GithubRunEffect, RuleDeclaration};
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

const EXPECTED_OUTCOMES: [(&str, Option<CallChainOutcome>); 17] = [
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
        Some(CallChainOutcome::CallSkippedByConstantCondition),
    ),
    (
        "text-condition",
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
        Some(CallChainOutcome::CallDependsOnConditionDecidedAtRuntime),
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
    fn call_of(&self, job: &str) -> Location {
        self.calls
            .iter()
            .find(|(call_job, _)| call_job == job)
            .map(|(_, call)| *call)
            .unwrap()
    }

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

fn declaration(effect: GithubRunEffect) -> RuleDeclaration {
    RuleDeclaration::new(
        RuleId::new("remote-check").unwrap(),
        "test rule",
        "DocumentFile",
        vec![DeclaredCode::new(
            DiagnosticCode::new("remote-failure").unwrap(),
            Severity::Error,
            effect,
        )],
        Vec::new(),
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

fn blocking_per_call<'job>(
    calling: &CallingProject,
    effect: GithubRunEffect,
    jobs: &[&'job str],
) -> Vec<(&'job str, Vec<Blocking>)> {
    let rules = [declaration(effect)];
    jobs.iter()
        .map(|job| {
            let outcome = apply_policy(
                &calling.project,
                &rules,
                vec![remote_finding(
                    calling.origin_of(job),
                    &[calling.call_of(job)],
                )],
                &Completeness::complete(),
                &SuppressionPolicy {
                    remote_findings: RemoteFindingVisibility::EveryFinding,
                    ..SuppressionPolicy::default()
                },
            )
            .unwrap();
            let blocking = outcome
                .diagnostics
                .iter()
                .map(Diagnostic::blocking)
                .collect();
            (*job, blocking)
        })
        .collect()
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
                call_chain_outcome(&calling.project, *call, calling.origin_of(job)),
            )
        })
        .collect();
    similar_asserts::assert_eq!(actual: outcomes, expected: EXPECTED_OUTCOMES);
}

#[test]
fn a_remote_failure_reached_by_a_step_blocks_only_through_a_call_that_always_runs() {
    let calling = calling_project();
    let jobs = [
        "ordinary",
        "skipped-job",
        "skipped-step",
        "empty-string-condition",
        "text-condition",
        "tolerated-step",
        "tolerated-step-by-expression",
        "untolerated-step",
        "tolerated-job",
        "runtime-condition",
        "interpolated-condition",
        "condition-with-syntax-error",
        "runtime-continue-on-error",
        "through-outer",
        "through-skipping-outer",
        "unresolved",
    ];
    let blocks = |job| (job, vec![Blocking::BlocksTheCheck]);
    let reports = |job| (job, vec![Blocking::ReportedWithoutBlocking]);
    similar_asserts::assert_eq!(
        actual: blocking_per_call(
            &calling,
            GithubRunEffect::StepOrJobFailsWhenReached,
            &jobs
        ),
        expected: [
            blocks("ordinary"),
            reports("skipped-job"),
            reports("skipped-step"),
            reports("empty-string-condition"),
            blocks("text-condition"),
            reports("tolerated-step"),
            reports("tolerated-step-by-expression"),
            blocks("untolerated-step"),
            reports("tolerated-job"),
            reports("runtime-condition"),
            reports("interpolated-condition"),
            reports("condition-with-syntax-error"),
            reports("runtime-continue-on-error"),
            blocks("through-outer"),
            reports("through-skipping-outer"),
            reports("unresolved"),
        ]
    );
}

#[test]
fn a_remote_workflow_load_failure_blocks_through_every_call_and_an_action_one_through_running_calls()
 {
    let calling = calling_project();
    let jobs = [
        "skipped-reusable-workflow-call",
        "ordinary",
        "skipped-step",
        "tolerated-job",
        "runtime-condition",
        "through-outer",
        "unresolved",
    ];
    let blocks = |job| (job, vec![Blocking::BlocksTheCheck]);
    let reports = |job| (job, vec![Blocking::ReportedWithoutBlocking]);
    similar_asserts::assert_eq!(
        actual: blocking_per_call(
            &calling,
            GithubRunEffect::RunFailsAtLoadOrStartup,
            &jobs
        ),
        expected: [
            blocks("skipped-reusable-workflow-call"),
            blocks("ordinary"),
            reports("skipped-step"),
            reports("tolerated-job"),
            reports("runtime-condition"),
            blocks("through-outer"),
            reports("unresolved"),
        ]
    );
}

#[test]
fn a_remote_finding_without_run_effect_or_without_a_call_never_blocks() {
    let calling = calling_project();
    let jobs: Vec<&str> = EXPECTED_OUTCOMES.iter().map(|(job, _)| *job).collect();
    let reported_without_blocking: Vec<_> = jobs
        .iter()
        .map(|job| (*job, vec![Blocking::ReportedWithoutBlocking]))
        .collect();
    similar_asserts::assert_eq!(
        actual: blocking_per_call(&calling, GithubRunEffect::NoEffectOnTheRun, &jobs),
        expected: reported_without_blocking
    );
    let mut established = Vec::new();
    for outcome in EXPECTED_OUTCOMES
        .into_iter()
        .filter_map(|(_, outcome)| outcome)
    {
        for origin in [DocumentKind::Workflow, DocumentKind::ActionManifest] {
            if caller_establishes_the_failure(GithubRunEffect::NoEffectOnTheRun, origin, outcome) {
                established.push((origin, outcome));
            }
        }
    }
    similar_asserts::assert_eq!(actual: established, expected: []);
    let outcome = apply_policy(
        &calling.project,
        &[declaration(GithubRunEffect::RunFailsAtLoadOrStartup)],
        vec![remote_finding(calling.inner, &[])],
        &Completeness::complete(),
        &SuppressionPolicy::default(),
    )
    .unwrap();
    let blocking: Vec<Blocking> = outcome
        .diagnostics
        .iter()
        .map(Diagnostic::blocking)
        .collect();
    similar_asserts::assert_eq!(
        actual: blocking,
        expected: [Blocking::ReportedWithoutBlocking]
    );
}

#[test]
fn a_remote_finding_without_run_effect_is_hidden_and_counted_unless_every_finding_is_shown() {
    let calling = calling_project();
    let rules = [declaration(GithubRunEffect::NoEffectOnTheRun)];
    let finding = || {
        vec![remote_finding(
            calling.inner,
            &[calling.call_of("ordinary")],
        )]
    };
    let hidden = apply_policy(
        &calling.project,
        &rules,
        finding(),
        &Completeness::complete(),
        &SuppressionPolicy::default(),
    )
    .unwrap();
    similar_asserts::assert_eq!(actual: hidden.diagnostics, expected: Vec::new());
    similar_asserts::assert_eq!(actual: hidden.hidden_remote_findings, expected: 1);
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
    similar_asserts::assert_eq!(actual: shown.hidden_remote_findings, expected: 0);
    similar_asserts::assert_eq!(
        actual: shown.diagnostics[0].blocking(),
        expected: Blocking::ReportedWithoutBlocking
    );
    let failing = apply_policy(
        &calling.project,
        &[declaration(GithubRunEffect::RunFailsAtLoadOrStartup)],
        finding(),
        &Completeness::complete(),
        &SuppressionPolicy::default(),
    )
    .unwrap();
    similar_asserts::assert_eq!(actual: failing.hidden_remote_findings, expected: 0);
    similar_asserts::assert_eq!(actual: failing.diagnostics.len(), expected: 1);
}

const GUARDED_ACTION: &str = indoc! {r#"
    name: Guarded
    description: d
    runs:
      using: composite
      steps:
        - if: ${{ false }}
          run: echo skipped
          shell: dash
        - continue-on-error: true
          run: echo tolerated
          shell: bash
        - run: echo ran
          shell: bash
        - continue-on-error: ${{ fromJSON('"true"') }}
          run: echo string tolerance
          shell: bash
"#};

fn blocking_of_findings_in_the_inner_steps_of_the_guarded_action(
    effect: GithubRunEffect,
) -> Vec<Blocking> {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  ordinary:
                    runs-on: windows-latest
                    steps:
                      - uses: octo/guarded@v1
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let (guarded, guarded_action) = action(&mut builder, "guarded", GUARDED_ACTION);
    let guarded_action = builder.add_action(guarded_action).unwrap();
    let site = builder.uses_sites()[0].id;
    builder
        .resolve_uses(site, UsesResolution::Action(guarded_action))
        .unwrap();
    let project = builder.build();
    let call = project
        .uses_sites()
        .iter()
        .find(|site| site.specification.text.value == "octo/guarded@v1")
        .map(|site| Location {
            source: site.location.document.source(),
            span: site.location.span,
        })
        .unwrap();
    let finding_at = |text: &str| {
        let start = GUARDED_ACTION.find(text).unwrap();
        Diagnostic::new(
            RuleId::new("remote-check").unwrap(),
            DiagnosticCode::new("remote-failure").unwrap(),
            Severity::Error,
            Location {
                source: guarded.source(),
                span: Span::new(
                    ByteOffset::from_usize(start).unwrap(),
                    ByteOffset::from_usize(start + text.len()).unwrap(),
                )
                .unwrap(),
            },
            "remote failure",
        )
        .with_reported_through(call)
    };
    apply_policy(
        &project,
        &[declaration(effect)],
        vec![
            finding_at("dash"),
            finding_at("echo tolerated"),
            finding_at("echo ran"),
            finding_at("echo string tolerance"),
        ],
        &Completeness::complete(),
        &SuppressionPolicy {
            remote_findings: RemoteFindingVisibility::EveryFinding,
            ..SuppressionPolicy::default()
        },
    )
    .unwrap()
    .diagnostics
    .iter()
    .map(Diagnostic::blocking)
    .collect()
}

#[test]
fn a_remote_failure_in_a_skipped_or_tolerated_step_of_an_always_called_action_never_blocks() {
    similar_asserts::assert_eq!(
        actual: blocking_of_findings_in_the_inner_steps_of_the_guarded_action(
            GithubRunEffect::StepOrJobFailsWhenReached
        ),
        expected: [
            Blocking::ReportedWithoutBlocking,
            Blocking::ReportedWithoutBlocking,
            Blocking::BlocksTheCheck,
            Blocking::BlocksTheCheck,
        ]
    );
}

#[test]
fn a_remote_failure_at_the_load_of_an_always_called_action_blocks_in_any_inner_step() {
    similar_asserts::assert_eq!(
        actual: blocking_of_findings_in_the_inner_steps_of_the_guarded_action(
            GithubRunEffect::StepFailsWhenTheRunnerLoadsTheAction
        ),
        expected: [
            Blocking::BlocksTheCheck,
            Blocking::BlocksTheCheck,
            Blocking::BlocksTheCheck,
            Blocking::BlocksTheCheck,
        ]
    );
}

#[test]
fn a_remote_failure_at_job_set_up_blocks_in_any_inner_step_of_an_always_called_action() {
    similar_asserts::assert_eq!(
        actual: blocking_of_findings_in_the_inner_steps_of_the_guarded_action(
            GithubRunEffect::JobFailsWhileTheRunnerSetsItUp
        ),
        expected: [
            Blocking::BlocksTheCheck,
            Blocking::BlocksTheCheck,
            Blocking::BlocksTheCheck,
            Blocking::BlocksTheCheck,
        ]
    );
}

const GUARDED_CALLED_WORKFLOW: &str =
    include_str!("remote_call_chains/guarded-called-workflow.yml");

fn blocking_of_findings_in_a_called_workflow(
    called_workflow: &str,
    effect: GithubRunEffect,
    finding_texts: &[&str],
) -> Vec<Blocking> {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  call:
                    uses: octo/flows/.github/workflows/guarded.yml@v1
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let called = builder
        .add_remote_document(
            "github.com/octo/flows/.github/workflows/guarded.yml@v1",
            called_workflow,
            DocumentKind::Workflow,
            DocumentRole::ReusableWorkflowReferencedByUses,
        )
        .unwrap();
    let site = builder.uses_sites()[0].id;
    builder
        .resolve_uses(site, UsesResolution::ReusableWorkflow(called))
        .unwrap();
    let project = builder.build();
    let call = project
        .uses_sites()
        .iter()
        .find(|site| site.id.document != called)
        .map(|site| Location {
            source: site.location.document.source(),
            span: site.location.span,
        })
        .unwrap();
    let finding_at = |text: &str| {
        let start = called_workflow.find(text).unwrap();
        Diagnostic::new(
            RuleId::new("remote-check").unwrap(),
            DiagnosticCode::new("remote-failure").unwrap(),
            Severity::Error,
            Location {
                source: called.source(),
                span: Span::new(
                    ByteOffset::from_usize(start).unwrap(),
                    ByteOffset::from_usize(start + text.len()).unwrap(),
                )
                .unwrap(),
            },
            "remote failure",
        )
        .with_reported_through(call)
    };
    apply_policy(
        &project,
        &[declaration(effect)],
        finding_texts.iter().map(|text| finding_at(text)).collect(),
        &Completeness::complete(),
        &SuppressionPolicy {
            remote_findings: RemoteFindingVisibility::EveryFinding,
            ..SuppressionPolicy::default()
        },
    )
    .unwrap()
    .diagnostics
    .iter()
    .map(Diagnostic::blocking)
    .collect()
}

#[test]
fn a_remote_failure_at_job_set_up_passes_step_guards_and_stops_at_job_guards() {
    similar_asserts::assert_eq!(
        actual: blocking_of_findings_in_a_called_workflow(
            GUARDED_CALLED_WORKFLOW,
            GithubRunEffect::JobFailsWhileTheRunnerSetsItUp,
            &["docker://alpine%step", "docker://alpine%job"],
        ),
        expected: [Blocking::BlocksTheCheck, Blocking::ReportedWithoutBlocking]
    );
}

#[test]
fn a_remote_failure_outside_every_step_stops_at_the_guards_of_its_job() {
    similar_asserts::assert_eq!(
        actual: blocking_of_findings_in_a_called_workflow(
            include_str!("remote_call_chains/job-environments-called-workflow.yml"),
            GithubRunEffect::StepOrJobFailsWhenReached,
            &["skipped-job-env", "ran-job-env"],
        ),
        expected: [Blocking::ReportedWithoutBlocking, Blocking::BlocksTheCheck]
    );
}

#[test]
fn a_remote_failure_in_a_step_env_passes_the_step_guards() {
    similar_asserts::assert_eq!(
        actual: blocking_of_findings_in_a_called_workflow(
            include_str!("remote_call_chains/step-environments-called-workflow.yml"),
            GithubRunEffect::StepOrJobFailsWhenReached,
            &["skipped-step-env", "echo skipped-step-script", "tolerated-step-env"],
        ),
        expected: [
            Blocking::BlocksTheCheck,
            Blocking::ReportedWithoutBlocking,
            Blocking::BlocksTheCheck,
        ]
    );
}

#[test]
fn a_remote_failure_in_a_step_if_passes_the_step_guards() {
    similar_asserts::assert_eq!(
        actual: blocking_of_findings_in_a_called_workflow(
            include_str!("remote_call_chains/step-conditions-called-workflow.yml"),
            GithubRunEffect::StepOrJobFailsWhenReached,
            &["runtime-condition", "tolerated-condition"],
        ),
        expected: [Blocking::BlocksTheCheck, Blocking::BlocksTheCheck]
    );
}

#[test]
fn a_remote_failure_in_the_workflow_env_blocks_only_when_a_job_with_steps_runs() {
    similar_asserts::assert_eq!(
        actual: [
            include_str!(
                "remote_call_chains/workflow-environment-with-every-job-skipped-called-workflow.yml"
            ),
            include_str!(
                "remote_call_chains/workflow-environment-with-a-running-job-called-workflow.yml"
            ),
            include_str!(
                "remote_call_chains/workflow-environment-with-only-a-workflow-call-called-workflow.yml"
            ),
        ]
        .map(|called_workflow| blocking_of_findings_in_a_called_workflow(
            called_workflow,
            GithubRunEffect::JobFailsWhileTheRunnerSetsItUp,
            &["workflow-env"],
        )),
        expected: [
            vec![Blocking::ReportedWithoutBlocking],
            vec![Blocking::BlocksTheCheck],
            vec![Blocking::ReportedWithoutBlocking],
        ]
    );
}

#[test]
fn a_docker_action_on_a_runner_without_a_daemon_fails_the_job_past_step_tolerance() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  call:
                    uses: octo/flows/.github/workflows/slim.yml@v1
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let called = builder
        .add_remote_document(
            "github.com/octo/flows/.github/workflows/slim.yml@v1",
            include_str!(
                "remote_call_chains/tolerated-docker-step-on-ubuntu-slim-called-workflow.yml"
            ),
            DocumentKind::Workflow,
            DocumentRole::ReusableWorkflowReferencedByUses,
        )
        .unwrap();
    let site = builder.uses_sites()[0].id;
    builder
        .resolve_uses(site, UsesResolution::ReusableWorkflow(called))
        .unwrap();
    let project = builder.build();
    let rules = actionlint_builtin_rules::builtin_rule_set().unwrap();
    let analysis = actionlint_analysis_engine::analyze(&project, &rules);
    let blocking: Vec<(String, Blocking)> = apply_policy(
        &project,
        &rules.declarations(),
        analysis.diagnostics,
        &analysis.completeness,
        &SuppressionPolicy {
            remote_findings: RemoteFindingVisibility::EveryFinding,
            ..SuppressionPolicy::default()
        },
    )
    .unwrap()
    .diagnostics
    .iter()
    .filter(|diagnostic| diagnostic.rule().as_str() == "container-action-runner")
    .map(|diagnostic| (diagnostic.code().to_string(), diagnostic.blocking()))
    .collect();
    similar_asserts::assert_eq!(
        actual: blocking,
        expected: [(
            "container-action-on-runner-without-docker-daemon".to_owned(),
            Blocking::BlocksTheCheck
        )]
    );
}
