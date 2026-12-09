use actionlint_project_model::{
    Action, ActionDeclaration, ActionIdentity, DocumentKind, DocumentRole, ProjectBuilder,
    UsesResolution,
};
use indoc::indoc;

use crate::common::{ProjectFixture, findings, texts};

const RULE: &str = "unknown-input";

const LOCAL_ACTION: &str = indoc! {r#"
    name: Local
    description: d
    inputs:
      name:
        description: who
      message:
        required: true
    runs:
      using: node24
      main: index.js
"#};

#[test]
fn one_rule_reports_job_steps_and_composite_action_steps() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: ./local
                    with:
                      nmae: x
        "#},
    );
    fixture.manifest(
        "composite/action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - uses: ./local
                  with:
                    nmae: x
        "#},
    );
    let local = fixture.manifest("local/action.yml", LOCAL_ACTION);
    fixture.resolve_all_to_manifest("./local", local, "local");
    let findings = findings(&fixture.build(), RULE);
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "input-not-declared-by-action", "nmae"),
            (
                "composite/action.yml",
                "input-not-declared-by-action",
                "nmae"
            ),
        ]
    );
    for finding in &findings {
        assert_eq!(
            finding.message,
            "input \"nmae\" is not declared by action \"./local\""
        );
        assert_eq!(
            finding.help.as_deref(),
            Some("it accepts \"message\", \"name\"")
        );
    }
}

#[test]
fn input_names_compare_without_case() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: ./local
                    with:
                      NAME: x
                      Message: y
        "#},
    );
    let local = fixture.manifest("local/action.yml", LOCAL_ACTION);
    fixture.resolve_all_to_manifest("./local", local, "local");
    assert_eq!(findings(&fixture.build(), RULE), []);
}

#[test]
fn local_action_inputs_example_from_the_go_implementation() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "test.yaml",
        include_str!("testdata/unknown_input/local_action_inputs.yaml"),
    );
    let action = fixture.manifest(
        ".github/actions/my-action/action.yml",
        indoc! {r#"
            name: My action
            description: d
            inputs:
              name: {}
              message:
                required: true
              addition: {}
            runs:
              using: node24
              main: index.js
        "#},
    );
    fixture.resolve_all_to_manifest(
        "./.github/actions/my-action",
        action,
        ".github/actions/my-action",
    );
    let findings = findings(&fixture.build(), RULE);
    assert_eq!(
        texts(&findings),
        [("test.yaml", "input-not-declared-by-action", "additions")]
    );
    assert_eq!(
        findings[0].message,
        "input \"additions\" is not declared by action \"./.github/actions/my-action\""
    );
    assert_eq!(
        findings[0].help.as_deref(),
        Some("it accepts \"addition\", \"message\", \"name\"")
    );
}

#[test]
fn issue_173_project_from_the_go_implementation() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow1.yaml",
        include_str!("testdata/unknown_input/issue173_workflow1.yaml"),
    );
    let action = fixture.manifest(
        "action/action.yaml",
        include_str!("testdata/unknown_input/issue173_action.yaml"),
    );
    fixture.resolve_all_to_manifest("./action", action, "action");
    let findings = findings(&fixture.build(), RULE);
    assert_eq!(
        texts(&findings),
        [("workflow1.yaml", "input-not-declared-by-action", "goodbye")]
    );
}

#[test]
fn docker_specific_inputs_project_from_the_go_implementation() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "test.yaml",
        include_str!("testdata/unknown_input/docker_specific_inputs_test.yaml"),
    );
    for (directory, text) in [
        (
            "action_all",
            include_str!("testdata/unknown_input/docker_specific_inputs_action_all.yaml"),
        ),
        (
            "action_args",
            include_str!("testdata/unknown_input/docker_specific_inputs_action_args.yaml"),
        ),
        (
            "action_entrypoint",
            include_str!("testdata/unknown_input/docker_specific_inputs_action_entrypoint.yaml"),
        ),
        (
            "action_none",
            include_str!("testdata/unknown_input/docker_specific_inputs_action_none.yaml"),
        ),
    ] {
        let manifest = fixture.manifest(&format!("{directory}/action.yaml"), text);
        fixture.resolve_all_to_manifest(&format!("./{directory}"), manifest, directory);
    }
    let findings = findings(&fixture.build(), RULE);
    let found: Vec<(&str, &str, Option<&str>)> = findings
        .iter()
        .map(|finding| {
            (
                finding.text.as_str(),
                finding.message.as_str(),
                finding.help.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            (
                "entrypoint",
                "input \"entrypoint\" is not declared by action \"./action_args\"",
                Some("it accepts \"args\"")
            ),
            (
                "args",
                "input \"args\" is not declared by action \"./action_entrypoint\"",
                Some("it accepts \"entrypoint\"")
            ),
            (
                "entrypoint",
                "input \"entrypoint\" is not declared by action \"./action_none\"",
                Some("it accepts no inputs")
            ),
            (
                "args",
                "input \"args\" is not declared by action \"./action_none\"",
                Some("it accepts no inputs")
            ),
        ]
    );
}

#[test]
fn container_actions_accept_entrypoint_and_args_as_the_runner_capture_shows() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: ./container
                    with:
                      entryPoint: caller-executable
                      ARGS: caller arguments
                      other: x
        "#},
    );
    let container = fixture.manifest(
        "container/action.yml",
        indoc! {r#"
            name: fixture
            description: fixture
            runs: {using: docker, image: 'docker://alpine'}
        "#},
    );
    fixture.resolve_all_to_manifest("./container", container, "container");
    let findings = findings(&fixture.build(), RULE);
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "input-not-declared-by-action", "other")]
    );
    assert_eq!(
        findings[0].message,
        "input \"other\" is not declared by action \"./container\""
    );
    assert_eq!(
        findings[0].help.as_deref(),
        Some("it accepts \"args\", \"entryPoint\"")
    );
}

#[test]
fn undeclared_contracts_unresolved_calls_and_expression_inputs_are_skipped() {
    let mut builder = ProjectBuilder::new();
    let workflow = builder
        .add_document(
            "workflow.yml",
            indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: ./dockerfile
                        with:
                          anything: x
                      - uses: docker://alpine@sha256:f3302f1e3ff5f4d94d6a7d3f2e148b2cca81073dc03822b6b16300b6319dd178
                        with:
                          anything: x
                      - uses: ./unresolved
                        with:
                          anything: x
                      - uses: ./caller-checkout
                        with:
                          anything: x
                      - uses: ./missing-manifest
                        with:
                          anything: x
                      - uses: ./expression
                        with: ${{ fromJSON('{}') }}
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let dockerfile = builder
        .add_source("dockerfile/Dockerfile", "FROM alpine\n")
        .unwrap();
    let broken_manifest = builder
        .add_document(
            "missing-manifest/action.yml",
            "- not a mapping\n",
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let expression_manifest = builder
        .add_document(
            "expression/action.yml",
            indoc! {r#"
                name: n
                description: d
                runs:
                  using: node24
                  main: index.js
            "#},
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let actions = [
        (
            "./dockerfile",
            Action {
                identity: ActionIdentity::DirectoryInProject {
                    path: "dockerfile".to_owned(),
                },
                declaration: ActionDeclaration::DockerfileWithoutManifest { dockerfile },
            },
        ),
        (
            "docker://alpine@sha256:f3302f1e3ff5f4d94d6a7d3f2e148b2cca81073dc03822b6b16300b6319dd178",
            Action {
                identity: ActionIdentity::ContainerImage {
                    image: "alpine".to_owned(),
                },
                declaration: ActionDeclaration::ContainerImageInUses {
                    image: "alpine".to_owned(),
                },
            },
        ),
        (
            "./missing-manifest",
            Action {
                identity: ActionIdentity::DirectoryInProject {
                    path: "missing-manifest".to_owned(),
                },
                declaration: ActionDeclaration::ManifestFile {
                    manifest: broken_manifest,
                },
            },
        ),
        (
            "./expression",
            Action {
                identity: ActionIdentity::DirectoryInProject {
                    path: "expression".to_owned(),
                },
                declaration: ActionDeclaration::ManifestFile {
                    manifest: expression_manifest,
                },
            },
        ),
    ];
    for (uses, action) in actions {
        let action = builder.add_action(action).unwrap();
        let location = builder
            .uses_sites()
            .into_iter()
            .find(|site| site.specification.text.value == uses)
            .unwrap()
            .id;
        builder
            .resolve_uses(location, UsesResolution::Action(action))
            .unwrap();
    }
    let caller_checkout = builder
        .uses_sites()
        .into_iter()
        .find(|site| {
            site.location.document == workflow
                && site.specification.text.value == "./caller-checkout"
        })
        .unwrap()
        .id;
    builder
        .resolve_uses(caller_checkout, UsesResolution::DependsOnCallerCheckout)
        .unwrap();
    assert_eq!(findings(&builder.build(), RULE), []);
}

#[test]
fn computed_input_names_and_declared_container_inputs() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: ./container
                    with:
                      ${{ inputs.name }}: x
                      ${{ 'Args' }}: y
                      entrypoint: z
        "#},
    );
    let container = fixture.manifest(
        "container/action.yml",
        indoc! {r#"
            name: fixture
            description: fixture
            inputs:
              args: {}
            runs:
              using: docker
              image: Dockerfile
        "#},
    );
    fixture.resolve_all_to_manifest("./container", container, "container");
    assert_eq!(findings(&fixture.build(), RULE), []);
}

#[test]
fn a_step_resolved_to_a_reusable_workflow_has_no_action_callee() {
    let mut builder = ProjectBuilder::new();
    let workflow = builder
        .add_document(
            "workflow.yml",
            indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: ./other.yml
                        with:
                          anything: x
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let location = builder.uses_sites()[0].id;
    builder
        .resolve_uses(location, UsesResolution::ReusableWorkflow(workflow))
        .unwrap();
    assert_eq!(findings(&builder.build(), RULE), []);
}
