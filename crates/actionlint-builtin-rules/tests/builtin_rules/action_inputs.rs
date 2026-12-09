use crate::common::{ProjectFixture, findings, texts};
use indoc::indoc;

#[test]
fn deprecated_input_reports_the_go_fixture_against_the_recorded_manifest() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        include_str!("testdata/action_inputs/err-deprecated_action_inputs.yaml"),
    );
    let manifest = fixture.manifest(
        "pypi-publish/action.yml",
        include_str!("testdata/action_inputs/pypi-publish-action.yml"),
    );
    fixture.resolve_all_to_manifest(
        "pypa/gh-action-pypi-publish@release/v1",
        manifest,
        "pypi-publish",
    );
    let findings = findings(&fixture.build(), "deprecated-input");
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            ("workflow.yml", "deprecated-input-supplied", "packages_dir"),
            (
                "workflow.yml",
                "deprecated-input-supplied",
                "repository_url"
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "action \"pypa/gh-action-pypi-publish@release/v1\" deprecates input \"packages_dir\", and the runner warns when a step supplies it"
    );
    similar_asserts::assert_eq!(
        actual: findings[0].help.as_deref(),
        expected: Some("The inputs have been normalized to use kebab-case. Use `packages-dir` instead")
    );
}

#[test]
fn deprecated_input_reports_job_steps_and_composite_steps() {
    let mut fixture = ProjectFixture::new();
    let workflow = fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: ./old
                    with:
                      Token: x
                      current: y
                  - uses: ./composite
        "#},
    );
    let old = fixture.manifest(
        "old/action.yml",
        indoc! {r#"
            name: n
            description: d
            inputs:
              token:
                description: t
                deprecationMessage: ''
              current:
                description: c
            runs:
              using: node24
              main: index.js
        "#},
    );
    let caller = fixture.caller_steps(workflow, "./composite")[0];
    let composite = fixture.manifest_called_by(
        "composite/action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - uses: ./old
                  with:
                    token: z
        "#},
        caller,
    );
    fixture.resolve_all_to_manifest("./old", old, "old");
    fixture.resolve_all_to_manifest("./composite", composite, "composite");
    let findings = findings(&fixture.build(), "deprecated-input");
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            ("workflow.yml", "deprecated-input-supplied", "Token"),
            ("composite/action.yml", "deprecated-input-supplied", "token"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "action \"./old\" deprecates input \"Token\", and the runner warns when a step supplies it"
    );
    similar_asserts::assert_eq!(actual: findings[0].help, expected: None);
}

#[test]
fn container_action_override_precedence_follows_the_runner_choice() {
    let mut fixture = ProjectFixture::new();
    let workflow = fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: ./both
                    with:
                      entrypoint: /bin/sh
                      args: -c true
                  - uses: ./empty-entrypoint
                    with:
                      entryPoint: /bin/sh
                      args: x
                  - uses: ./declared
                    with:
                      args: x
                  - uses: ./composite
        "#},
    );
    let both = fixture.manifest(
        "both/action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: docker
              image: Dockerfile
              entrypoint: /entry.sh
              args: []
        "#},
    );
    let empty_entrypoint = fixture.manifest(
        "empty-entrypoint/action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: docker
              image: Dockerfile
              entrypoint: ''
        "#},
    );
    let declared = fixture.manifest(
        "declared/action.yml",
        indoc! {r#"
            name: n
            description: d
            inputs:
              args:
                description: a
            runs:
              using: docker
              image: Dockerfile
              args: ['${{ inputs.args }}']
        "#},
    );
    let caller = fixture.caller_steps(workflow, "./composite")[0];
    let composite = fixture.manifest_called_by(
        "composite/action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - uses: ./both
                  with:
                    args: y
        "#},
        caller,
    );
    fixture.resolve_all_to_manifest("./both", both, "both");
    fixture.resolve_all_to_manifest("./empty-entrypoint", empty_entrypoint, "empty-entrypoint");
    fixture.resolve_all_to_manifest("./declared", declared, "declared");
    fixture.resolve_all_to_manifest("./composite", composite, "composite");
    let findings = findings(&fixture.build(), "container-action-override-precedence");
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            (
                "workflow.yml",
                "manifest-command-overrides-input",
                "entrypoint"
            ),
            ("workflow.yml", "manifest-command-overrides-input", "args"),
            (
                "composite/action.yml",
                "manifest-command-overrides-input",
                "args"
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "the runner takes runs.entrypoint from the manifest of \"./both\" and ignores with.entrypoint"
    );
    similar_asserts::assert_eq!(
        actual: findings[0].help.as_deref(),
        expected: Some("set the command through the inputs the manifest reads")
    );
}
