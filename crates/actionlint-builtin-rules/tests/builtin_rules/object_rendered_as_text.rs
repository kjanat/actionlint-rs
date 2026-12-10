use crate::common::{applied_fix, applied_workflow_fixes};
use actionlint_diagnostic::FixApplicability;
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
