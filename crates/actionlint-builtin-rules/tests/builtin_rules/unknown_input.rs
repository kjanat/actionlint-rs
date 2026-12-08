use actionlint_project_model::{
    Action, ActionDeclaration, ActionIdentity, DocumentKind, DocumentRole, ProjectBuilder,
    UsesResolution,
};

use crate::common::{ProjectFixture, findings, texts};

const RULE: &str = "unknown-input";

const LOCAL_ACTION: &str = "name: Local\ndescription: d\ninputs:\n  name:\n    description: who\n  message:\n    required: true\nruns:\n  using: node24\n  main: index.js\n";

#[test]
fn one_rule_reports_job_steps_and_composite_action_steps() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./local\n        with:\n          nmae: x\n",
    );
    fixture.manifest(
        "composite/action.yml",
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - uses: ./local\n      with:\n        nmae: x\n",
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
    let expected =
        "input \"nmae\" is not declared by action \"./local\"; it accepts \"message\", \"name\"";
    assert_eq!(findings[0].message, expected);
    assert_eq!(findings[1].message, expected);
}

#[test]
fn input_names_compare_without_case() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./local\n        with:\n          NAME: x\n          Message: y\n",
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
        "name: My action\ndescription: d\ninputs:\n  name: {}\n  message:\n    required: true\n  addition: {}\nruns:\n  using: node24\n  main: index.js\n",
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
        "input \"additions\" is not declared by action \"./.github/actions/my-action\"; it accepts \"addition\", \"message\", \"name\""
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
    let found: Vec<(&str, &str)> = findings
        .iter()
        .map(|finding| (finding.text.as_str(), finding.message.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (
                "entrypoint",
                "input \"entrypoint\" is not declared by action \"./action_args\"; it accepts \"args\""
            ),
            (
                "args",
                "input \"args\" is not declared by action \"./action_entrypoint\"; it accepts \"entrypoint\""
            ),
            (
                "entrypoint",
                "input \"entrypoint\" is not declared by action \"./action_none\"; it accepts no inputs"
            ),
            (
                "args",
                "input \"args\" is not declared by action \"./action_none\"; it accepts no inputs"
            ),
        ]
    );
}

#[test]
fn container_actions_accept_entrypoint_and_args_as_the_runner_capture_shows() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./container\n        with:\n          entryPoint: caller-executable\n          ARGS: caller arguments\n          other: x\n",
    );
    let container = fixture.manifest(
        "container/action.yml",
        "name: fixture\ndescription: fixture\nruns: {using: docker, image: 'docker://alpine'}\n",
    );
    fixture.resolve_all_to_manifest("./container", container, "container");
    let findings = findings(&fixture.build(), RULE);
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "input-not-declared-by-action", "other")]
    );
    assert_eq!(
        findings[0].message,
        "input \"other\" is not declared by action \"./container\"; it accepts \"args\", \"entryPoint\""
    );
}

#[test]
fn undeclared_contracts_unresolved_calls_and_expression_inputs_are_skipped() {
    let mut builder = ProjectBuilder::new();
    let workflow = builder
        .add_document(
            "workflow.yml",
            "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./dockerfile\n        with:\n          anything: x\n      - uses: docker://alpine@sha256:f3302f1e3ff5f4d94d6a7d3f2e148b2cca81073dc03822b6b16300b6319dd178\n        with:\n          anything: x\n      - uses: ./unresolved\n        with:\n          anything: x\n      - uses: ./caller-checkout\n        with:\n          anything: x\n      - uses: ./missing-manifest\n        with:\n          anything: x\n      - uses: ./expression\n        with: ${{ fromJSON('{}') }}\n",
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
            "name: n\ndescription: d\nruns:\n  using: node24\n  main: index.js\n",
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
            .location;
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
        .location;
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
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./container\n        with:\n          ${{ inputs.name }}: x\n          ${{ 'Args' }}: y\n          entrypoint: z\n",
    );
    let container = fixture.manifest(
        "container/action.yml",
        "name: fixture\ndescription: fixture\ninputs:\n  args: {}\nruns:\n  using: docker\n  image: Dockerfile\n",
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
            "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./other.yml\n        with:\n          anything: x\n",
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let location = builder.uses_sites()[0].location;
    builder
        .resolve_uses(location, UsesResolution::ReusableWorkflow(workflow))
        .unwrap();
    assert_eq!(findings(&builder.build(), RULE), []);
}
