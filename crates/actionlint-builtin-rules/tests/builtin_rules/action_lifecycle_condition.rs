use crate::common::manifest_findings;
use indoc::indoc;

const RULE: &str = "action-lifecycle-condition";

fn wordings(text: &str) -> Vec<(String, String, String, Option<String>)> {
    manifest_findings(text, RULE)
        .into_iter()
        .map(|finding| (finding.code, finding.text, finding.message, finding.help))
        .collect()
}

#[test]
fn a_javascript_lifecycle_condition_without_its_script_has_no_effect() {
    similar_asserts::assert_eq!(
        actual: wordings(indoc! {r#"
            name: Greet
            description: Greet someone
            runs:
              using: node24
              main: index.js
              pre-if: always()
              post-if: success()
        "#}),
        expected: [
            (
                "pre-if-without-pre".to_owned(),
                "always()".to_owned(),
                "runs.pre-if is never read, the action has no runs.pre".to_owned(),
                None,
            ),
            (
                "post-if-without-post".to_owned(),
                "success()".to_owned(),
                "runs.post-if is never read, the action has no runs.post"
                    .to_owned(),
                None,
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: wordings(indoc! {r#"
            name: Greet
            description: Greet someone
            runs:
              using: node24
              main: index.js
              pre: setup.js
              pre-if: always()
              post: cleanup.js
              post-if: success()
        "#}),
        expected: []
    );
}

#[test]
fn a_container_lifecycle_condition_without_its_entrypoint_has_no_effect() {
    similar_asserts::assert_eq!(
        actual: wordings(indoc! {r#"
            name: Greet
            description: Greet someone
            runs:
              using: docker
              image: Dockerfile
              pre-if: always()
              post-entrypoint: /cleanup.sh
              post-if: success()
        "#}),
        expected: [(
            "pre-if-without-pre".to_owned(),
            "always()".to_owned(),
            "runs.pre-if is never read, the action has no runs.pre-entrypoint"
                .to_owned(),
            None,
        )]
    );
}
