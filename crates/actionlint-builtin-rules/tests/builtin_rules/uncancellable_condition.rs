use actionlint_builtin_rules::builtin_rule_set;
use actionlint_diagnostic::FixApplicability;
use actionlint_rule_analysis::project_analysis::analyze;
use indoc::indoc;

use crate::common::{ProjectFixture, workflow_findings};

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
    let cases: [(&str, &str, &[&str]); 19] = [
        ("${{ always() }}", "", &["${{ always() }}"]),
        ("always()", "", &["always()"]),
        ("${{ always() && !cancelled() }}", "", &[]),
        (
            "${{ always() && cancelled() }}",
            "",
            &["${{ always() && cancelled() }}"],
        ),
        (
            "${{ always() || !cancelled() }}",
            "",
            &["${{ always() || !cancelled() }}"],
        ),
        (
            "${{ (always()) && failure() }}",
            "",
            &["${{ (always()) && failure() }}"],
        ),
        ("${{ (always()) && !cancelled() }}", "", &[]),
        ("${{ always() && null }}", "", &[]),
        ("${{ always() && (0 || 0.0 || '') }}", "", &[]),
        (
            "${{ always() && github.ref == 'refs/heads/main' }}",
            "",
            &["${{ always() && github.ref == 'refs/heads/main' }}"],
        ),
        ("${{ success() }}", "", &[]),
        ("${{ always(1) }}", "", &[]),
        ("'always()'", "", &["'always()'"]),
        ("x ${{ always() }}", "", &[]),
        ("''", "", &[]),
        (
            "${{ always() && unknownfn() }}",
            "",
            &["${{ always() && unknownfn() }}"],
        ),
        ("${{ always( }}", "", &[]),
        ("", "${{ always() }}", &[]),
        ("", "always() && !cancelled()", &[]),
    ];
    let actual: Vec<(&str, &str, Vec<String>)> = cases
        .iter()
        .map(|(job_condition, step_condition, _)| {
            (
                *job_condition,
                *step_condition,
                workflow_findings(&workflow(job_condition, step_condition), RULE)
                    .into_iter()
                    .map(|finding| finding.text)
                    .collect(),
            )
        })
        .collect();
    let expected: Vec<(&str, &str, Vec<String>)> = cases
        .iter()
        .map(|(job_condition, step_condition, texts)| {
            (
                *job_condition,
                *step_condition,
                texts.iter().map(|text| (*text).to_owned()).collect(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
    let findings = workflow_findings(&workflow("${{ always() }}", ""), RULE);
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (
                finding.document.as_str(),
                finding.code.as_str(),
                finding.text.as_str(),
                finding.message.as_str(),
                finding.help.as_deref(),
            ))
            .collect::<Vec<_>>(),
        expected: vec![(
            "workflow.yml",
            "job-runs-after-cancellation",
            "${{ always() }}",
            "this job can still run after the workflow is cancelled, because always() ignores cancellation",
            Some("use !cancelled() unless the job must clean up or report after cancellation"),
        )],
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
    similar_asserts::assert_eq!(
        actual: fixed("${{ always() }}"),
        expected: Some((
            workflow("${{ !cancelled() }}", ""),
            FixApplicability::NeedsReview
        ))
    );
    similar_asserts::assert_eq!(
        actual: fixed("always()"),
        expected: Some((
            workflow("${{ !cancelled() }}", ""),
            FixApplicability::NeedsReview
        ))
    );
    similar_asserts::assert_eq!(
        actual: fixed("${{ always( ) }}"),
        expected: Some((
            workflow("${{ !cancelled() }}", ""),
            FixApplicability::NeedsReview
        ))
    );
    similar_asserts::assert_eq!(actual: fixed("${{ always() || !cancelled() }}"), expected: None);
}

/// GitHub parses the text of a job condition in one string literal: run 51735183167.
#[test]
fn an_always_call_in_a_string_literal_is_replaced_together_with_the_literal() {
    similar_asserts::assert_eq!(
        actual: fixed("${{ 'always()' }}"),
        expected: Some((
            workflow("${{ !cancelled() }}", ""),
            FixApplicability::NeedsReview
        ))
    );
}
