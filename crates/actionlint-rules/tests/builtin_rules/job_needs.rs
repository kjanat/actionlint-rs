use crate::common::applied_fix;
use crate::common::applied_workflow_fixes;
use crate::common::texts;
use crate::common::workflow_findings;
use actionlint_diagnostics::FixApplicability;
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

#[test]
fn each_rejected_need_says_what_keeps_the_job_from_starting() {
    let text = indoc::indoc! {r#"
        on: push
        jobs:
          build: {runs-on: ubuntu-latest, steps: [{run: make}]}
          test: {needs: [buil, compile], runs-on: ubuntu-latest, steps: [{run: make}]}
          itself: {needs: itself, runs-on: ubuntu-latest, steps: [{run: make}]}
          a: {needs: b, runs-on: ubuntu-latest, steps: [{run: make}]}
          b: {needs: a, runs-on: ubuntu-latest, steps: [{run: make}]}
          behind: {needs: a, runs-on: ubuntu-latest, steps: [{run: make}]}
          one: {needs: two, runs-on: ubuntu-latest, steps: [{run: make}]}
          two: {needs: three, runs-on: ubuntu-latest, steps: [{run: make}]}
          three: {needs: one, runs-on: ubuntu-latest, steps: [{run: make}]}
    "#};
    similar_asserts::assert_eq!(
        actual: crate::common::workflow_findings(text, "job-needs")
            .into_iter()
            .map(|finding| finding.message)
            .collect::<Vec<_>>(),
        expected: [
            r#"Did you mean "build"? The workflow has no job "buil""#,
            r#"Job "test" needs "compile", but the workflow has no job with that ID"#,
            r#"Job "itself" needs itself, so it can't start"#,
            r#"Jobs "a" and "b" need each other, so neither can start"#,
            r#"Jobs "b" and "a" need each other, so neither can start"#,
            r#"Job "behind" needs "a", but "a" is part of a needs cycle and can't start"#,
            r#"Job "one" needs "two", but "two" also waits for "one" through other jobs"#,
            r#"Job "two" needs "three", but "three" also waits for "two" through other jobs"#,
            r#"Job "three" needs "one", but "one" also waits for "three" through other jobs"#,
        ]
    );
}
