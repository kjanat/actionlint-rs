use actionlint_analysis_engine::analyze;
use actionlint_builtin_rules::builtin_rule_set;
use actionlint_diagnostic::Diagnostic;
use actionlint_project_model::{
    DocumentKind, DocumentRole, Project, ProjectBuilder, UsesResolution,
};
use actionlint_suppression_policy::{SuppressionPolicy, apply_policy};
use indoc::indoc;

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
            ["missing-local-action", "workflow-call"].contains(&diagnostic.rule().as_str())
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
    let rules = builtin_rule_set().unwrap();
    let analysis = analyze(&project, &rules);
    let outcome = apply_policy(
        &project,
        &rules.declarations(),
        analysis.diagnostics,
        &analysis.completeness,
        &SuppressionPolicy::default(),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: codes_and_texts(&project, &outcome.diagnostics),
        expected: [
            (
                "missing-local-action/local-action-before-checkout".to_owned(),
                "./running".to_owned()
            ),
            (
                "workflow-call/input-value-does-not-match-input-type".to_owned(),
                "many".to_owned()
            ),
        ]
    );
}
