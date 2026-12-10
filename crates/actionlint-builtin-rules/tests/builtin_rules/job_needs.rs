use crate::common::{applied_fix, applied_workflow_fixes, texts, workflow_findings};
use actionlint_diagnostic::FixApplicability;
use indoc::formatdoc;

const RULE: &str = "job-needs";

fn workflow_with_jobs_and_needs(first: &str, second: &str, needs: &str) -> String {
    formatdoc! {r#"
        on: push
        jobs:
          {first}:
            runs-on: ubuntu-latest
            steps:
              - run: echo
          {second}:
            runs-on: ubuntu-latest
            steps:
              - run: echo
          deploy:
            needs: [{needs}]
            runs-on: ubuntu-latest
            steps:
              - run: echo
    "#}
}

#[test]
fn a_needed_job_id_one_edit_from_a_job_is_renamed_after_review() {
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(&workflow_with_jobs_and_needs("build", "test", "buld"), RULE),
        expected: [applied_fix(
            r#"Rename "buld" to "build""#,
            FixApplicability::NeedsReview,
            &workflow_with_jobs_and_needs("build", "test", "build"),
            &[]
        )]
    );
}

#[test]
fn a_needed_job_id_equally_close_to_two_jobs_gets_no_rename() {
    let text = workflow_with_jobs_and_needs("lint-a", "lint-b", "lint-c");
    similar_asserts::assert_eq!(
        actual: texts(&workflow_findings(&text, RULE)),
        expected: [("workflow.yml", "needs-unknown-job", "lint-c")]
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(&text, RULE), expected: []);
}
