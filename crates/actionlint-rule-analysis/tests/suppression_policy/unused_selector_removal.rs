use actionlint_diagnostic::FixApplicability;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_rule_analysis::suppression::SuppressionPolicy;
use actionlint_workflow_documents::model::DocumentKind;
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
struct AppliedFix {
    title: String,
    applicability: FixApplicability,
    fixed_text: String,
    unused_suppression_codes_after_the_fix: Vec<String>,
}

fn each_unused_suppression_fix_applied(text: &str) -> Vec<AppliedFix> {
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
            AppliedFix {
                title: fix.title().to_owned(),
                applicability: fix.applicability(),
                unused_suppression_codes_after_the_fix: unused_suppression_codes(&fixed_text),
                fixed_text,
            }
        })
        .collect()
}

#[test]
fn an_unused_selector_beside_a_used_one_is_removed_alone_and_a_wholly_unused_comment_goes() {
    similar_asserts::assert_eq!(
        actual: unused_suppression_codes(WORKFLOW),
        expected: ["unused-suppression-selector"; 3]
    );
    let applied = |title: &str, written: &str, fixed: &str| AppliedFix {
        title: title.to_owned(),
        applicability: FixApplicability::Safe,
        fixed_text: WORKFLOW.replace(written, fixed),
        unused_suppression_codes_after_the_fix: vec!["unused-suppression-selector".to_owned(); 2],
    };
    similar_asserts::assert_eq!(
        actual: each_unused_suppression_fix_applied(WORKFLOW),
        expected: [
            applied(
                r#"Remove "step-id-check" from the suppression comment"#,
                "# ignore[job-id-check/reserved-job-id, step-id-check]",
                "# ignore[job-id-check/reserved-job-id]",
            ),
            applied(
                r#"Remove "step-id-check" from the suppression comment"#,
                "# actionlint-ignore step-id-check job-id-check",
                "# actionlint-ignore job-id-check",
            ),
            applied(
                "Remove the suppression comment",
                "clean: # ignore step-id-check",
                "clean:",
            ),
        ]
    );
}
