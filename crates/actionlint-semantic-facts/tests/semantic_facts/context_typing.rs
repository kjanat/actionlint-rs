use actionlint_project_model::{
    Action, ActionDeclaration, ActionIdentity, DocumentKind, DocumentRole, ProjectBuilder,
    UsesCaller, UsesResolution,
};
use actionlint_semantic_facts::{ExpressionMeaning, SemanticFacts};
use indoc::{formatdoc, indoc};

const CALLER: &str = indoc! {r#"
    on:
      workflow_call:
        inputs:
          flag: {type: boolean}
          count: {type: number}
          name: {type: string}
          untyped: {description: d}
        outputs:
          result:
            value: ${{ jobs.produce.outputs.value }} ${{ jobs.call.outputs.from_callee }} ${{ jobs.unresolved.outputs.anything }}
      workflow_dispatch:
        inputs:
          choice: {type: choice, options: [a]}
          target: {type: environment}
          bare:
          flag: {type: string}
    jobs:
      produce:
        runs-on: ubuntu-latest
        outputs:
          value: x
        steps:
          - run: echo
      computed:
        runs-on: ubuntu-latest
        outputs:
          ${{ github.ref }}: y
        steps:
          - run: echo
      call:
        uses: ./.github/workflows/called.yml
      unresolved:
        uses: ./.github/workflows/missing.yml
      consume:
        needs: [produce, computed, call, unresolved, ghost]
        runs-on: ubuntu-latest
        strategy:
          matrix:
            os: [ubuntu, 1]
            flag: [true, false]
            version: ${{ fromJSON('[1]') }}
            mixed: [null, 'text ${{ github.ref }}', '${{ github.ref }}', [1], {key: 1, '${{ github.ref }}': 2}, {key: 1}]
            include:
              - extra: 1.5
        steps:
          - id: run_step
            run: echo
          - parallel:
              - id: inside
                run: echo
          - id: javascript
            uses: ./javascript
          - id: composite
            uses: ./composite
          - id: docker
            uses: docker://alpine
          - run: echo ${{ inputs.flag }} ${{ inputs.count }} ${{ inputs.name }} ${{ inputs.untyped }} ${{ inputs.choice }} ${{ inputs.target }} ${{ inputs.bare }} ${{ needs.produce.outputs }} ${{ needs.computed.outputs }} ${{ needs.call.outputs }} ${{ needs.unresolved.outputs }} ${{ needs.ghost.outputs }} ${{ needs.produce.result }} ${{ matrix.os }} ${{ matrix.flag }} ${{ matrix.version }} ${{ matrix.mixed }} ${{ matrix.extra }} ${{ steps.run_step.outputs }} ${{ steps.inside.outcome }} ${{ steps.javascript.outputs }} ${{ steps.composite.outputs }} ${{ steps.docker.outputs }} ${{ strategy.job-index }} ${{ runner.os }} ${{ job.services }} ${{ secrets.GITHUB_TOKEN }} ${{ github.event }}
      dynamic:
        runs-on: ubuntu-latest
        strategy: ${{ fromJSON('{}') }}
        steps:
          - run: echo ${{ matrix.anything }}
      dynamic-matrix:
        runs-on: ubuntu-latest
        strategy:
          matrix: ${{ fromJSON('{}') }}
        steps:
          - run: echo ${{ matrix.anything }}
      no-matrix:
        runs-on: ubuntu-latest
        strategy:
          fail-fast: false
        steps:
          - run: echo ${{ matrix }}
      computed-axis:
        runs-on: ubuntu-latest
        strategy:
          matrix:
            ${{ github.ref }}: [1]
        steps:
          - run: echo ${{ matrix.anything }}
      include-expression:
        runs-on: ubuntu-latest
        strategy:
          matrix:
            os: [a]
            include: ${{ fromJSON('[]') }}
        steps:
          - run: echo ${{ matrix.anything }}
      include-entry-expression:
        runs-on: ubuntu-latest
        strategy:
          matrix:
            os: [a]
            include: ['${{ fromJSON(''{}'') }}']
        steps:
          - run: echo ${{ matrix.anything }}
      include-computed-key:
        runs-on: ubuntu-latest
        strategy:
          matrix:
            os: [a]
            include:
              - ${{ github.ref }}: 1
        steps:
          - run: echo ${{ matrix.anything }}
"#};

const CALLED: &str = indoc! {r#"
    on:
      workflow_call:
        outputs:
          from_callee:
            value: x
    jobs:
      inner:
        runs-on: ubuntu-latest
        steps:
          - run: echo
"#};

const JAVASCRIPT_ACTION: &str = indoc! {r#"
    name: j
    description: d
    outputs:
      declared:
        description: d
    runs:
      using: node20
      main: index.js
"#};

const COMPOSITE_ACTION: &str = indoc! {r#"
    name: c
    description: d
    outputs:
      declared:
        description: d
        value: x
    runs:
      using: composite
      steps:
        - run: echo
          shell: bash
"#};

#[test]
fn contexts_are_typed_from_triggers_jobs_matrices_and_steps() {
    let mut builder = ProjectBuilder::new();
    let caller = builder
        .add_document(
            "caller.yml",
            CALLER,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let called = builder
        .add_document(
            "called.yml",
            CALLED,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    for (uses, text, path) in [
        ("./javascript", JAVASCRIPT_ACTION, "javascript"),
        ("./composite", COMPOSITE_ACTION, "composite"),
    ] {
        let manifest = builder
            .add_document(
                format!("{path}/action.yml"),
                text,
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName,
            )
            .unwrap();
        let action = builder
            .add_action(Action {
                identity: ActionIdentity::DirectoryInProject {
                    path: path.to_owned(),
                },
                declaration: ActionDeclaration::ManifestFile { manifest },
            })
            .unwrap();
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
    let docker = builder
        .add_action(Action {
            identity: ActionIdentity::ContainerImage {
                image: "alpine".to_owned(),
            },
            declaration: ActionDeclaration::ContainerImageInUses {
                image: "alpine".to_owned(),
            },
        })
        .unwrap();
    let docker_location = builder
        .uses_sites()
        .into_iter()
        .find(|site| site.specification.text.value == "docker://alpine")
        .unwrap()
        .id;
    builder
        .resolve_uses(docker_location, UsesResolution::Action(docker))
        .unwrap();
    let call_location = builder
        .uses_sites()
        .into_iter()
        .find(|site| {
            site.location.document == caller
                && matches!(site.caller, UsesCaller::Job(_))
                && site.specification.text.value == "./.github/workflows/called.yml"
        })
        .unwrap()
        .id;
    builder
        .resolve_uses(call_location, UsesResolution::ReusableWorkflow(called))
        .unwrap();
    let project = builder.build();
    let facts = SemanticFacts::new(&project);
    let typed: Vec<(String, String, usize)> = facts
        .expression_occurrences()
        .iter()
        .filter(|occurrence| occurrence.document.id() == caller)
        .map(|occurrence| {
            let ExpressionMeaning::Analyzed(analysis) = &occurrence.meaning else {
                panic!("{}", occurrence.expression.text);
            };
            (
                occurrence.expression.text.trim().to_owned(),
                analysis.value_type.to_string(),
                analysis.problems.len(),
            )
        })
        .collect();
    let expected: Vec<(String, String, usize)> = [
        ("jobs.produce.outputs.value", "string", 0),
        ("jobs.call.outputs.from_callee", "string", 0),
        ("jobs.unresolved.outputs.anything", "string", 0),
        ("fromJSON('[1]')", "array<number>", 0),
        ("github.ref", "string", 0),
        ("github.ref", "string", 0),
        ("github.ref", "string", 0),
        ("fromJSON('{}')", "{}", 0),
        ("fromJSON('{}')", "{}", 0),
        ("github.ref", "string", 0),
        ("fromJSON('[]')", "array<any>", 0),
        ("fromJSON('{}')", "{}", 0),
        ("github.ref", "string", 0),
        ("inputs.flag", "any", 0),
        ("inputs.count", "number", 0),
        ("inputs.name", "string", 0),
        ("inputs.untyped", "any", 0),
        ("inputs.choice", "string", 0),
        ("inputs.target", "string", 0),
        ("inputs.bare", "string", 0),
        ("needs.produce.outputs", "{value: string}", 0),
        ("needs.computed.outputs", "{}", 0),
        ("needs.call.outputs", "{from_callee: string}", 0),
        ("needs.unresolved.outputs", "{string => string}", 0),
        ("needs.ghost.outputs", "{string => string}", 0),
        ("needs.produce.result", "string", 0),
        ("matrix.os", "any", 0),
        ("matrix.flag", "bool", 0),
        ("matrix.version", "number", 0),
        ("matrix.mixed", "any", 0),
        ("matrix.extra", "number", 0),
        ("steps.run_step.outputs", "{string => string}", 0),
        ("steps.inside.outcome", "string", 0),
        (
            "steps.javascript.outputs",
            "{declared: string; string => string}",
            0,
        ),
        ("steps.composite.outputs", "{declared: string}", 0),
        ("steps.docker.outputs", "{string => string}", 0),
        ("strategy.job-index", "number", 0),
        ("runner.os", "string", 0),
        (
            "job.services",
            "{string => {id: string; network: string; ports: {string => string}}}",
            0,
        ),
        ("secrets.GITHUB_TOKEN", "string", 0),
        (
            "github.event",
            "{inputs: {bare: string; choice: string; flag: string; target: string}; string => any}",
            0,
        ),
        ("matrix.anything", "any", 0),
        ("matrix.anything", "any", 0),
        ("matrix", "{}", 0),
        ("matrix.anything", "any", 0),
        ("matrix.anything", "any", 0),
        ("matrix.anything", "any", 0),
        ("matrix.anything", "any", 0),
    ]
    .into_iter()
    .map(|(text, value_type, problems)| (text.to_owned(), value_type.to_owned(), problems))
    .collect();
    assert_eq!(typed, expected);
}

#[test]
fn matrix_values_written_as_expressions_take_the_type_of_the_expression() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "workflow.yml",
            indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    strategy:
                      matrix:
                        listed: ${{ github.event.commits.*.id }}
                        scalar: ${{ github.ref }}
                        row: ['${{ github.ref }}']
                    steps:
                      - run: echo ${{ matrix.listed }} ${{ matrix.scalar }} ${{ matrix.row }} ${{ github.event }}
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let project = builder.build();
    let facts = SemanticFacts::new(&project);
    let typed: Vec<(String, String)> = facts
        .expression_occurrences()
        .iter()
        .filter_map(|occurrence| match &occurrence.meaning {
            ExpressionMeaning::Analyzed(analysis) => Some((
                occurrence.expression.text.trim().to_owned(),
                analysis.value_type.to_string(),
            )),
            ExpressionMeaning::NotAnalyzedBecauseOfSyntaxErrors => None,
        })
        .filter(|(text, _)| text.starts_with("matrix.") || text == "github.event")
        .collect();
    assert_eq!(
        typed,
        [
            ("matrix.listed".to_owned(), "string".to_owned()),
            ("matrix.scalar".to_owned(), "any".to_owned()),
            ("matrix.row".to_owned(), "string".to_owned()),
            ("github.event".to_owned(), "object".to_owned()),
        ]
    );
}

fn typed_expressions(workflow: &str) -> Vec<(String, String, usize)> {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "workflow.yml",
            workflow,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let project = builder.build();
    let facts = SemanticFacts::new(&project);
    facts
        .expression_occurrences()
        .iter()
        .map(|occurrence| {
            let ExpressionMeaning::Analyzed(analysis) = &occurrence.meaning else {
                panic!("{}", occurrence.expression.text);
            };
            (
                occurrence.expression.text.trim().to_owned(),
                analysis.value_type.to_string(),
                analysis.problems.len(),
            )
        })
        .collect()
}

fn event_expressions_typed_under(
    triggers: &str,
    expressions: &[&str],
) -> Vec<(String, String, usize)> {
    let echoed: Vec<String> = expressions
        .iter()
        .map(|expression| format!("${{{{ {expression} }}}}"))
        .collect();
    typed_expressions(&formatdoc!(
        r#"
            {triggers}jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo {}
        "#,
        echoed.join(" ")
    ))
}

fn owned(expected: &[(&str, &str, usize)]) -> Vec<(String, String, usize)> {
    expected
        .iter()
        .map(|(text, value_type, problems)| {
            ((*text).to_owned(), (*value_type).to_owned(), *problems)
        })
        .collect()
}

#[test]
fn github_event_takes_the_documented_payload_of_the_declared_events_and_activity_types() {
    assert_eq!(
        event_expressions_typed_under(
            indoc! {r#"
                on:
                  issues:
                    types: [opened]
            "#},
            &[
                "github.event.issue.number",
                "github.event.action",
                "github.event.undocumented",
                "github.event[github.ref]"
            ]
        ),
        owned(&[
            ("github.event.issue.number", "number", 0),
            ("github.event.action", "string", 0),
            ("github.event.undocumented", "any", 1),
            ("github.event[github.ref]", "any", 0),
        ])
    );
    assert_eq!(
        event_expressions_typed_under(
            indoc! {r#"
                on:
                  push:
                    branches: [main]
                  pull_request_target:
            "#},
            &[
                "github.event.head_commit.id",
                "github.event.pull_request.number",
                "github.event.undocumented"
            ]
        ),
        owned(&[
            ("github.event.head_commit.id", "string", 0),
            ("github.event.pull_request.number", "number", 0),
            ("github.event.undocumented", "any", 1),
        ])
    );
    assert_eq!(
        event_expressions_typed_under(
            indoc! {r#"
                on:
                  issues:
                    types: []
            "#},
            &["github.event.issue.number"]
        ),
        owned(&[("github.event.issue.number", "number", 0)])
    );
}

#[test]
fn repository_dispatch_and_workflow_run_payloads_follow_their_special_shapes() {
    assert_eq!(
        event_expressions_typed_under(
            indoc! {r#"
                on:
                  repository_dispatch:
                    types: [anything]
            "#},
            &[
                "github.event.client_payload.chosen.by.sender",
                "github.event.action",
                "github.event.undocumented"
            ]
        ),
        owned(&[
            ("github.event.client_payload.chosen.by.sender", "any", 0),
            ("github.event.action", "string", 0),
            ("github.event.undocumented", "any", 1),
        ])
    );
    assert_eq!(
        event_expressions_typed_under(
            indoc! {r#"
                on:
                  workflow_run:
                    workflows: [Build]
                    types: [completed]
            "#},
            &[
                "github.event.workflow_run.head_repository.homepage",
                "github.event.workflow_run.pull_requests.*.number"
            ]
        ),
        owned(&[
            (
                "github.event.workflow_run.head_repository.homepage",
                "string",
                0
            ),
            (
                "github.event.workflow_run.pull_requests.*.number",
                "array<number>",
                0
            ),
        ])
    );
}

#[test]
fn an_event_without_a_payload_without_activity_types_takes_every_activity_payload() {
    assert_eq!(
        event_expressions_typed_under(
            indoc! {r#"
                on:
                  project_column:
            "#},
            &["github.event.anything", "github.event.project_column.name"]
        ),
        owned(&[
            ("github.event.anything", "any", 1),
            ("github.event.project_column.name", "string", 0)
        ])
    );
}

#[test]
fn github_event_stays_loose_without_documented_payloads_for_every_declared_event() {
    for triggers in [
        indoc! {r#"
            on:
              issues:
                types: [not_an_activity]
        "#},
        "on: [push, schedule]\n",
        indoc! {r#"
            on:
              push:
              workflow_call:
        "#},
        "on: not_an_event\n",
        "name: no triggers\n",
    ] {
        assert_eq!(
            event_expressions_typed_under(triggers, &["github.event.anything"]),
            owned(&[("github.event.anything", "any", 0)]),
            "{triggers}"
        );
    }
}

#[test]
fn declared_workflow_dispatch_inputs_replace_the_documented_inputs_property() {
    assert_eq!(
        event_expressions_typed_under(
            indoc! {r#"
                on:
                  push:
                  workflow_dispatch:
                    inputs:
                      name:
                        type: string
            "#},
            &[
                "github.event.inputs.name",
                "github.event.inputs.undeclared",
                "github.event.head_commit.id"
            ]
        ),
        owned(&[
            ("github.event.inputs.name", "string", 0),
            ("github.event.inputs.undeclared", "any", 1),
            ("github.event.head_commit.id", "string", 0),
        ])
    );
    assert_eq!(
        event_expressions_typed_under(
            "on: workflow_dispatch\n",
            &["github.event.inputs.anything", "github.event.ref"]
        ),
        owned(&[
            ("github.event.inputs.anything", "any", 0),
            ("github.event.ref", "string", 0),
        ])
    );
}

#[test]
fn every_event_and_activity_type_resolves_inside_the_payload_tables() {
    let mut typed_events = std::collections::BTreeSet::new();
    for (_, event) in actionlint_workflow_model::TRIGGER_EVENT_NAMES {
        for (_, activity) in actionlint_workflow_model::ACTIVITY_TYPE_NAMES {
            let typed = event_expressions_typed_under(
                &formatdoc!(
                    r#"
                    on:
                      {event}:
                        types: [{activity}]
                "#
                ),
                &["github.event.undocumented"],
            );
            if typed[0].2 == 1 {
                typed_events.insert(event);
            }
        }
    }
    assert_eq!(
        typed_events.into_iter().collect::<Vec<_>>(),
        [
            "branch_protection_rule",
            "check_run",
            "check_suite",
            "deployment",
            "deployment_status",
            "discussion",
            "discussion_comment",
            "issue_comment",
            "issues",
            "label",
            "merge_group",
            "milestone",
            "project",
            "project_card",
            "project_column",
            "pull_request",
            "pull_request_review",
            "pull_request_review_comment",
            "pull_request_target",
            "registry_package",
            "release",
            "repository_dispatch",
            "watch",
            "workflow_dispatch",
            "workflow_run",
        ]
    );
}
