use crate::common::applied_fix;
use crate::common::applied_manifest_fixes;
use crate::common::applied_workflow_fixes;
use crate::common::manifest_findings;
use crate::common::texts;
use crate::common::workflow_findings;
use actionlint_diagnostics::FixApplicability;
use indoc::formatdoc;

const RULE: &str = "expression-reference";

fn workflow_echoing(expression: &str) -> String {
    formatdoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo "${{{{ {expression} }}}}"
    "#}
}

#[test]
fn a_misspelled_context_property_or_function_is_renamed_to_its_one_close_spelling() {
    for (written, title, fixed) in [
        ("githb.sha", r#"Rename "githb" to "github""#, "github.sha"),
        ("github.shaa", r#"Rename "shaa" to "sha""#, "github.sha"),
        (
            "contians(github.ref, 'main')",
            r#"Rename "contians" to "contains""#,
            "contains(github.ref, 'main')",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: applied_workflow_fixes(&workflow_echoing(written), RULE),
            expected: [applied_fix(
                title,
                FixApplicability::NeedsReview,
                &workflow_echoing(fixed),
                &[]
            )],
            "{written}"
        );
    }
}

#[test]
fn a_context_equally_close_to_two_contexts_gets_no_rename() {
    let text = workflow_echoing("jobz.build");
    similar_asserts::assert_eq!(
        actual: texts(&workflow_findings(&text, RULE)),
        expected: [("workflow.yml", "unknown-variable", "jobz")]
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(&text, RULE), expected: []);
}

#[test]
fn a_job_missing_from_needs_is_added_there_and_a_later_step_gets_no_fix() {
    for (needs, steps, reads_needs_itself) in [
        ("needs", "steps", true),
        ("(needs)", "((steps))", true),
        ("(needs || needs)", "(steps && steps)", false),
        (
            "case(true, needs, needs)",
            "case(true, steps, steps)",
            false,
        ),
    ] {
        let text = include_str!("fixtures/names-of-another-job-and-a-later-step-workflow.yml")
            .replace("NEEDS", needs)
            .replace("STEPS", steps);
        similar_asserts::assert_eq!(
            actual: texts(&workflow_findings(&text, RULE)),
            expected: [
                ("workflow.yml", "unknown-property", "build_release"),
                ("workflow.yml", "unknown-property", "get_version"),
            ],
            "{needs} {steps}"
        );
        similar_asserts::assert_eq!(
            actual: applied_workflow_fixes(&text, RULE),
            expected: reads_needs_itself
                .then(|| applied_fix(
                    r#"Add "build_release" to needs"#,
                    FixApplicability::NeedsReview,
                    &text.replace("needs: build-release", "needs: [build-release, build_release]"),
                    &["unknown-property"]
                ))
                .into_iter()
                .collect::<Vec<_>>(),
            "{needs} {steps}"
        );
    }
}

#[test]
fn a_name_after_steps_that_a_later_step_of_a_composite_action_has_gets_no_rename() {
    let text = include_str!("fixtures/name-of-a-later-step-action.yml");
    similar_asserts::assert_eq!(
        actual: texts(&manifest_findings(text, RULE)),
        expected: [("action.yml", "unknown-property", "get_version")]
    );
    similar_asserts::assert_eq!(actual: applied_manifest_fixes(text, RULE), expected: []);
}

#[test]
fn a_name_after_needs_that_no_job_has_is_renamed_to_the_needed_job() {
    let workflow = |name: &str| {
        include_str!("fixtures/result-of-a-needed-job-workflow.yml").replace("JOB_NAME", name)
    };
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(&workflow("build_release"), RULE),
        expected: [applied_fix(
            r#"Rename "build_release" to "build-release""#,
            FixApplicability::Safe,
            &workflow("build-release"),
            &[]
        )]
    );
}

fn workflow_with_matrix_axis_echoing(run: &str) -> String {
    formatdoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            strategy:
              matrix:
                1a: [x]
            steps:
              - run: {run}
    "#}
}

#[test]
fn a_property_close_to_a_name_that_starts_with_a_digit_is_renamed_to_bracket_access() {
    for (run, fixed) in [
        ("echo ${{ matrix.a1a }}", "echo ${{ matrix['1a'] }}"),
        (
            r#""echo ${{ matrix.a1a }}""#,
            r#""echo ${{ matrix['1a'] }}""#,
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: applied_workflow_fixes(&workflow_with_matrix_axis_echoing(run), RULE),
            expected: [applied_fix(
                r#"Rename "a1a" to "['1a']""#,
                FixApplicability::NeedsReview,
                &workflow_with_matrix_axis_echoing(fixed),
                &[]
            )],
            "{run}"
        );
    }
}

#[test]
fn a_property_close_to_a_name_that_starts_with_a_digit_gets_no_rename_where_yaml_reads_brackets_or_quotes()
 {
    for run in ["'echo ${{ matrix.a1a }}'", "[echo ${{ matrix.a1a }}]"] {
        similar_asserts::assert_eq!(
            actual: applied_workflow_fixes(&workflow_with_matrix_axis_echoing(run), RULE),
            expected: [],
            "{run}"
        );
    }
}

#[test]
fn a_property_in_a_condition_from_a_string_literal_is_renamed_only_without_new_quotes() {
    let workflow = |condition: &str| {
        include_str!("fixtures/matrix-property-in-a-string-literal-condition-workflow.yml")
            .replace("CONDITION", condition)
    };
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(&workflow("matrix.sytem == ''y''"), RULE),
        expected: [applied_fix(
            r#"Rename "sytem" to "system""#,
            FixApplicability::NeedsReview,
            &workflow("matrix.system == ''y''"),
            &[]
        )]
    );
    let bracket_access = workflow("matrix.a1a");
    similar_asserts::assert_eq!(
        actual: texts(&workflow_findings(&bracket_access, RULE)),
        expected: [("workflow.yml", "unknown-property", "a1a")]
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(&bracket_access, RULE), expected: []);
}
