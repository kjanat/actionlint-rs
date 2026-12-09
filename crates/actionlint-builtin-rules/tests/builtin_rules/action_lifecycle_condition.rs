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
                "the runner evaluates pre-if only for a pre script, and runs has no pre".to_owned(),
                Some("add runs.pre, or remove runs.pre-if".to_owned()),
            ),
            (
                "post-if-without-post".to_owned(),
                "success()".to_owned(),
                "the runner evaluates post-if only for a post script, and runs has no post"
                    .to_owned(),
                Some("add runs.post, or remove runs.post-if".to_owned()),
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
            "the runner evaluates pre-if only for a pre-entrypoint, and runs has no pre-entrypoint"
                .to_owned(),
            Some("add runs.pre-entrypoint, or remove runs.pre-if".to_owned()),
        )]
    );
}
