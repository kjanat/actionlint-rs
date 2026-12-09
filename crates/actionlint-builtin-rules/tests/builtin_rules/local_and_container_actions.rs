use actionlint_project_model::{
    DocumentKind, DocumentRole, ProjectBuilder, ReferenceUnavailability,
};
use indoc::{formatdoc, indoc};

use crate::common::{ProjectFixture, findings, manifest_findings, texts, workflow_findings};

fn job_step(runs_on: &str, steps: &str) -> String {
    formatdoc!(
        r#"
        on: push
        jobs:
          test:
            runs-on: {runs_on}
            steps:
        {steps}"#
    )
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
            concat!(
                "      - if: runner.os == 'Linux'\n",
                "        uses: docker://alpine:3\n",
            )
        ),
        0
    );
    assert_eq!(
        count(
            "windows-latest",
            concat!(
                "      - if: success() && runner.os == 'Linux'\n",
                "        uses: docker://alpine:3\n",
            )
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
    assert_eq!(
        slim[0].message,
        "\"docker://alpine:3\" is a Docker container action, and the ubuntu-slim runner has no Docker daemon to pull and run its image"
    );
}

#[test]
fn container_action_runner_reports_job_steps_and_composite_steps() {
    let mut fixture = ProjectFixture::new();
    let workflow = fixture.workflow(
        "workflow.yml",
        &job_step(
            "windows-latest",
            concat!(
                "      - uses: ./docker-action\n",
                "      - uses: ./composite\n",
                "      - uses: ./node-action\n",
            ),
        ),
    );
    let docker = fixture.manifest(
        "docker-action/action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: docker
              image: Dockerfile
        "#},
    );
    let node = fixture.manifest(
        "node-action/action.yml",
        indoc! {r#"
            name: n
            description: d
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
                - uses: docker://alpine:3
        "#},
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
            concat!(
                "      - uses: ./with-pre\n",
                "      - uses: ./without-pre\n",
                "      - uses: ./composite\n",
                "      - uses: ./docker-pre\n",
            ),
        ),
    );
    let with_pre = fixture.manifest(
        "with-pre/action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: node24
              main: index.js
              pre: pre.js
        "#},
    );
    let without_pre = fixture.manifest(
        "without-pre/action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: node24
              main: index.js
              post: post.js
        "#},
    );
    let docker_pre = fixture.manifest(
        "docker-pre/action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: docker
              image: Dockerfile
              pre-entrypoint: pre.sh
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
                - uses: ./without-pre
                - uses: ./with-pre
        "#},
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
        "the runner skips the pre hook of \"./with-pre\", because the step calls it with ./"
    );
    assert_eq!(
        findings[1].message,
        "the runner skips the pre hook of \"./with-pre\" inside \"./composite\", because the step calls the composite action with ./"
    );
    for finding in &findings {
        assert_eq!(
            finding.help.as_deref(),
            Some("run its setup in an earlier step, or call the action by repository and ref")
        );
    }
}

#[test]
fn missing_local_action_follows_the_workspace_checkout() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              first:
                runs-on: ubuntu-latest
                steps:
                  - uses: ./missing-action
                  - uses: ./missing-action
                  - uses: $/missing-action
              checked-out:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v6
                  - uses: ./other-missing
              self-hosted:
                runs-on: self-hosted
                steps:
                  - uses: ./other-missing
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
                - uses: $/missing-action
        "#},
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

#[test]
fn a_local_action_directory_spelled_in_another_case_follows_the_runner_platform() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              linux:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v6
                  - uses: ./Probe-Case-Action
              windows:
                runs-on: windows-latest
                steps:
                  - uses: actions/checkout@v6
                  - uses: ./Probe-Case-Action
              macos:
                runs-on: macos-latest
                steps:
                  - uses: actions/checkout@v6
                  - uses: ./Probe-Case-Action
              self-hosted:
                runs-on: self-hosted
                steps:
                  - uses: actions/checkout@v6
                  - uses: ./Probe-Case-Action
              before-checkout:
                runs-on: ubuntu-latest
                steps:
                  - uses: ./Probe-Case-Action
        "#},
    );
    fixture.record_unavailable(
        "./Probe-Case-Action",
        &ReferenceUnavailability::LocalDirectoryMatchesOnlyWithoutCase {
            directory_in_repository: "probe-case-action".to_owned(),
        },
    );
    let reported: Vec<(String, String, Option<String>)> =
        findings(&fixture.build(), "missing-local-action")
            .into_iter()
            .map(|finding| (finding.code, finding.message, finding.help))
            .collect();
    let help = Some("spell the directory \"probe-case-action\" as the repository does".to_owned());
    assert_eq!(
        reported,
        [
            (
                "local-action-directory-case-differs".to_owned(),
                "\"./Probe-Case-Action\" names directory \"Probe-Case-Action\", which this repository spells \"probe-case-action\", and a Linux runner finds no action there".to_owned(),
                help.clone(),
            ),
            (
                "local-action-directory-case-differs-on-an-undetermined-platform".to_owned(),
                "\"./Probe-Case-Action\" names directory \"Probe-Case-Action\", which this repository spells \"probe-case-action\", so a Linux runner finds no action there and a Windows runner runs it".to_owned(),
                help.clone(),
            ),
            (
                "local-action-directory-case-differs-on-an-undetermined-platform".to_owned(),
                "\"./Probe-Case-Action\" names directory \"Probe-Case-Action\", which this repository spells \"probe-case-action\", so a Linux runner finds no action there and a Windows runner runs it".to_owned(),
                help,
            ),
            (
                "local-action-before-checkout".to_owned(),
                "\"./Probe-Case-Action\" runs from the runner workspace, and no earlier step checks out a repository, so the runner finds no action there".to_owned(),
                Some("check out the repository first".to_owned()),
            ),
        ]
    );
}

/// Ported from an expected report of the Go implementation.
///
/// - [`self_repository_uses_invalid_path.out`][self-repository-uses-invalid-path]
///
/// [self-repository-uses-invalid-path]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/development/tests/integration/workflow/testdata/err/self_repository_uses_invalid_path.out
#[test]
fn a_reference_to_the_repository_root_names_the_root() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              action:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v6
                  - uses: ./
                  - uses: $//
        "#},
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

const REGISTRY_IMAGE_WITHOUT_PREFIX: &str = indoc! {r#"
        name: n
        description: d
        runs:
          using: docker
          image: alpine:3
    "#};

#[test]
fn a_registry_image_without_the_docker_prefix_is_a_warning_in_a_project_manifest() {
    let findings = manifest_findings(REGISTRY_IMAGE_WITHOUT_PREFIX, "syntax-check");
    assert_eq!(
        texts(&findings),
        [(
            "action.yml",
            "container-image-without-docker-prefix",
            "alpine:3"
        )]
    );
    assert_eq!(
        findings[0].message,
        "runs.image names a registry image without the docker:// prefix, and a call through owner/repository@ref fails when the job sets up"
    );
    assert_eq!(
        findings[0].help.as_deref(),
        Some("write the image as docker://<image>")
    );
}

#[test]
fn a_registry_image_without_the_docker_prefix_is_an_error_in_a_remote_manifest() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_remote_document(
            "github.com/octo/image/action.yml@v1",
            REGISTRY_IMAGE_WITHOUT_PREFIX,
            DocumentKind::ActionManifest,
            DocumentRole::ActionReferencedByUses,
        )
        .unwrap();
    let findings = findings(&builder.build(), "syntax-check");
    assert_eq!(
        texts(&findings),
        [(
            "github.com/octo/image/action.yml@v1",
            "invalid-container-image",
            "alpine:3"
        )]
    );
}
