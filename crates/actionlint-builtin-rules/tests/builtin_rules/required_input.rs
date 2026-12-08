use crate::common::{ProjectFixture, findings, texts};

const RULE: &str = "required-input";

const LOCAL_ACTION: &str = "name: Local\ndescription: d\ninputs:\n  token:\n    required: true\n  defaulted:\n    required: true\n    default: x\n  optional:\n    required: false\n  plain: {}\nruns:\n  using: node24\n  main: index.js\n";

#[test]
fn one_rule_reports_job_steps_and_composite_action_steps() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./local\n      - uses: ./local\n        with:\n          TOKEN: x\n",
    );
    fixture.manifest(
        "composite/action.yml",
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - uses: ./local\n      with:\n        optional: x\n",
    );
    let local = fixture.manifest("local/action.yml", LOCAL_ACTION);
    fixture.resolve_all_to_manifest("./local", local, "local");
    let findings = findings(&fixture.build(), RULE);
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "required-input-not-supplied", "./local"),
            (
                "composite/action.yml",
                "required-input-not-supplied",
                "./local"
            ),
        ]
    );
    let expected = "action \"./local\" requires input \"token\", which has no default; supply it under \"with\"";
    assert_eq!(findings[0].message, expected);
    assert_eq!(findings[1].message, expected);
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
        [(
            "test.yaml",
            "required-input-not-supplied",
            "./.github/actions/my-action"
        )]
    );
    assert!(findings[0].message.contains("requires input \"message\""));
}

#[test]
fn issue_173_project_from_the_go_implementation() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflows/workflow1.yaml",
        include_str!("testdata/unknown_input/issue173_workflow1.yaml"),
    );
    fixture.workflow(
        "workflows/workflow2.yaml",
        include_str!("testdata/required_input/issue173_workflow2.yaml"),
    );
    let action = fixture.manifest(
        "action/action.yaml",
        include_str!("testdata/unknown_input/issue173_action.yaml"),
    );
    fixture.resolve_all_to_manifest("./action", action, "action");
    assert_eq!(
        texts(&findings(&fixture.build(), RULE)),
        [
            (
                "workflows/workflow1.yaml",
                "required-input-not-supplied",
                "./action"
            ),
            (
                "workflows/workflow2.yaml",
                "required-input-not-supplied",
                "./action"
            ),
        ]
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
                "./action_all",
                "action \"./action_all\" requires input \"args\", which has no default; supply it under \"with\""
            ),
            (
                "./action_all",
                "action \"./action_all\" requires input \"entrypoint\", which has no default; supply it under \"with\""
            ),
            (
                "./action_args",
                "action \"./action_args\" requires input \"args\", which has no default; supply it under \"with\""
            ),
            (
                "./action_entrypoint",
                "action \"./action_entrypoint\" requires input \"entrypoint\", which has no default; supply it under \"with\""
            ),
        ]
    );
}

#[test]
fn computed_or_expression_inputs_and_unknown_contracts_are_skipped() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./local\n        with:\n          ${{ inputs.name }}: x\n      - uses: ./local\n        with: ${{ fromJSON('{}') }}\n      - uses: ./unresolved\n",
    );
    let local = fixture.manifest("local/action.yml", LOCAL_ACTION);
    fixture.resolve_all_to_manifest("./local", local, "local");
    assert_eq!(findings(&fixture.build(), RULE), []);
}
