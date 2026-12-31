use crate::common::ProjectFixture;
use crate::common::applied_fix;
use crate::common::applied_workflow_fixes;
use crate::common::finding_verdicts;
use crate::common::texts;
use crate::common::workflow_findings;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::Severity;
use indoc::formatdoc;

const RULE: &str = "events";

fn workflow_with_pull_request_types(types: &str) -> String {
    formatdoc! {r#"
        on:
          pull_request:
            types: [{types}]
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo
    "#}
}

#[test]
fn a_misspelled_activity_type_is_renamed_to_its_one_close_spelling() {
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(&workflow_with_pull_request_types("opend, Closed"), RULE),
        expected: [
            applied_fix(
                r#"Rename "opend" to "opened""#,
                FixApplicability::NeedsReview,
                &workflow_with_pull_request_types("opened, Closed"),
                &["activity-type-not-of-event"]
            ),
            applied_fix(
                r#"Rename "Closed" to "closed""#,
                FixApplicability::Safe,
                &workflow_with_pull_request_types("opend, closed"),
                &["activity-type-not-of-event"]
            ),
        ]
    );
}

#[test]
fn an_activity_type_equally_close_to_two_types_gets_no_rename() {
    let text = workflow_with_pull_request_types("eopened");
    similar_asserts::assert_eq!(
        actual: texts(&workflow_findings(&text, RULE)),
        expected: [("workflow.yml", "activity-type-not-of-event", "eopened")]
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(&text, RULE), expected: []);
}

#[test]
fn a_repeated_activity_type_gets_one_warning() {
    let text = workflow_with_pull_request_types("opened, reopened, reopened");
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", &text);
    let findings = finding_verdicts(&fixture.build(), RULE);
    similar_asserts::assert_eq!(actual: findings.len(), expected: 1);
    similar_asserts::assert_eq!(actual: findings[0].code, expected: "duplicate-activity-type");
    similar_asserts::assert_eq!(actual: findings[0].text, expected: "reopened");
    similar_asserts::assert_eq!(actual: findings[0].severity, expected: Severity::Warning);
}
