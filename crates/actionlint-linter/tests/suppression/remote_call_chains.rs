use actionlint_diagnostics::Completeness;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::DiagnosticCode;
use actionlint_diagnostics::GithubRejection;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_linter::completion::RemoteFindingVisibility;
use actionlint_linter::declarations::DeclaredCode;
use actionlint_linter::declarations::RuleDeclaration;
use actionlint_linter::legacy_names::LegacyRuleNames;
use actionlint_linter::suppression::SuppressionPolicy;
use actionlint_linter::suppression::apply_policy;
use actionlint_semantic::Action;
use actionlint_semantic::ActionDeclaration;
use actionlint_semantic::ActionIdentity;
use actionlint_semantic::CallChainOutcome;
use actionlint_semantic::DocumentId;
use actionlint_semantic::DocumentRole;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectBuilder;
use actionlint_semantic::UsesResolution;
use actionlint_workflow::model::DocumentKind;
use indoc::indoc;

use crate::file_on_github;
use crate::test_rules::test_rule_set;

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

fn declaration() -> RuleDeclaration {
    RuleDeclaration::new(
        RuleId::new("remote-check").unwrap(),
        "test rule",
        "DocumentFile",
        vec![DeclaredCode::new(
            DiagnosticCode::new("remote-failure").unwrap(),
            Severity::Error,
        )],
        Vec::new(),
    )
    .unwrap()
}

fn remote_finding(
    origin: DocumentId,
    calls: &[Location],
    rejection: Option<GithubRejection>,
) -> Diagnostic {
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
        )
        .with_github_rejection(rejection),
        |diagnostic, call| diagnostic.with_reported_through(*call),
    )
}

fn blocking_per_call<'job>(
    calling: &CallingProject,
    rejection: Option<GithubRejection>,
    jobs: &[&'job str],
) -> Vec<(&'job str, Vec<bool>)> {
    let rules = [declaration()];
    jobs.iter()
        .map(|job| {
            let outcome = apply_policy(
                &calling.project,
                &rules,
                LegacyRuleNames::default(),
                vec![remote_finding(
                    calling.origin_of(job),
                    &[calling.call_of(job)],
                    rejection,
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
                .map(actionlint_linter::report::Finding::can_fail_check)
                .collect();
            (*job, blocking)
        })
        .collect()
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
    let blocks = |job| (job, vec![true]);
    let reports = |job| (job, vec![false]);
    let skipped = |job| (job, Vec::new());
    similar_asserts::assert_eq!(
        actual: blocking_per_call(&calling, Some(GithubRejection::WhereGithubEvaluatesThePlace), &jobs),
        expected: [
            blocks("ordinary"),
            skipped("skipped-job"),
            skipped("skipped-step"),
            blocks("empty-string-condition"),
            reports("text-condition"),
            reports("tolerated-step"),
            reports("tolerated-step-by-expression"),
            blocks("untolerated-step"),
            reports("tolerated-job"),
            reports("runtime-condition"),
            blocks("interpolated-condition"),
            reports("condition-with-syntax-error"),
            reports("runtime-continue-on-error"),
            blocks("through-outer"),
            skipped("through-skipping-outer"),
            reports("unresolved"),
        ]
    );
}

/// The runner loads the manifest of a remote action when it sets up the job, before any step `if`
/// runs, so only the conditions of the job decide whether its load failure happens.
#[test]
fn a_remote_workflow_load_failure_blocks_through_every_call_and_an_action_one_through_running_jobs()
{
    let calling = calling_project();
    let jobs = [
        "skipped-reusable-workflow-call",
        "ordinary",
        "skipped-job",
        "skipped-step",
        "tolerated-job",
        "runtime-condition",
        "through-outer",
        "unresolved",
    ];
    let blocks = |job| (job, vec![true]);
    let reports = |job| (job, vec![false]);
    let skipped = |job| (job, Vec::new());
    similar_asserts::assert_eq!(
        actual: blocking_per_call(&calling, Some(GithubRejection::WhenGithubLoadsTheFile), &jobs),
        expected: [
            blocks("skipped-reusable-workflow-call"),
            blocks("ordinary"),
            skipped("skipped-job"),
            blocks("skipped-step"),
            reports("tolerated-job"),
            reports("runtime-condition"),
            blocks("through-outer"),
            reports("unresolved"),
        ]
    );
}

#[test]
fn a_remote_finding_that_github_accepts_or_without_a_call_never_blocks() {
    let calling = calling_project();
    let jobs: Vec<&str> = calling.calls.iter().map(|(job, _)| job.as_str()).collect();
    let reported_without_blocking: Vec<_> = jobs.iter().map(|job| (*job, vec![false])).collect();
    similar_asserts::assert_eq!(
        actual: blocking_per_call(&calling, None, &jobs),
        expected: reported_without_blocking
    );
    let outcome = apply_policy(
        &calling.project,
        &[declaration()],
        LegacyRuleNames::default(),
        vec![remote_finding(
            calling.inner,
            &[],
            Some(GithubRejection::WhenGithubLoadsTheFile),
        )],
        &Completeness::complete(),
        &SuppressionPolicy::default(),
    )
    .unwrap();
    let blocking: Vec<bool> = outcome
        .diagnostics
        .iter()
        .map(actionlint_linter::report::Finding::can_fail_check)
        .collect();
    similar_asserts::assert_eq!(
        actual: blocking,
        expected: [false]
    );
}

#[test]
fn a_remote_finding_that_github_accepts_is_hidden_and_counted_unless_every_finding_is_shown() {
    let calling = calling_project();
    let rules = [declaration()];
    let finding = |rejection| {
        vec![remote_finding(
            calling.inner,
            &[calling.call_of("ordinary")],
            rejection,
        )]
    };
    let hidden = apply_policy(
        &calling.project,
        &rules,
        LegacyRuleNames::default(),
        finding(None),
        &Completeness::complete(),
        &SuppressionPolicy::default(),
    )
    .unwrap();
    similar_asserts::assert_eq!(actual: hidden.diagnostics, expected: Vec::new());
    similar_asserts::assert_eq!(actual: hidden.hidden_remote_findings, expected: 1);
    let shown = apply_policy(
        &calling.project,
        &rules,
        LegacyRuleNames::default(),
        finding(None),
        &Completeness::complete(),
        &SuppressionPolicy {
            remote_findings: RemoteFindingVisibility::EveryFinding,
            ..SuppressionPolicy::default()
        },
    )
    .unwrap();
    similar_asserts::assert_eq!(actual: shown.hidden_remote_findings, expected: 0);
    similar_asserts::assert_eq!(
        actual: shown.diagnostics[0].can_fail_check(),
        expected: false
    );
    let failing = apply_policy(
        &calling.project,
        &rules,
        LegacyRuleNames::default(),
        finding(Some(GithubRejection::WhenGithubLoadsTheFile)),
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
    rejection: Option<GithubRejection>,
) -> Vec<bool> {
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
        .with_github_rejection(rejection)
        .with_reported_through(call)
    };
    [
        "dash",
        "echo tolerated",
        "echo ran",
        "echo string tolerance",
    ]
    .into_iter()
    .flat_map(|text| blocking_of_one_finding(&project, finding_at(text)))
    .collect()
}

fn blocking_of_one_finding(project: &Project, finding: Diagnostic) -> Vec<bool> {
    apply_policy(
        project,
        &[declaration()],
        LegacyRuleNames::default(),
        vec![finding],
        &Completeness::complete(),
        &SuppressionPolicy {
            remote_findings: RemoteFindingVisibility::EveryFinding,
            ..SuppressionPolicy::default()
        },
    )
    .unwrap()
    .diagnostics
    .iter()
    .map(actionlint_linter::report::Finding::can_fail_check)
    .collect()
}

#[test]
fn a_remote_failure_in_a_skipped_or_tolerated_step_of_an_always_called_action_never_blocks() {
    similar_asserts::assert_eq!(
        actual: blocking_of_findings_in_the_inner_steps_of_the_guarded_action(Some(GithubRejection::WhereGithubEvaluatesThePlace)),
        expected: [
            false,
            true,
            true,
        ]
    );
}

#[test]
fn a_remote_failure_at_the_load_of_an_always_called_action_blocks_in_any_inner_step() {
    similar_asserts::assert_eq!(
        actual: blocking_of_findings_in_the_inner_steps_of_the_guarded_action(Some(GithubRejection::WhenGithubLoadsTheFile)),
        expected: [
            true,
            true,
            true,
            true,
        ]
    );
}

const ACTION_WITH_A_SKIPPED_DOWNLOADED_STEP: &str = indoc! {r#"
    name: Downloads
    description: d
    runs:
      using: composite
      steps:
        - if: ${{ false }}
          uses: docker://alpine%skipped
        - if: ${{ false }}
          run: echo skipped
          shell: bash
"#};

#[test]
fn a_remote_failure_at_the_download_of_a_skipped_inner_step_blocks_and_one_in_its_script_is_dropped()
 {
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
                      - uses: octo/downloads@v1
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let (downloads, downloads_action) = action(
        &mut builder,
        "downloads",
        ACTION_WITH_A_SKIPPED_DOWNLOADED_STEP,
    );
    let downloads_action = builder.add_action(downloads_action).unwrap();
    let site = builder.uses_sites()[0].id;
    builder
        .resolve_uses(site, UsesResolution::Action(downloads_action))
        .unwrap();
    let project = builder.build();
    let call = project
        .uses_sites()
        .iter()
        .find(|site| site.specification.text.value == "octo/downloads@v1")
        .map(|site| Location {
            source: site.location.document.source(),
            span: site.location.span,
        })
        .unwrap();
    let finding_at = |text: &str| {
        let start = ACTION_WITH_A_SKIPPED_DOWNLOADED_STEP.find(text).unwrap();
        Diagnostic::new(
            RuleId::new("remote-check").unwrap(),
            DiagnosticCode::new("remote-failure").unwrap(),
            Severity::Error,
            Location {
                source: downloads.source(),
                span: Span::new(
                    ByteOffset::from_usize(start).unwrap(),
                    ByteOffset::from_usize(start + text.len()).unwrap(),
                )
                .unwrap(),
            },
            "remote failure",
        )
        .with_github_rejection(Some(GithubRejection::WhereGithubEvaluatesThePlace))
        .with_reported_through(call)
    };
    let blocking: Vec<bool> = apply_policy(
        &project,
        &[declaration()],
        LegacyRuleNames::default(),
        vec![
            finding_at("docker://alpine%skipped"),
            finding_at("echo skipped"),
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
    .map(actionlint_linter::report::Finding::can_fail_check)
    .collect();
    similar_asserts::assert_eq!(
        actual: blocking,
        expected: [true]
    );
}

const GUARDED_CALLED_WORKFLOW: &str =
    include_str!("remote_call_chains/guarded-called-workflow.yml");

fn blocking_of_findings_in_a_called_workflow(
    called_workflow: &str,
    finding_texts: &[&str],
) -> Vec<bool> {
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
            &file_on_github("octo/flows", ".github/workflows/guarded.yml", "v1"),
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
        .with_github_rejection(Some(GithubRejection::WhereGithubEvaluatesThePlace))
        .with_reported_through(call)
    };
    finding_texts
        .iter()
        .flat_map(|text| blocking_of_one_finding(&project, finding_at(text)))
        .collect()
}

#[test]
fn a_remote_failure_at_job_set_up_passes_step_guards_and_stops_at_job_guards() {
    similar_asserts::assert_eq!(
        actual: blocking_of_findings_in_a_called_workflow(
            GUARDED_CALLED_WORKFLOW,
            &["docker://alpine%step", "docker://alpine%job"],
        ),
        expected: [true]
    );
}

#[test]
fn a_remote_failure_outside_every_step_stops_at_the_guards_of_its_job() {
    similar_asserts::assert_eq!(
        actual: blocking_of_findings_in_a_called_workflow(
            include_str!("remote_call_chains/job-environments-called-workflow.yml"),
            &["skipped-job-env", "ran-job-env"],
        ),
        expected: [true]
    );
}

#[test]
fn a_remote_failure_in_a_step_env_passes_the_step_guards() {
    similar_asserts::assert_eq!(
        actual: blocking_of_findings_in_a_called_workflow(
            include_str!("remote_call_chains/step-environments-called-workflow.yml"),
            &["skipped-step-env", "echo skipped-step-script", "tolerated-step-env"],
        ),
        expected: [true, true]
    );
}

#[test]
fn a_remote_failure_in_a_step_if_passes_the_step_guards() {
    similar_asserts::assert_eq!(
        actual: blocking_of_findings_in_a_called_workflow(
            include_str!("remote_call_chains/step-conditions-called-workflow.yml"),
            &["runtime-condition", "tolerated-condition"],
        ),
        expected: [true, true]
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
            &["workflow-env"],
        )),
        expected: [Vec::new(), vec![true], Vec::new()]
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
            &file_on_github("octo/flows", ".github/workflows/slim.yml", "v1"),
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
    let rules = test_rule_set();
    let analysis = actionlint_linter::analysis::analyze(&project, &rules);
    let blocking: Vec<(String, bool)> = apply_policy(
        &project,
        &rules.declarations(),
        LegacyRuleNames::default(),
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
    .filter(|diagnostic| diagnostic.rule().as_str() == "action-call-check")
    .map(|diagnostic| (diagnostic.code().to_string(), diagnostic.can_fail_check()))
    .collect();
    similar_asserts::assert_eq!(
        actual: blocking,
        expected: [(
            "container-image".to_owned(),
            true
        )]
    );
}

#[test]
fn dependency_evidence_retains_caller_locations_and_does_not_infer_unresolved_failures() {
    let calling = calling_project();
    let check = |job, calls: &[Location], rejection| {
        let outcome = apply_policy(
            &calling.project,
            &[declaration()],
            LegacyRuleNames::default(),
            vec![remote_finding(
                calling.origin_of(job),
                calls,
                Some(rejection),
            )],
            &Completeness::complete(),
            &SuppressionPolicy::default(),
        )
        .unwrap();
        outcome.diagnostics
    };
    let unresolved = check(
        "unresolved",
        &[calling.call_of("unresolved")],
        GithubRejection::WhenGithubLoadsTheFile,
    );
    similar_asserts::assert_eq!(actual: unresolved[0].github_failure(), expected: None);
    let job = "skipped-reusable-workflow-call";
    let load = check(
        job,
        &[calling.call_of(job)],
        GithubRejection::WhenGithubLoadsTheFile,
    );
    similar_asserts::assert_eq!(actual: load[0].github_failure().unwrap().outcome, expected: Some(CallChainOutcome::EveryCallInTheChainRuns));
    let calls = ["tolerated-step", "runtime-condition"].map(|job| calling.call_of(job));
    let shared = check(
        "ordinary",
        &calls,
        GithubRejection::WhereGithubEvaluatesThePlace,
    );
    similar_asserts::assert_eq!(actual: shared.iter().flat_map(actionlint_linter::report::Finding::caller_outcomes).collect::<Vec<_>>(), expected: [
        (calls[0], CallChainOutcome::FailureToleratedByContinueOnErrorOfStep),
        (calls[1], CallChainOutcome::CallDependsOnConditionDecidedAtRuntime)
    ]);
    similar_asserts::assert_eq!(actual: shared.iter().any(actionlint_linter::report::Finding::fails_check), expected: false);
}
