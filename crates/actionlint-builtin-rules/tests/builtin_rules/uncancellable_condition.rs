use actionlint_analysis_engine::analyze;
use actionlint_builtin_rules::builtin_rule_set;
use actionlint_diagnostic::FixApplicability;
use indoc::indoc;

use crate::common::{ProjectFixture, texts, workflow_findings};

const RULE: &str = "uncancellable-condition";

fn workflow(job_condition: &str, step_condition: &str) -> String {
    let mut text = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
    "#}
    .to_owned();
    if !job_condition.is_empty() {
        text.push_str(&format!("    if: {job_condition}\n"));
    }
    text.push_str(concat!(
        "    steps:\n",
        "      - uses: actions/checkout@v6\n",
    ));
    if !step_condition.is_empty() {
        text.push_str(&format!("        if: {step_condition}\n"));
    }
    text
}

/// Ported from `TestUncancellableCondition` in the Go implementation.
///
/// - [`uncancellable-condition_test.go`, line 18][uncancellable-condition-test]
///
/// [uncancellable-condition-test]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/suspicious/uncancellable-condition_test.go#L18
#[test]
fn job_conditions_that_survive_cancellation_are_reported() {
    for (job_condition, step_condition, expected) in [
        ("${{ always() }}", "", 1),
        ("always()", "", 1),
        ("${{ always() && !cancelled() }}", "", 0),
        ("${{ always() && cancelled() }}", "", 1),
        ("${{ always() || !cancelled() }}", "", 1),
        ("${{ (always()) && failure() }}", "", 1),
        ("${{ (always()) && !cancelled() }}", "", 0),
        ("${{ always() && null }}", "", 0),
        ("${{ always() && (0 || 0.0 || '') }}", "", 0),
        ("${{ always() && github.ref == 'refs/heads/main' }}", "", 1),
        ("${{ success() }}", "", 0),
        ("${{ always(1) }}", "", 0),
        ("'always()'", "", 1),
        ("x ${{ always() }}", "", 0),
        ("''", "", 0),
        ("${{ always() && unknownfn() }}", "", 1),
        ("${{ always( }}", "", 0),
        ("", "${{ always() }}", 0),
        ("", "always() && !cancelled()", 0),
    ] {
        assert_eq!(
            workflow_findings(&workflow(job_condition, step_condition), RULE).len(),
            expected,
            "{job_condition} {step_condition}"
        );
    }
    let findings = workflow_findings(&workflow("${{ always() }}", ""), RULE);
    assert_eq!(
        texts(&findings),
        [(
            "workflow.yml",
            "job-runs-after-cancellation",
            "${{ always() }}"
        )]
    );
    assert_eq!(
        findings[0].message,
        "this job can still run after the workflow is cancelled, because always() ignores cancellation"
    );
    assert_eq!(
        findings[0].help.as_deref(),
        Some("use !cancelled() unless the job must clean up or report after cancellation")
    );
}

fn fixed(job_condition: &str) -> Option<(String, FixApplicability)> {
    let text = workflow(job_condition, "");
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", &text);
    let project = fixture.build();
    let report = analyze(&project, &builtin_rule_set().unwrap());
    let diagnostic = report
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.rule().as_str() == RULE)?;
    let fix = diagnostic.fixes().first()?;
    let mut result = text.clone();
    for edit in fix.edits().iter().rev() {
        result.replace_range(
            edit.location.span.start().to_usize()..edit.location.span.end().to_usize(),
            &edit.replacement,
        );
    }
    Some((result, fix.applicability()))
}

/// Ported from `TestUncancellableConditionFix` in the Go implementation.
///
/// - [`uncancellable-condition_test.go`, line 83][uncancellable-condition-fix-test]
///
/// [uncancellable-condition-fix-test]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/suspicious/uncancellable-condition_test.go#L83
#[test]
fn a_standalone_always_call_is_replaced_by_a_cancellation_guard_after_review() {
    assert_eq!(
        fixed("${{ always() }}"),
        Some((
            workflow("${{ !cancelled() }}", ""),
            FixApplicability::NeedsReview
        ))
    );
    assert_eq!(
        fixed("always()"),
        Some((
            workflow("${{ !cancelled() }}", ""),
            FixApplicability::NeedsReview
        ))
    );
    assert_eq!(
        fixed("${{ always( ) }}"),
        Some((
            workflow("${{ !cancelled() }}", ""),
            FixApplicability::NeedsReview
        ))
    );
    assert_eq!(fixed("${{ always() || !cancelled() }}"), None);
}
