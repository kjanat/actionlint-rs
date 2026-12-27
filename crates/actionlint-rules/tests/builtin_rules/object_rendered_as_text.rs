use crate::common::applied_fix;
use crate::common::applied_workflow_fixes;
use crate::common::workflow_findings;
use actionlint_diagnostics::FixApplicability;
use indoc::formatdoc;

fn workflow_echoing(expression: &str) -> String {
    formatdoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo "event ${{{{ {expression} }}}}"
    "#}
}

#[test]
fn an_object_written_into_text_is_converted_with_to_json_after_review() {
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(&workflow_echoing("github.event"), "object-rendered-as-text"),
        expected: [applied_fix(
            r#"Write "${{ toJSON(github.event) }}""#,
            FixApplicability::NeedsReview,
            &workflow_echoing("toJSON(github.event)"),
            &[]
        )]
    );
}

#[test]
fn every_secret_at_once_in_a_text_gets_the_advice_to_read_one_and_no_fix() {
    let text = workflow_echoing("secrets");
    similar_asserts::assert_eq!(
        actual: workflow_findings(&text, "object-rendered-as-text")
            .into_iter()
            .map(|finding| finding.help)
            .collect::<Vec<_>>(),
        expected: [Some(
            "use one secret, secrets.<name>".to_owned()
        )]
    );
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(&text, "object-rendered-as-text"),
        expected: []
    );
}
