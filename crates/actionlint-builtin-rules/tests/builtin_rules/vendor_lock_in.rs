use crate::common::ProjectFixture;
use crate::common::findings;
use crate::common::texts;
use crate::common::workflow_findings;
use indoc::formatdoc;
use indoc::indoc;

const MIRROR_OR_RUN_LOCALLY: &str =
    "mirror the action on GitHub, or check out its source and run it as a local action";

fn step_uses(uses: &str) -> Vec<(String, String, Option<String>)> {
    workflow_findings(
        &formatdoc!(
            r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: {uses}
            "#
        ),
        "vendor-lock-in",
    )
    .into_iter()
    .map(|finding| (finding.code, finding.message, finding.help))
    .collect()
}

#[test]
fn vendor_lock_in_follows_the_go_cases() {
    similar_asserts::assert_eq!(
        actual: step_uses("https://codeberg.org/mlugg/setup-zig@v2"),
        expected: [(
            "repository-url-in-uses".to_owned(),
            "uses can only load from GitHub, \"https://codeberg.org/mlugg/setup-zig@v2\" is somewhere else".to_owned(),
            Some(MIRROR_OR_RUN_LOCALLY.to_owned())
        )]
    );
    similar_asserts::assert_eq!(
        actual: step_uses("https://github.com/mlugg/setup-zig@v2"),
        expected: [(
            "repository-url-in-uses".to_owned(),
            "\"https://github.com/mlugg/setup-zig@v2\" is a URL, write it as owner/repo@ref".to_owned(),
            None
        )]
    );
    similar_asserts::assert_eq!(
        actual: step_uses("https://github.com/mlugg/setup-zig"),
        expected: [(
            "repository-url-in-uses".to_owned(),
            "\"https://github.com/mlugg/setup-zig\" is a URL, write it as owner/repo@ref".to_owned(),
            None
        )]
    );
    similar_asserts::assert_eq!(actual: step_uses("mlugg/setup-zig@v2"), expected: []);
    similar_asserts::assert_eq!(actual: step_uses("docker://codeberg.org/team/image:v2"), expected: []);
    let http = step_uses("http://github.com/mlugg/setup-zig@v2").remove(0);
    similar_asserts::assert_eq!(
        actual: http.1,
        expected: "\"http://github.com/mlugg/setup-zig@v2\" is a URL, write it as owner/repo@ref"
    );
    similar_asserts::assert_eq!(actual: http.2.as_deref(), expected: None);
}

#[test]
fn vendor_lock_in_reports_job_steps_composite_steps_and_workflow_calls() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: https://github.com/actions/checkout@v6
              call:
                uses: https://github.com/example/repo/.github/workflows/build.yml@v1
        "#},
    );
    fixture.manifest(
        "action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - uses: https://gitlab.com/owner/repo@v1
        "#},
    );
    let findings = findings(&fixture.build(), "vendor-lock-in");
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            (
                "workflow.yml",
                "repository-url-in-uses",
                "https://github.com/actions/checkout@v6"
            ),
            (
                "workflow.yml",
                "repository-url-in-uses",
                "https://github.com/example/repo/.github/workflows/build.yml@v1"
            ),
            (
                "action.yml",
                "repository-url-in-uses",
                "https://gitlab.com/owner/repo@v1"
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[1].help.as_deref(),
        expected: None
    );
}
