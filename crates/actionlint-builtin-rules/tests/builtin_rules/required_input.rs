use crate::common::{Finding, ProjectFixture, findings, texts};
use indoc::indoc;

const RULE: &str = "required-input";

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
                  - uses: ./local
                    with:
                      TOKEN: x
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
                    optional: x
        "#},
    );
    let local = fixture.manifest(
        "local/action.yml",
        indoc! {r#"
            name: Local
            description: d
            inputs:
              token:
                required: true
              defaulted:
                required: true
                default: x
              optional:
                required: false
              plain: {}
            runs:
              using: node24
              main: index.js
        "#},
    );
    fixture.resolve_all_to_manifest("./local", local, "local");
    let findings = findings(&fixture.build(), RULE);
    let statement = "action \"./local\" requires input \"token\", which has no default";
    let help = Some("supply it under \"with\"");
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (
                finding.document.as_str(),
                finding.code.as_str(),
                finding.text.as_str(),
                finding.message.as_str(),
                finding.help.as_deref()
            ))
            .collect::<Vec<_>>(),
        expected: vec![
            (
                "workflow.yml",
                "required-input-not-supplied",
                "./local",
                statement,
                help
            ),
            (
                "composite/action.yml",
                "required-input-not-supplied",
                "./local",
                statement,
                help
            ),
        ]
    );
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
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (
                finding.document.as_str(),
                finding.code.as_str(),
                finding.text.as_str(),
                finding.message.as_str()
            ))
            .collect::<Vec<_>>(),
        expected: vec![(
            "test.yaml",
            "required-input-not-supplied",
            "./.github/actions/my-action",
            "action \"./.github/actions/my-action\" requires input \"message\", which has no default",
        )]
    );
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
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [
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
    similar_asserts::assert_eq!(
        actual: found,
        expected: [
            (
                "./action_all",
                "action \"./action_all\" requires input \"args\", which has no default"
            ),
            (
                "./action_all",
                "action \"./action_all\" requires input \"entrypoint\", which has no default"
            ),
            (
                "./action_args",
                "action \"./action_args\" requires input \"args\", which has no default"
            ),
            (
                "./action_entrypoint",
                "action \"./action_entrypoint\" requires input \"entrypoint\", which has no default"
            ),
        ]
    );
    for finding in &findings {
        similar_asserts::assert_eq!(actual: finding.help.as_deref(), expected: Some("supply it under \"with\""));
    }
}

#[test]
fn computed_or_expression_inputs_and_unknown_action_interfaces_are_skipped() {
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
                      ${{ inputs.name }}: x
                  - uses: ./local
                    with: ${{ fromJSON('{}') }}
                  - uses: ./unresolved
        "#},
    );
    let local = fixture.manifest(
        "local/action.yml",
        indoc! {r#"
            name: Local
            description: d
            inputs:
              token:
                required: true
            runs:
              using: node24
              main: index.js
        "#},
    );
    fixture.resolve_all_to_manifest("./local", local, "local");
    similar_asserts::assert_eq!(actual: findings(&fixture.build(), RULE), expected: []);
}

#[test]
fn an_action_that_was_not_found_at_its_reference_has_no_declared_inputs_to_check() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: ./gone
                    with:
                      undeclared: x
        "#},
    );
    fixture.record_nothing_found("./gone");
    let project = fixture.build();
    let rules = ["required-input", "unknown-input", "deprecated-input"];
    let actual: Vec<(&str, Vec<Finding>)> = rules
        .iter()
        .map(|rule| (*rule, findings(&project, rule)))
        .collect();
    let expected: Vec<(&str, Vec<Finding>)> =
        rules.iter().map(|rule| (*rule, Vec::new())).collect();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}
