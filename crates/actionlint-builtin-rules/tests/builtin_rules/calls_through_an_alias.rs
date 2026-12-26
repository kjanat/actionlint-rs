use actionlint_project_model::Project;

use crate::common::ProjectFixture;
use crate::common::findings;
use crate::common::texts;

fn project_with_two_calls_of_each_action() -> Project {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "ci.yml",
        include_str!("testdata/calls_through_an_alias/steps-workflow.yml"),
    );
    fixture.remote_manifest(
        "dtolnay",
        "rust-toolchain",
        "stable",
        "dtolnay/rust-toolchain@stable",
        include_str!("testdata/calls_through_an_alias/rust-toolchain-action.yml"),
    );
    fixture.remote_manifest(
        "octo",
        "shared",
        "v1",
        "octo/shared@v1",
        include_str!("testdata/calls_through_an_alias/shared-action.yml"),
    );
    fixture.build()
}

/// The step at the anchor supplies the input, has an id or calls the same action.
#[test]
fn a_finding_about_one_step_stands_at_the_alias_that_names_its_action() {
    let project = project_with_two_calls_of_each_action();
    let of_rule = |rule: &str| findings(&project, rule);
    similar_asserts::assert_eq!(
        actual: [
            texts(&of_rule("required-input")),
            texts(&of_rule("action-replaceable-by-runner-tool")),
            texts(&of_rule("unpinned-reference-inside-called-file")),
        ],
        expected: [
            vec![("ci.yml", "required-input-not-supplied", "*Shared")],
            vec![("ci.yml", "runner-tool-does-the-same", "*Toolchain")],
            vec![
                (
                    "ci.yml",
                    "unpinned-call-runs-unpinned-action",
                    "&Shared octo/shared@v1",
                ),
                ("ci.yml", "unpinned-call-runs-unpinned-action", "*Shared"),
            ],
        ]
    );
}

#[test]
fn an_input_or_a_secret_that_one_job_lacks_is_reported_at_the_alias_that_names_its_workflow() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "ci.yml",
        include_str!("testdata/calls_through_an_alias/jobs-workflow.yml"),
    );
    let release = fixture.workflow(
        ".github/workflows/release.yml",
        include_str!("testdata/calls_through_an_alias/release-workflow.yml"),
    );
    fixture.resolve_jobs_to_workflow("./.github/workflows/release.yml", release);
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), "workflow-call")),
        expected: [
            ("ci.yml", "required-input-not-supplied", "*Release"),
            ("ci.yml", "required-secret-not-supplied", "*Release"),
        ]
    );
}
