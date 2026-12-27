use actionlint_analysis::legacy_rule_names::LegacyRuleNames;
use actionlint_analysis::project_analysis::analyze;
use actionlint_analysis::rule_declarations::DeclaredCode;
use actionlint_analysis::rule_declarations::RuleDeclaration;
use actionlint_analysis::suppression::SuppressionPolicy;
use actionlint_analysis::suppression::apply_policy;
use actionlint_diagnostics::Completeness;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::DiagnosticCode;
use actionlint_diagnostics::GithubRejection;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::UsesResolution;
use actionlint_workflow_documents::model::DocumentKind;
use indoc::indoc;

use crate::rules_declared_for_these_tests::rules_declared_for_these_tests;

const CALLER: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      skipped-job:
        if: false
        runs-on: ubuntu-latest
        steps:
          - uses: ./skipped-job
      skipped-step:
        runs-on: ubuntu-latest
        steps:
          - if: ${{ false }}
            uses: ./skipped-step
      running:
        runs-on: ubuntu-latest
        steps:
          - uses: ./running
      skipped-call:
        if: false
        uses: ./.github/workflows/called.yml
        with:
          count: many
"#};

const CALLED: &str = indoc! {r#"
    on:
      workflow_call:
        inputs:
          count:
            type: number
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - run: echo
"#};

fn project() -> Project {
    let mut builder = ProjectBuilder::new();
    let caller = builder
        .add_document(
            ".github/workflows/ci.yml",
            CALLER,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let called = builder
        .add_document(
            ".github/workflows/called.yml",
            CALLED,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let call = builder
        .uses_sites()
        .into_iter()
        .find(|site| {
            site.id.document == caller
                && site.specification.text.value == "./.github/workflows/called.yml"
        })
        .map(|site| site.id)
        .unwrap();
    builder
        .resolve_uses(call, UsesResolution::ReusableWorkflow(called))
        .unwrap();
    builder.build()
}

fn codes_and_texts(project: &Project, diagnostics: &[Diagnostic]) -> Vec<(String, String)> {
    diagnostics
        .iter()
        .filter(|diagnostic| {
            ["action-call-check", "workflow-call-check"].contains(&diagnostic.rule().as_str())
        })
        .map(|diagnostic| {
            (
                format!("{}/{}", diagnostic.rule(), diagnostic.code()),
                project
                    .source(diagnostic.origin().source)
                    .unwrap()
                    .slice(diagnostic.origin().span)
                    .unwrap()
                    .to_owned(),
            )
        })
        .collect()
}

/// GitHub skips a step or job under a constant-false `if`, and the run succeeds, so the run never
/// reaches a local action without a checkout there. A `with` value of the wrong type for a number
/// input fails the run at startup, also from a job with `if: ${{ false }}`.
#[test]
fn a_finding_of_a_skipped_step_or_job_is_dropped_and_one_at_startup_stays() {
    let project = project();
    let rules = rules_declared_for_these_tests();
    let analysis = analyze(&project, &rules);
    let outcome = apply_policy(
        &project,
        &rules.declarations(),
        LegacyRuleNames::default(),
        analysis.diagnostics,
        &analysis.completeness,
        &SuppressionPolicy::default(),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: codes_and_texts(&project, &outcome.diagnostics),
        expected: [
            (
                "action-call-check/local-action".to_owned(),
                "./running".to_owned()
            ),
            (
                "workflow-call-check/text-input-value".to_owned(),
                "many".to_owned()
            ),
        ]
    );
}

const GUARDED_PLACES: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      skipped:
        if: ${{ 'skipped-job-condition' && false }}
        runs-on: ubuntu-latest
        env:
          VALUE: skipped-job-env
        steps:
          - if: ${{ 'step-condition-in-skipped-job' && false }}
            run: echo
      running:
        runs-on: ubuntu-latest
        steps:
          - if: ${{ 'skipped-step-condition' && false }}
            env:
              VALUE: skipped-step-env
            run: echo skipped-step-script
"#};

fn place_finding(project: &Project, text: &str) -> Diagnostic {
    let document = project.documents()[0].source();
    let start = GUARDED_PLACES.find(text).unwrap();
    Diagnostic::new(
        RuleId::new("place-check").unwrap(),
        DiagnosticCode::new("place-failure").unwrap(),
        Severity::Error,
        Location {
            source: document.id(),
            span: Span::new(
                ByteOffset::from_usize(start).unwrap(),
                ByteOffset::from_usize(start + text.len()).unwrap(),
            )
            .unwrap(),
        },
        "place failure",
    )
    .with_github_rejection(Some(GithubRejection::WhereGithubEvaluatesThePlace))
}

/// GitHub evaluates the `if` of a job or step to decide whether it runs, so a failure in that
/// `if` happens whatever the `if` yields. The runner evaluates the `env` of a step before its
/// `if`. A constant-false job `if` skips the job's `env` and its steps, and a constant-false step
/// `if` skips the step's script.
#[test]
fn a_failure_in_the_if_of_a_skipped_job_or_step_stays_and_what_the_if_skips_is_dropped() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            GUARDED_PLACES,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let project = builder.build();
    let places = [
        "skipped-job-condition",
        "skipped-job-env",
        "step-condition-in-skipped-job",
        "skipped-step-condition",
        "skipped-step-env",
        "echo skipped-step-script",
    ];
    let declaration = RuleDeclaration::new(
        RuleId::new("place-check").unwrap(),
        "test rule",
        "DocumentFile",
        vec![DeclaredCode::new(
            DiagnosticCode::new("place-failure").unwrap(),
            Severity::Error,
        )],
        Vec::new(),
    )
    .unwrap();
    let outcome = apply_policy(
        &project,
        &[declaration],
        LegacyRuleNames::default(),
        places
            .iter()
            .map(|place| place_finding(&project, place))
            .collect(),
        &Completeness::complete(),
        &SuppressionPolicy::default(),
    )
    .unwrap();
    let kept: Vec<&str> = outcome
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "place-check")
        .map(|diagnostic| {
            project
                .source(diagnostic.origin().source)
                .unwrap()
                .slice(diagnostic.origin().span)
                .unwrap()
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: kept,
        expected: ["skipped-job-condition", "skipped-step-condition", "skipped-step-env"]
    );
}

const WORKFLOW_LEVEL_PLACES: &str = indoc! {r#"
    on:
      workflow_call:
        outputs:
          result:
            value: ${{ 'called-workflow-output' }}
    permissions: {}
    env:
      VALUE: workflow-env
    jobs:
      skipped:
        if: false
        runs-on: ubuntu-latest
        steps:
          - run: echo
"#};

/// A skipped job evaluates no workflow `env`. No source says when GitHub evaluates the outputs of
/// a called workflow, so a failure there stays.
#[test]
fn a_failure_at_a_workflow_level_place_without_a_known_guard_stays() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            WORKFLOW_LEVEL_PLACES,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let project = builder.build();
    let finding_at = |text: &str| {
        let start = WORKFLOW_LEVEL_PLACES.find(text).unwrap();
        Diagnostic::new(
            RuleId::new("place-check").unwrap(),
            DiagnosticCode::new("place-failure").unwrap(),
            Severity::Error,
            Location {
                source: project.documents()[0].source().id(),
                span: Span::new(
                    ByteOffset::from_usize(start).unwrap(),
                    ByteOffset::from_usize(start + text.len()).unwrap(),
                )
                .unwrap(),
            },
            "place failure",
        )
        .with_github_rejection(Some(GithubRejection::WhereGithubEvaluatesThePlace))
    };
    let declaration = RuleDeclaration::new(
        RuleId::new("place-check").unwrap(),
        "test rule",
        "DocumentFile",
        vec![DeclaredCode::new(
            DiagnosticCode::new("place-failure").unwrap(),
            Severity::Error,
        )],
        Vec::new(),
    )
    .unwrap();
    let outcome = apply_policy(
        &project,
        &[declaration],
        LegacyRuleNames::default(),
        vec![
            finding_at("called-workflow-output"),
            finding_at("workflow-env"),
        ],
        &Completeness::complete(),
        &SuppressionPolicy::default(),
    )
    .unwrap();
    let kept: Vec<&str> = outcome
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "place-check")
        .map(|diagnostic| {
            project
                .source(diagnostic.origin().source)
                .unwrap()
                .slice(diagnostic.origin().span)
                .unwrap()
        })
        .collect();
    similar_asserts::assert_eq!(actual: kept, expected: ["called-workflow-output"]);
}
