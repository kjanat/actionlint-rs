use crate::common::{ProjectFixture, findings, texts};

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
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "deprecated-input-supplied", "packages_dir"),
            (
                "workflow.yml",
                "deprecated-input-supplied",
                "repository_url"
            ),
        ]
    );
    assert_eq!(
        findings[0].message,
        "action \"pypa/gh-action-pypi-publish@release/v1\" deprecates input \"packages_dir\", and the runner warns when a step supplies it: The inputs have been normalized to use kebab-case. Use `packages-dir` instead"
    );
}

#[test]
fn deprecated_input_reports_job_steps_and_composite_steps() {
    let mut fixture = ProjectFixture::new();
    let workflow = fixture.workflow(
        "workflow.yml",
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./old\n        with:\n          Token: x\n          current: y\n      - uses: ./composite\n",
    );
    let old = fixture.manifest(
        "old/action.yml",
        "name: n\ndescription: d\ninputs:\n  token:\n    description: t\n    deprecationMessage: ''\n  current:\n    description: c\nruns:\n  using: node24\n  main: index.js\n",
    );
    let caller = fixture.caller_steps(workflow, "./composite")[0];
    let composite = fixture.manifest_called_by(
        "composite/action.yml",
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - uses: ./old\n      with:\n        token: z\n",
        caller,
    );
    fixture.resolve_all_to_manifest("./old", old, "old");
    fixture.resolve_all_to_manifest("./composite", composite, "composite");
    let findings = findings(&fixture.build(), "deprecated-input");
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "deprecated-input-supplied", "Token"),
            ("composite/action.yml", "deprecated-input-supplied", "token"),
        ]
    );
    assert_eq!(
        findings[0].message,
        "action \"./old\" deprecates input \"Token\", and the runner warns when a step supplies it"
    );
}

#[test]
fn container_action_override_precedence_follows_the_runner_choice() {
    let mut fixture = ProjectFixture::new();
    let workflow = fixture.workflow(
        "workflow.yml",
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./both\n        with:\n          entrypoint: /bin/sh\n          args: -c true\n      - uses: ./empty-entrypoint\n        with:\n          entryPoint: /bin/sh\n          args: x\n      - uses: ./declared\n        with:\n          args: x\n      - uses: ./composite\n",
    );
    let both = fixture.manifest(
        "both/action.yml",
        "name: n\ndescription: d\nruns:\n  using: docker\n  image: Dockerfile\n  entrypoint: /entry.sh\n  args: []\n",
    );
    let empty_entrypoint = fixture.manifest(
        "empty-entrypoint/action.yml",
        "name: n\ndescription: d\nruns:\n  using: docker\n  image: Dockerfile\n  entrypoint: ''\n",
    );
    let declared = fixture.manifest(
        "declared/action.yml",
        "name: n\ndescription: d\ninputs:\n  args:\n    description: a\nruns:\n  using: docker\n  image: Dockerfile\n  args: ['${{ inputs.args }}']\n",
    );
    let caller = fixture.caller_steps(workflow, "./composite")[0];
    let composite = fixture.manifest_called_by(
        "composite/action.yml",
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - uses: ./both\n      with:\n        args: y\n",
        caller,
    );
    fixture.resolve_all_to_manifest("./both", both, "both");
    fixture.resolve_all_to_manifest("./empty-entrypoint", empty_entrypoint, "empty-entrypoint");
    fixture.resolve_all_to_manifest("./declared", declared, "declared");
    fixture.resolve_all_to_manifest("./composite", composite, "composite");
    let findings = findings(&fixture.build(), "container-action-override-precedence");
    assert_eq!(
        texts(&findings),
        [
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
    assert_eq!(
        findings[0].message,
        "the runner takes runs.entrypoint from the manifest of \"./both\" and ignores with.entrypoint; set the command through the inputs the manifest reads"
    );
}
