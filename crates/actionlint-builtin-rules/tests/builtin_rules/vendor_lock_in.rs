use crate::common::{ProjectFixture, findings, texts, workflow_findings};
use indoc::{formatdoc, indoc};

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
    assert_eq!(
        step_uses("https://codeberg.org/mlugg/setup-zig@v2"),
        [(
            "repository-url-in-uses".to_owned(),
            "uses names a repository on host \"codeberg.org\" by URL, and GitHub Actions reads only owner/repo[/path]@ref from github.com".to_owned(),
            Some(MIRROR_OR_RUN_LOCALLY.to_owned())
        )]
    );
    assert_eq!(
        step_uses("https://github.com/mlugg/setup-zig@v2"),
        [(
            "repository-url-in-uses".to_owned(),
            "uses names the repository by its github.com URL, and GitHub Actions reads only owner/repo[/path]@ref".to_owned(),
            Some("write \"mlugg/setup-zig@v2\"".to_owned())
        )]
    );
    assert_eq!(step_uses("mlugg/setup-zig@v2"), []);
    assert_eq!(step_uses("docker://codeberg.org/team/image:v2"), []);
    let http = step_uses("http://github.com/mlugg/setup-zig@v2").remove(0);
    assert_eq!(
        http.1,
        "uses names a repository on host \"github.com\" by URL, and GitHub Actions reads only owner/repo[/path]@ref from github.com"
    );
    assert_eq!(http.2.as_deref(), Some(MIRROR_OR_RUN_LOCALLY));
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
    assert_eq!(
        texts(&findings),
        [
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
    assert_eq!(
        findings[1].help.as_deref(),
        Some("write \"example/repo/.github/workflows/build.yml@v1\"")
    );
}
