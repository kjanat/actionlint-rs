use crate::common::{applied_fix, applied_workflow_fixes, texts, workflow_findings};
use actionlint_diagnostic::FixApplicability;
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
