use crate::common::{ProjectFixture, findings, texts, workflow_findings};

fn step_uses(uses: &str) -> Vec<(String, String)> {
    workflow_findings(
        &format!(
            "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: {uses}\n"
        ),
        "vendor-lock-in",
    )
    .into_iter()
    .map(|finding| (finding.code, finding.message))
    .collect()
}

#[test]
fn vendor_lock_in_follows_the_go_cases() {
    assert_eq!(
        step_uses("https://codeberg.org/mlugg/setup-zig@v2"),
        [(
            "repository-url-in-uses".to_owned(),
            "uses names a repository on host \"codeberg.org\" by URL, and GitHub Actions reads only owner/repo[/path]@ref from github.com; mirror the action on GitHub, or check out its source and run it as a local action".to_owned()
        )]
    );
    assert_eq!(
        step_uses("https://github.com/mlugg/setup-zig@v2"),
        [(
            "repository-url-in-uses".to_owned(),
            "uses names the repository by its github.com URL, and GitHub Actions reads only owner/repo[/path]@ref; write \"mlugg/setup-zig@v2\"".to_owned()
        )]
    );
    assert_eq!(step_uses("mlugg/setup-zig@v2"), []);
    assert_eq!(step_uses("docker://codeberg.org/team/image:v2"), []);
    assert_eq!(
        step_uses("http://github.com/mlugg/setup-zig@v2")[0].1,
        "uses names a repository on host \"github.com\" by URL, and GitHub Actions reads only owner/repo[/path]@ref from github.com; mirror the action on GitHub, or check out its source and run it as a local action"
    );
}

#[test]
fn vendor_lock_in_reports_job_steps_composite_steps_and_workflow_calls() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: https://github.com/actions/checkout@v6\n  call:\n    uses: https://github.com/example/repo/.github/workflows/build.yml@v1\n",
    );
    fixture.manifest(
        "action.yml",
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - uses: https://gitlab.com/owner/repo@v1\n",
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
    assert!(
        findings[1]
            .message
            .ends_with("write \"example/repo/.github/workflows/build.yml@v1\"")
    );
}
