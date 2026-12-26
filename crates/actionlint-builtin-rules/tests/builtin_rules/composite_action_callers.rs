use actionlint_project_model::Action;
use actionlint_project_model::ActionDeclaration;
use actionlint_project_model::ActionIdentity;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::UsesSiteId;
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_workflow_documents::model::UsesReference;
use indoc::indoc;

use crate::common::ProjectFixture;
use crate::common::file_on_github;
use crate::findings_reported_through_calls::CallLocation;
use crate::findings_reported_through_calls::call_in_action_manifest;
use crate::findings_reported_through_calls::call_in_job;
use crate::findings_reported_through_calls::findings_reported_through_calls;
use crate::findings_reported_through_calls::places_and_calls;

const RULE: &str = "container-action-runner";

const WORKFLOW: &str = ".github/workflows/ci.yml";

const DOCKER_STEP_MANIFEST: &str = "actions/docker-step/action.yml";

const DOCKER_STEP_ACTION: &str = indoc! {r#"
    name: Docker step
    description: Run a container
    runs:
      using: composite
      steps:
        - uses: docker://alpine:3
"#};

fn calls_that_reach_the_docker_step_on_windows(workflow: &str) -> Vec<Vec<CallLocation>> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(WORKFLOW, workflow);
    let docker_step = fixture.manifest(DOCKER_STEP_MANIFEST, DOCKER_STEP_ACTION);
    fixture.resolve_all_to_manifest("./actions/docker-step", docker_step, "actions/docker-step");
    let findings = findings_reported_through_calls(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (
                finding.document.as_str(),
                finding.code.as_str(),
                finding.text.as_str(),
                finding.statement.as_str()
            ))
            .collect::<Vec<_>>(),
        expected: [(
            DOCKER_STEP_MANIFEST,
            "container-action-on-runner-without-linux",
            "docker://alpine:3",
            "\"docker://alpine:3\" needs Linux, this job runs on Windows"
        )],
        "{workflow}"
    );
    findings
        .into_iter()
        .map(|finding| finding.reported_through)
        .collect()
}

#[test]
fn a_shared_composite_action_reports_only_the_windows_call_in_each_job_order() {
    let windows_job_only = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          windows:
            runs-on: windows-latest
            steps:
              - uses: actions/checkout@v4
              - uses: ./actions/docker-step
    "#};
    let linux_job_then_windows_job = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          linux:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v4
              - uses: ./actions/docker-step
          windows:
            runs-on: windows-latest
            steps:
              - uses: actions/checkout@v4
              - uses: ./actions/docker-step
    "#};
    let windows_job_then_linux_job = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          windows:
            runs-on: windows-latest
            steps:
              - uses: actions/checkout@v4
              - uses: ./actions/docker-step
          linux:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v4
              - uses: ./actions/docker-step
    "#};
    for workflow in [
        windows_job_only,
        linux_job_then_windows_job,
        windows_job_then_linux_job,
    ] {
        similar_asserts::assert_eq!(
            actual: calls_that_reach_the_docker_step_on_windows(workflow),
            expected: [vec![call_in_job(WORKFLOW, "windows", "./actions/docker-step")]],
            "{workflow}"
        );
    }
}

#[test]
fn a_nested_composite_action_reports_every_call_of_the_windows_chain() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        WORKFLOW,
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              windows:
                runs-on: windows-latest
                steps:
                  - uses: actions/checkout@v4
                  - uses: ./actions/outer
              linux:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v4
                  - uses: ./actions/outer
        "#},
    );
    let outer = fixture.manifest(
        "actions/outer/action.yml",
        indoc! {r#"
            name: Outer
            description: Call the docker step
            runs:
              using: composite
              steps:
                - uses: ./actions/docker-step
        "#},
    );
    let docker_step = fixture.manifest(DOCKER_STEP_MANIFEST, DOCKER_STEP_ACTION);
    fixture.resolve_all_to_manifest("./actions/outer", outer, "actions/outer");
    fixture.resolve_all_to_manifest("./actions/docker-step", docker_step, "actions/docker-step");
    let findings = findings_reported_through_calls(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: places_and_calls(&findings),
        expected: [(
            DOCKER_STEP_MANIFEST,
            "container-action-on-runner-without-linux",
            "docker://alpine:3",
            vec![
                call_in_job(WORKFLOW, "windows", "./actions/outer"),
                call_in_action_manifest("actions/outer/action.yml", "./actions/docker-step"),
            ],
        )]
    );
}

#[test]
fn steps_that_share_an_anchored_uses_are_separate_calls_of_the_composite_action() {
    let anchor_in_the_linux_job = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          linux:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v4
              - uses: &docker-step ./actions/docker-step
          windows:
            runs-on: windows-latest
            steps:
              - uses: actions/checkout@v4
              - uses: *docker-step
    "#};
    let anchor_in_the_windows_job = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          windows:
            runs-on: windows-latest
            steps:
              - uses: actions/checkout@v4
              - uses: &docker-step ./actions/docker-step
          linux:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v4
              - uses: *docker-step
    "#};
    similar_asserts::assert_eq!(
        actual: calls_that_reach_the_docker_step_on_windows(anchor_in_the_linux_job),
        expected: [vec![call_in_job(WORKFLOW, "windows", "*docker-step")]]
    );
    similar_asserts::assert_eq!(
        actual: calls_that_reach_the_docker_step_on_windows(anchor_in_the_windows_job),
        expected: [vec![call_in_job(
            WORKFLOW,
            "windows",
            "&docker-step ./actions/docker-step"
        )]]
    );
}

#[test]
fn a_composite_action_without_callers_has_an_undetermined_runner() {
    let mut fixture = ProjectFixture::new();
    fixture.manifest(DOCKER_STEP_MANIFEST, DOCKER_STEP_ACTION);
    let findings = findings_reported_through_calls(&fixture.build(), RULE);
    similar_asserts::assert_eq!(actual: places_and_calls(&findings), expected: []);
}

#[test]
fn a_windows_only_finding_in_a_remote_composite_action_names_only_the_windows_call() {
    let remote_manifest = file_on_github(
        "octo-org/shared",
        "action.yml",
        "0123456789abcdef0123456789abcdef01234567",
    );
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            WORKFLOW,
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  ubuntu:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: octo-org/shared@0123456789abcdef0123456789abcdef01234567
                  windows:
                    runs-on: windows-latest
                    steps:
                      - uses: octo-org/shared@0123456789abcdef0123456789abcdef01234567
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let manifest = builder
        .add_remote_document(
            &remote_manifest,
            DOCKER_STEP_ACTION,
            DocumentKind::ActionManifest,
            DocumentRole::ActionReferencedByUses,
        )
        .unwrap();
    let calls: Vec<(UsesSiteId, UsesReference)> = builder
        .uses_sites()
        .into_iter()
        .filter(|site| site.location.document != manifest)
        .map(|site| (site.id, site.specification.reference.clone()))
        .collect();
    for (call, reference) in calls {
        let UsesReference::Repository(repository) = reference else {
            panic!("{reference:?} names no repository");
        };
        let action = builder
            .add_action(Action {
                identity: ActionIdentity::Repository(repository),
                declaration: ActionDeclaration::ManifestFile { manifest },
            })
            .unwrap();
        builder
            .resolve_uses(call, UsesResolution::Action(action))
            .unwrap();
    }
    let findings = findings_reported_through_calls(&builder.build(), RULE);
    similar_asserts::assert_eq!(
        actual: places_and_calls(&findings),
        expected: [(
            remote_manifest.to_string().as_str(),
            "container-action-on-runner-without-linux",
            "docker://alpine:3",
            vec![call_in_job(
                WORKFLOW,
                "windows",
                "octo-org/shared@0123456789abcdef0123456789abcdef01234567"
            )],
        )]
    );
}
