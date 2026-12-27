use crate::common::applied_fix;
use crate::common::applied_manifest_fixes;
use crate::common::manifest_findings;
use actionlint_diagnostics::FixApplicability;
use indoc::formatdoc;
use indoc::indoc;

const RULE: &str = "action-runtime";

fn manifest_running_with(using: &str) -> String {
    formatdoc! {r#"
        name: n
        description: d
        runs:
          using: {using}
          main: index.js
    "#}
}

#[test]
fn a_replaced_node_runtime_is_rewritten_to_node24() {
    similar_asserts::assert_eq!(
        actual: applied_manifest_fixes(&manifest_running_with("node20"), RULE),
        expected: [applied_fix(
            r#"Replace "node20" with "node24""#,
            FixApplicability::Safe,
            &manifest_running_with("node24"),
            &[]
        )]
    );
}

#[test]
fn a_quoted_or_aliased_runtime_is_reported_without_a_fix() {
    let aliased = indoc! {r#"
        name: n
        description: &runtime node12
        runs:
          using: *runtime
          main: index.js
    "#};
    for manifest in [manifest_running_with("'node16'").as_str(), aliased] {
        similar_asserts::assert_eq!(
            actual: manifest_findings(manifest, RULE)
                .into_iter()
                .map(|finding| finding.code)
                .collect::<Vec<_>>(),
            expected: ["runtime-replaced-by-node24"]
        );
        similar_asserts::assert_eq!(actual: applied_manifest_fixes(manifest, RULE), expected: []);
    }
}
