use actionlint_project_model::{DocumentRole, ProjectBuilder, ReferenceUnavailability};
use actionlint_workflow_documents::model::DocumentKind;
use indoc::{formatdoc, indoc};

use crate::common::{
    OwnedFindingTexts, ProjectFixture, applied_fix, applied_fixes, file_on_github, findings,
    manifest_findings, owned_texts, texts, workflow_findings,
};
use actionlint_diagnostic::FixApplicability;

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
    let docker = "      - uses: docker://alpine:3\n";
    let cases = [
        ("windows-latest", docker),
        ("macos-latest", docker),
        ("ubuntu-slim", docker),
        ("ubuntu-latest", docker),
        ("${{ inputs.runner }}", docker),
        (
            "windows-latest",
            concat!(
                "      - if: runner.os == 'Linux'\n",
                "        uses: docker://alpine:3\n",
            ),
        ),
        (
            "windows-latest",
            concat!(
                "      - if: success() && runner.os == 'Linux'\n",
                "        uses: docker://alpine:3\n",
            ),
        ),
        (
            "windows-latest",
            "      - run: docker --host tcp://builder.example:2376 run alpine:3\n",
        ),
    ];
    let actual: Vec<(&str, &str, OwnedFindingTexts)> = cases
        .iter()
        .map(|(runs_on, steps)| {
            let findings = workflow_findings(&job_step(runs_on, steps), "container-action-runner");
            (*runs_on, *steps, owned_texts(&findings))
        })
        .collect();
    let reported = |code: &str| {
        vec![(
            "workflow.yml".to_owned(),
            code.to_owned(),
            "docker://alpine:3".to_owned(),
        )]
    };
    let expected: Vec<(&str, &str, OwnedFindingTexts)> = vec![
        (
            cases[0].0,
            cases[0].1,
            reported("container-action-on-runner-without-linux"),
        ),
        (
            cases[1].0,
            cases[1].1,
            reported("container-action-on-runner-without-linux"),
        ),
        (
            cases[2].0,
            cases[2].1,
            reported("container-action-on-runner-without-docker-daemon"),
        ),
        (cases[3].0, cases[3].1, Vec::new()),
        (cases[4].0, cases[4].1, Vec::new()),
        (cases[5].0, cases[5].1, Vec::new()),
        (cases[6].0, cases[6].1, Vec::new()),
        (cases[7].0, cases[7].1, Vec::new()),
    ];
    similar_asserts::assert_eq!(actual: actual, expected: expected);
    let slim = workflow_findings(&job_step("ubuntu-slim", docker), "container-action-runner");
    similar_asserts::assert_eq!(
        actual: slim
            .iter()
            .map(|finding| finding.message.as_str())
            .collect::<Vec<_>>(),
        expected: vec![
            "\"docker://alpine:3\" is a Docker container action, and the ubuntu-slim runner has no Docker daemon to pull and run its image",
        ]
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
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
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
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "\"./docker-action\" is a Docker container action, which runs only on Linux, and runs-on selects a Windows runner"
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
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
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
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "the runner skips the pre hook of \"./with-pre\", because the step calls it with ./"
    );
    similar_asserts::assert_eq!(
        actual: findings[1].message,
        expected: "the runner skips the pre hook of \"./with-pre\" inside \"./composite\", because the step calls the composite action with ./"
    );
    for finding in &findings {
        similar_asserts::assert_eq!(
            actual: finding.help.as_deref(),
            expected: Some("run its setup in an earlier step, or call the action by repository and ref")
        );
    }
}

/// The Go fixture `err/no_local_action_found.yaml` expects a finding at each of the three steps of
/// the first job.
///
/// - [`no_local_action_found.out`, lines 1 to 3][go-fixture]
///
/// [go-fixture]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/development/tests/integration/workflow/testdata/err/no_local_action_found.out#L1-L3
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
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            (
                "workflow.yml",
                "local-action-before-checkout",
                "./missing-action"
            ),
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
    similar_asserts::assert_eq!(
        actual: findings[3].message,
        expected: "\"./other-missing\" names directory \"other-missing\", which has no action.yml, action.yaml or Dockerfile in this repository, and the step runs on a checkout of this repository"
    );
}

/// A job of a called workflow starts on its own runner with an empty workspace.
#[test]
fn a_workspace_path_before_any_checkout_fails_in_a_workflow_that_others_can_call() {
    let codes = |triggers: &str| {
        let mut fixture = ProjectFixture::new();
        fixture.workflow(
            "workflow.yml",
            &formatdoc! {r#"
                on: {triggers}
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: ./local
            "#},
        );
        fixture.record_nothing_found("./local");
        findings(&fixture.build(), "missing-local-action")
            .into_iter()
            .map(|finding| finding.code)
            .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: [codes("push"), codes("[push, workflow_call]"), codes("workflow_call")],
        expected: [
            vec!["local-action-before-checkout".to_owned()],
            vec!["local-action-before-checkout".to_owned()],
            vec!["local-action-before-checkout".to_owned()],
        ]
    );
}

#[test]
fn local_actions_keys_that_differ_only_in_case_are_ambiguous_on_a_windows_runner() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              windows:
                runs-on: windows-latest
                steps:
                  - uses: actions/checkout@v4
                  - uses: ./generated
                  - uses: ./other
              linux:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v4
                  - uses: ./generated
        "#},
    );
    fixture.local_action_source("generated", "one");
    fixture.local_action_source("Generated", "two");
    fixture.local_action_source("other", "three");
    let findings = findings(&fixture.build(), "missing-local-action");
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| {
                (
                    finding.code.as_str(),
                    finding.text.as_str(),
                    finding.message.as_str(),
                    finding.help.as_deref(),
                )
            })
            .collect::<Vec<_>>(),
        expected: [(
            "local-actions-mapping-ambiguous-on-windows",
            "./generated",
            "local-actions maps \"./Generated\", \"./generated\" apart, and a Windows runner reads \"./generated\" as each of them",
            Some("keep one spelling of the directory in local-actions"),
        )]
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
    similar_asserts::assert_eq!(
        actual: reported,
        expected: [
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
                Some("check out the repository first, or write \"$/Probe-Case-Action\" to run the action from this repository".to_owned()),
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
    similar_asserts::assert_eq!(
        actual: messages,
        expected: [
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
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [(
            "action.yml",
            "container-image-without-docker-prefix",
            "alpine:3"
        )]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "runs.image names a registry image without the docker:// prefix, and a call through owner/repository@ref fails when the job sets up"
    );
    similar_asserts::assert_eq!(
        actual: findings[0].help.as_deref(),
        expected: Some("write the image as docker://<image>")
    );
}

#[test]
fn a_registry_image_without_the_docker_prefix_is_an_error_in_a_remote_manifest() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_remote_document(
            &file_on_github("octo/image", "action.yml", "v1"),
            REGISTRY_IMAGE_WITHOUT_PREFIX,
            DocumentKind::ActionManifest,
            DocumentRole::ActionReferencedByUses,
        )
        .unwrap();
    let findings = findings(&builder.build(), "syntax-check");
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [(
            "github.com/octo/image/action.yml@v1",
            "container-image-without-docker-prefix",
            "alpine:3"
        )]
    );
}

fn workflow_using_local_action(uses: &str) -> String {
    formatdoc! {r#"
        on: push
        jobs:
          linux:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v6
              - uses: {uses}
    "#}
}

fn project_where_the_repository_spells_the_directory(
    workflow: &str,
    directory_in_repository: &str,
) -> actionlint_project_model::Project {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", workflow);
    for uses in ["./Probe-Case-Action", "./tools/./Setup", "./Tools/../setup"] {
        if workflow.contains(uses) {
            fixture.record_unavailable(
                uses,
                &ReferenceUnavailability::LocalDirectoryMatchesOnlyWithoutCase {
                    directory_in_repository: directory_in_repository.to_owned(),
                },
            );
        }
    }
    fixture.build()
}

#[test]
fn a_local_action_path_spelled_in_another_case_is_respelled_as_the_repository_spells_it() {
    let applied = |uses: &str, directory_in_repository: &str| {
        applied_fixes(
            "workflow.yml",
            &workflow_using_local_action(uses),
            |text| project_where_the_repository_spells_the_directory(text, directory_in_repository),
            "missing-local-action",
        )
    };
    similar_asserts::assert_eq!(
        actual: applied("./Probe-Case-Action", "probe-case-action"),
        expected: [applied_fix(
            r#"Write "./probe-case-action""#,
            FixApplicability::Safe,
            &workflow_using_local_action("./probe-case-action"),
            &[]
        )]
    );
    similar_asserts::assert_eq!(
        actual: applied("./tools/./Setup", "tools/setup"),
        expected: [applied_fix(
            r#"Write "./tools/./setup""#,
            FixApplicability::Safe,
            &workflow_using_local_action("./tools/./setup"),
            &[]
        )]
    );
    let climbing = workflow_using_local_action("./Tools/../setup");
    similar_asserts::assert_eq!(
        actual: texts(&findings(
            &project_where_the_repository_spells_the_directory(&climbing, "setup"),
            "missing-local-action"
        )),
        expected: [(
            "workflow.yml",
            "local-action-directory-case-differs",
            "./Tools/../setup"
        )]
    );
    similar_asserts::assert_eq!(actual: applied("./Tools/../setup", "setup"), expected: []);
}
