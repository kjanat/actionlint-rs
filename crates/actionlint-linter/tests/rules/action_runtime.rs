use crate::common::applied_fix;
use crate::common::applied_manifest_fixes;
use crate::common::manifest_findings;
use actionlint_diagnostics::FixApplicability;
use indoc::formatdoc;
use indoc::indoc;

const RULE: &str = "action-runtime";

fn manifest_with_runtime(using: &str) -> String {
    formatdoc! {r#"
        name: n
        description: d
        runs:
          using: {using}
          main: index.js
    "#}
}

#[test]
fn fix_rewrites_old_node_runtime_to_node24() {
    similar_asserts::assert_eq!(
        actual: applied_manifest_fixes(&manifest_with_runtime("node20"), RULE),
        expected: [applied_fix(
            r#"Replace "node20" with "node24""#,
            FixApplicability::Safe,
            &manifest_with_runtime("node24"),
            &[]
        )]
    );
}

#[test]
fn quoted_or_aliased_runtime_gets_no_fix() {
    let aliased = indoc! {r#"
        name: n
        description: &runtime node12
        runs:
          using: *runtime
          main: index.js
    "#};
    for manifest in [manifest_with_runtime("'node16'").as_str(), aliased] {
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
