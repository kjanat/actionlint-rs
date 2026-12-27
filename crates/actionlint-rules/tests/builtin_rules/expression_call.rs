use crate::common::applied_fix;
use crate::common::applied_workflow_fixes;
use crate::common::texts;
use crate::common::workflow_findings;
use actionlint_diagnostics::FixApplicability;
use indoc::formatdoc;

const RULE: &str = "expression-call";

fn workflow_with_step_condition(condition: &str) -> String {
    formatdoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo
                if: ${{{{ {condition} }}}}
    "#}
}

#[test]
fn a_function_without_arguments_named_without_a_call_gets_parentheses() {
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(&workflow_with_step_condition("failure || success"), RULE),
        expected: [
            applied_fix(
                r#"Write "failure()""#,
                FixApplicability::Safe,
                &workflow_with_step_condition("failure() || success"),
                &["missing-call"]
            ),
            applied_fix(
                r#"Write "success()""#,
                FixApplicability::Safe,
                &workflow_with_step_condition("failure || success()"),
                &["missing-call"]
            ),
        ]
    );
}

#[test]
fn a_function_that_takes_arguments_named_without_a_call_gets_no_fix() {
    let text = workflow_with_step_condition("contains");
    similar_asserts::assert_eq!(
        actual: texts(&workflow_findings(&text, RULE)),
        expected: [("workflow.yml", "missing-call", "contains")]
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(&text, RULE), expected: []);
}
