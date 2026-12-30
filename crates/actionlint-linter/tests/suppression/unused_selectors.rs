use actionlint_diagnostics::FixApplicability;
use actionlint_linter::suppression::SuppressionPolicy;
use actionlint_semantic::DocumentRole;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectBuilder;
use actionlint_workflow::model::DocumentKind;
use indoc::indoc;

use crate::outcome;

const WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      __job: # ignore[job-id-check/reserved-job-id, step-id-check]
        runs-on: ubuntu-latest
        steps:
          - run: echo
      .job: # actionlint-ignore step-id-check job-id-check
        runs-on: ubuntu-latest
        steps:
          - run: echo
      clean: # ignore step-id-check
        runs-on: ubuntu-latest
        steps:
          - run: echo
"#};

fn project_of(text: &str) -> Project {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            text,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    builder.build()
}

fn unused_suppression_codes(text: &str) -> Vec<String> {
    outcome(&project_of(text), &SuppressionPolicy::default())
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "unused-suppression")
        .map(|diagnostic| diagnostic.code().to_string())
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
struct FixResult {
    title: String,
    applicability: FixApplicability,
    fixed_text: String,
    unused_suppression_codes_after_fix: Vec<String>,
}

fn apply_unused_suppression_fixes(text: &str) -> Vec<FixResult> {
    outcome(&project_of(text), &SuppressionPolicy::default())
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "unused-suppression")
        .flat_map(|diagnostic| diagnostic.fixes())
        .map(|fix| {
            let mut fixed_text = text.to_owned();
            for edit in fix.edits().iter().rev() {
                fixed_text.replace_range(
                    edit.location.span.start().to_usize()..edit.location.span.end().to_usize(),
                    &edit.replacement,
                );
            }
            FixResult {
                title: fix.title().to_owned(),
                applicability: fix.applicability(),
                unused_suppression_codes_after_fix: unused_suppression_codes(&fixed_text),
                fixed_text,
            }
        })
        .collect()
}

#[test]
fn unused_selector_fix_removes_selector_or_whole_comment() {
    similar_asserts::assert_eq!(
        actual: unused_suppression_codes(WORKFLOW),
        expected: ["unused-suppression-selector"; 3]
    );
    let fix_result = |title: &str, written: &str, fixed: &str| FixResult {
        title: title.to_owned(),
        applicability: FixApplicability::Safe,
        fixed_text: WORKFLOW.replace(written, fixed),
        unused_suppression_codes_after_fix: vec!["unused-suppression-selector".to_owned(); 2],
    };
    similar_asserts::assert_eq!(
        actual: apply_unused_suppression_fixes(WORKFLOW),
        expected: [
            fix_result(
                r#"Remove "step-id-check" from the suppression comment"#,
                "# ignore[job-id-check/reserved-job-id, step-id-check]",
                "# ignore[job-id-check/reserved-job-id]",
            ),
            fix_result(
                r#"Remove "step-id-check" from the suppression comment"#,
                "# actionlint-ignore step-id-check job-id-check",
                "# actionlint-ignore job-id-check",
            ),
            fix_result(
                "Remove the suppression comment",
                "clean: # ignore step-id-check",
                "clean:",
            ),
        ]
    );
}
