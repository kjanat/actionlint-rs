use crate::common::{ProjectFixture, findings, texts, workflow_findings};

fn job_step(runs_on: &str, steps: &str) -> String {
    format!("on: push\njobs:\n  test:\n    runs-on: {runs_on}\n    steps:\n{steps}")
}

#[test]
fn container_action_runner_follows_the_go_runner_cases() {
    let count = |runs_on: &str, steps: &str| {
        workflow_findings(&job_step(runs_on, steps), "container-action-runner").len()
    };
    let docker = "      - uses: docker://alpine:3\n";
    assert_eq!(count("windows-latest", docker), 1);
    assert_eq!(count("macos-latest", docker), 1);
    assert_eq!(count("ubuntu-slim", docker), 1);
    assert_eq!(count("ubuntu-latest", docker), 0);
    assert_eq!(count("${{ inputs.runner }}", docker), 0);
    assert_eq!(
        count(
            "windows-latest",
            "      - if: runner.os == 'Linux'\n        uses: docker://alpine:3\n"
        ),
        0
    );
    assert_eq!(
        count(
            "windows-latest",
            "      - if: success() && runner.os == 'Linux'\n        uses: docker://alpine:3\n"
        ),
        0
    );
    assert_eq!(
        count(
            "windows-latest",
            "      - run: docker --host tcp://builder.example:2376 run alpine:3\n"
        ),
        0
    );
    let slim = workflow_findings(&job_step("ubuntu-slim", docker), "container-action-runner");
    assert_eq!(
        slim[0].code,
        "container-action-on-runner-without-docker-daemon"
    );
}

#[test]
fn container_action_runner_reports_job_steps_and_composite_steps() {
    let mut fixture = ProjectFixture::new();
    let workflow = fixture.workflow(
        "workflow.yml",
        &job_step(
            "windows-latest",
            "      - uses: ./docker-action\n      - uses: ./composite\n      - uses: ./node-action\n",
        ),
    );
    let docker = fixture.manifest(
        "docker-action/action.yml",
        "name: n\ndescription: d\nruns:\n  using: docker\n  image: Dockerfile\n",
    );
    let node = fixture.manifest(
        "node-action/action.yml",
        "name: n\ndescription: d\nruns:\n  using: node24\n  main: index.js\n",
    );
    let caller = fixture.caller_steps(workflow, "./composite")[0];
    let composite = fixture.manifest_called_by(
        "composite/action.yml",
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - uses: docker://alpine:3\n",
        caller,
    );
    fixture.resolve_all_to_manifest("./docker-action", docker, "docker-action");
    fixture.resolve_all_to_manifest("./node-action", node, "node-action");
    fixture.resolve_all_to_manifest("./composite", composite, "composite");
    let findings = findings(&fixture.build(), "container-action-runner");
    assert_eq!(
        texts(&findings),
        [
            (
                "workflow.yml",
                "container-action-on-runner-without-linux",
                "./docker-action"
            ),
            (
                "composite/action.yml",
                "container-action-on-runner-without-linux",
                "docker://alpine:3"
            ),
        ]
    );
    assert_eq!(
        findings[0].message,
        "\"./docker-action\" is a Docker container action, which runs only on Linux, and runs-on selects a Windows runner"
    );
}

#[test]
fn local_action_pre_hook_reports_own_and_nested_pre_hooks() {
    let mut fixture = ProjectFixture::new();
    let workflow = fixture.workflow(
        "workflow.yml",
        &job_step(
            "ubuntu-latest",
            "      - uses: ./with-pre\n      - uses: ./without-pre\n      - uses: ./composite\n      - uses: ./docker-pre\n",
        ),
    );
    let with_pre = fixture.manifest(
        "with-pre/action.yml",
        "name: n\ndescription: d\nruns:\n  using: node24\n  main: index.js\n  pre: pre.js\n",
    );
    let without_pre = fixture.manifest(
        "without-pre/action.yml",
        "name: n\ndescription: d\nruns:\n  using: node24\n  main: index.js\n  post: post.js\n",
    );
    let docker_pre = fixture.manifest(
        "docker-pre/action.yml",
        "name: n\ndescription: d\nruns:\n  using: docker\n  image: Dockerfile\n  pre-entrypoint: pre.sh\n",
    );
    let caller = fixture.caller_steps(workflow, "./composite")[0];
    let composite = fixture.manifest_called_by(
        "composite/action.yml",
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - uses: ./without-pre\n    - uses: ./with-pre\n",
        caller,
    );
    fixture.resolve_all_to_manifest("./with-pre", with_pre, "with-pre");
    fixture.resolve_all_to_manifest("./without-pre", without_pre, "without-pre");
    fixture.resolve_all_to_manifest("./docker-pre", docker_pre, "docker-pre");
    fixture.resolve_all_to_manifest("./composite", composite, "composite");
    let findings = findings(&fixture.build(), "local-action-pre-hook");
    assert_eq!(
        texts(&findings),
        [
            (
                "workflow.yml",
                "pre-hook-of-local-action-skipped",
                "./with-pre"
            ),
            (
                "workflow.yml",
                "pre-hook-of-local-action-skipped",
                "./composite"
            ),
            (
                "workflow.yml",
                "pre-hook-of-local-action-skipped",
                "./docker-pre"
            ),
            (
                "composite/action.yml",
                "pre-hook-of-local-action-skipped",
                "./with-pre"
            ),
        ]
    );
    assert_eq!(
        findings[0].message,
        "the runner skips the pre hook of \"./with-pre\", because the step calls it with ./; run its setup in an earlier step, or call the action by repository and ref"
    );
    assert_eq!(
        findings[1].message,
        "the runner skips the pre hook of \"./with-pre\" inside \"./composite\", because the step calls the composite action with ./; run its setup in an earlier step, or call the action by repository and ref"
    );
}

#[test]
fn missing_local_action_follows_the_workspace_checkout() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        "on: push\njobs:\n  first:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./missing-action\n      - uses: ./missing-action\n      - uses: $/missing-action\n  checked-out:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v6\n      - uses: ./other-missing\n  self-hosted:\n    runs-on: self-hosted\n    steps:\n      - uses: ./other-missing\n",
    );
    fixture.manifest(
        "action.yml",
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - uses: $/missing-action\n",
    );
    fixture.record_nothing_found("./missing-action");
    fixture.record_nothing_found("$/missing-action");
    fixture.record_nothing_found("./other-missing");
    let findings = findings(&fixture.build(), "missing-local-action");
    assert_eq!(
        texts(&findings),
        [
            (
                "workflow.yml",
                "local-action-before-checkout",
                "./missing-action"
            ),
            ("workflow.yml", "local-action-not-found", "$/missing-action"),
            ("workflow.yml", "local-action-not-found", "./other-missing"),
            ("action.yml", "local-action-not-found", "$/missing-action"),
        ]
    );
    assert_eq!(
        findings[2].message,
        "\"./other-missing\" names directory \"other-missing\", which has no action.yml, action.yaml or Dockerfile in this repository, and the step runs on a checkout of this repository"
    );
}

// Ported from upstream/actionlint internal/development/tests/integration/workflow/testdata/err/self_repository_uses_invalid_path.out.
#[test]
fn a_reference_to_the_repository_root_names_the_root() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        "on: push\njobs:\n  action:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v6\n      - uses: ./\n      - uses: $//\n",
    );
    fixture.record_nothing_found("./");
    fixture.record_nothing_found("$//");
    let messages: Vec<String> = findings(&fixture.build(), "missing-local-action")
        .into_iter()
        .map(|finding| finding.message)
        .collect();
    assert_eq!(
        messages,
        [
            "\"./\" names the repository root, which has no action.yml, action.yaml or Dockerfile in this repository, and the step runs on a checkout of this repository",
            "\"$//\" names the repository root, which has no action.yml, action.yaml or Dockerfile in this repository",
        ]
    );
}
