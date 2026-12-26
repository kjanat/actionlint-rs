use actionlint_github_actions_expressions::value_types::ObjectType;
use actionlint_github_actions_expressions::value_types::ValueType;
use actionlint_project_model::Action;
use actionlint_project_model::ActionDeclaration;
use actionlint_project_model::ActionIdentity;
use actionlint_project_model::DocumentId;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::typed_expressions::ExpressionMeaning;
use actionlint_project_model::typed_expressions::TypedProjectExpressions;
use actionlint_workflow_documents::model::DocumentKind;
use indoc::formatdoc;
use indoc::indoc;

fn workflow_builder(workflow: &str) -> (ProjectBuilder, DocumentId) {
    let mut builder = ProjectBuilder::new();
    let document = builder
        .add_document(
            "workflow.yml",
            workflow,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    (builder, document)
}

fn resolve_uses(builder: &mut ProjectBuilder, specification: &str, resolution: UsesResolution) {
    let site = builder
        .uses_sites()
        .into_iter()
        .find(|site| site.specification.text.value == specification)
        .unwrap()
        .id;
    builder.resolve_uses(site, resolution).unwrap();
}

fn analysed_types(
    project: &Project,
    document: DocumentId,
    prefixes: &[&str],
) -> Vec<(String, ValueType, usize)> {
    let expressions = TypedProjectExpressions::new(project);
    expressions
        .expression_occurrences()
        .iter()
        .filter(|occurrence| occurrence.document.id() == document)
        .filter(|occurrence| {
            let text = occurrence.expression.text.trim();
            prefixes.iter().any(|prefix| text.starts_with(prefix))
        })
        .map(|occurrence| {
            let ExpressionMeaning::Analyzed(analysis) = &occurrence.meaning else {
                panic!("{}", occurrence.expression.text);
            };
            (
                occurrence.expression.text.trim().to_owned(),
                analysis.value_type.clone(),
                analysis.problems.len(),
            )
        })
        .collect()
}

fn typed(expected: Vec<(&str, ValueType, usize)>) -> Vec<(String, ValueType, usize)> {
    expected
        .into_iter()
        .map(|(text, value_type, problems)| (text.to_owned(), value_type, problems))
        .collect()
}

#[test]
fn inputs_take_the_types_of_the_workflow_call_and_workflow_dispatch_inputs() {
    let (builder, workflow) = workflow_builder(indoc! {r#"
        on:
          workflow_call:
            inputs:
              flag: {type: boolean}
              count: {type: number}
              name: {type: string}
              untyped: {description: d}
          workflow_dispatch:
            inputs:
              choice: {type: choice, options: [a]}
              target: {type: environment}
              bare:
              flag: {type: string}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo ${{ inputs.flag }} ${{ inputs.count }} ${{ inputs.name }} ${{ inputs.untyped }} ${{ inputs.choice }} ${{ inputs.target }} ${{ inputs.bare }}
    "#});
    let project = builder.build();
    similar_asserts::assert_eq!(
        actual: analysed_types(&project, workflow, &["inputs."]),
        expected: typed(vec![
            ("inputs.flag", ValueType::Any, 0),
            ("inputs.count", ValueType::Number, 0),
            ("inputs.name", ValueType::String, 0),
            ("inputs.untyped", ValueType::Any, 0),
            ("inputs.choice", ValueType::String, 0),
            ("inputs.target", ValueType::String, 0),
            ("inputs.bare", ValueType::String, 0),
        ]),
    );
}

#[test]
fn github_event_inputs_holds_the_declared_workflow_dispatch_inputs_as_strings() {
    let (builder, workflow) = workflow_builder(indoc! {r#"
        on:
          workflow_call:
          workflow_dispatch:
            inputs:
              choice: {type: choice, options: [a]}
              target: {type: environment}
              bare:
              flag: {type: boolean}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo ${{ github.event }}
    "#});
    let project = builder.build();
    let dispatch_inputs = ObjectType::strict().with_properties([
        ("bare", ValueType::String),
        ("choice", ValueType::String),
        ("flag", ValueType::String),
        ("target", ValueType::String),
    ]);
    similar_asserts::assert_eq!(
        actual: analysed_types(&project, workflow, &["github.event"]),
        expected: typed(vec![(
            "github.event",
            ObjectType::loose()
                .with_property("inputs", dispatch_inputs.into_value_type())
                .into_value_type(),
            0,
        )]),
    );
}

#[test]
fn job_outputs_take_the_outputs_each_job_declares_or_its_called_workflow_returns() {
    let (mut builder, workflow) = workflow_builder(indoc! {r#"
        on:
          workflow_call:
            outputs:
              result:
                value: ${{ jobs.produce.outputs.value }} ${{ jobs.call.outputs.from_callee }} ${{ jobs.unresolved.outputs.anything }}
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
            steps:
              - run: echo ${{ needs.produce.outputs }} ${{ needs.computed.outputs }} ${{ needs.call.outputs }} ${{ needs.unresolved.outputs }} ${{ needs.ghost.outputs }} ${{ needs.produce.result }}
    "#});
    let called = builder
        .add_document(
            "called.yml",
            indoc! {r#"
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
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    resolve_uses(
        &mut builder,
        "./.github/workflows/called.yml",
        UsesResolution::ReusableWorkflow(called),
    );
    let project = builder.build();
    let outputs_named = |name: &str| {
        ObjectType::strict()
            .with_property(name, ValueType::String)
            .into_value_type()
    };
    let any_string_outputs = || ObjectType::map_of(ValueType::String).into_value_type();
    similar_asserts::assert_eq!(
        actual: analysed_types(&project, workflow, &["jobs.", "needs."]),
        expected: typed(vec![
            ("jobs.produce.outputs.value", ValueType::String, 0),
            ("jobs.call.outputs.from_callee", ValueType::String, 0),
            ("jobs.unresolved.outputs.anything", ValueType::String, 0),
            ("needs.produce.outputs", outputs_named("value"), 0),
            (
                "needs.computed.outputs",
                ObjectType::strict().into_value_type(),
                0,
            ),
            ("needs.call.outputs", outputs_named("from_callee"), 0),
            ("needs.unresolved.outputs", any_string_outputs(), 0),
            ("needs.ghost.outputs", any_string_outputs(), 0),
            ("needs.produce.result", ValueType::String, 0),
        ]),
    );
}

#[test]
fn matrix_properties_merge_the_types_of_the_axis_values_and_includes() {
    let (builder, workflow) = workflow_builder(indoc! {r#"
        on: push
        jobs:
          test:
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
              - run: echo ${{ matrix.os }} ${{ matrix.flag }} ${{ matrix.version }} ${{ matrix.mixed }} ${{ matrix.extra }}
    "#});
    let project = builder.build();
    similar_asserts::assert_eq!(
        actual: analysed_types(&project, workflow, &["matrix"]),
        expected: typed(vec![
            ("matrix.os", ValueType::Any, 0),
            ("matrix.flag", ValueType::Boolean, 0),
            ("matrix.version", ValueType::Number, 0),
            ("matrix.mixed", ValueType::Any, 0),
            ("matrix.extra", ValueType::Number, 0),
        ]),
    );
}

/// GitHub kept the original value in run 51800636743, and gave one job only the later value of an
/// extra key in run 51800636565.
#[test]
fn an_include_value_that_no_job_holds_leaves_the_type_of_its_key_alone() {
    let (builder, workflow) = workflow_builder(indoc! {r#"
        on: push
        jobs:
          extended:
            runs-on: ubuntu-latest
            strategy:
              matrix:
                value: ['1', '2']
                include:
                  - value: 1
                    extra: {name: first}
                  - VALUE: 1
                    EXTRA: second
            steps:
              - run: echo ${{ matrix.value }} ${{ matrix.extra }}
    "#});
    let project = builder.build();
    similar_asserts::assert_eq!(
        actual: analysed_types(&project, workflow, &["matrix"]),
        expected: typed(vec![
            ("matrix.value", ValueType::String, 0),
            ("matrix.extra", ValueType::String, 0),
        ]),
    );
}

/// GitHub started a job with the value of the `include` entry in run 51800636435.
#[test]
fn an_include_value_that_a_job_can_hold_joins_the_type_of_its_key() {
    let (builder, workflow) = workflow_builder(indoc! {r#"
        on: push
        jobs:
          added:
            runs-on: ubuntu-latest
            strategy:
              matrix:
                value: ['1', '2']
                include:
                  - value: 3
            steps:
              - run: echo ${{ matrix.value }}
          expression-row:
            runs-on: ubuntu-latest
            strategy:
              matrix:
                value: ['1', '${{ github.ref }}']
                include:
                  - value: 1
            steps:
              - run: echo ${{ matrix.value }}
          expression-include:
            runs-on: ubuntu-latest
            strategy:
              matrix:
                value: ['1', '2']
                include:
                  - value: ${{ github.run_attempt == '1' }}
                    extra: ${{ github.run_attempt == '1' }}
            steps:
              - run: echo ${{ matrix.value }} ${{ matrix.extra }}
          expression-vector:
            runs-on: ubuntu-latest
            strategy:
              matrix:
                value: ${{ fromJSON('["1"]') }}
                include:
                  - value: 2
            steps:
              - run: echo ${{ matrix.value }}
          expression-exclude:
            runs-on: ubuntu-latest
            strategy:
              matrix:
                value: ['1', '2']
                exclude: ${{ fromJSON('[]') }}
                include:
                  - extra: 1
            steps:
              - run: echo ${{ matrix.extra }}
    "#});
    let project = builder.build();
    similar_asserts::assert_eq!(
        actual: analysed_types(&project, workflow, &["matrix"]),
        expected: typed(vec![
            ("matrix.value", ValueType::Any, 0),
            ("matrix.value", ValueType::Any, 0),
            ("matrix.value", ValueType::Any, 0),
            ("matrix.extra", ValueType::Boolean, 0),
            ("matrix.value", ValueType::Any, 0),
            ("matrix.extra", ValueType::Number, 0),
        ]),
    );
}

#[test]
fn a_matrix_without_known_keys_reads_any_property_and_no_matrix_is_an_empty_object() {
    let (builder, workflow) = workflow_builder(indoc! {r#"
        on: push
        jobs:
          dynamic:
            runs-on: ubuntu-latest
            strategy: ${{ fromJSON('{}') }}
            steps:
              - run: echo ${{ matrix.in_a_computed_strategy }}
          dynamic-matrix:
            runs-on: ubuntu-latest
            strategy:
              matrix: ${{ fromJSON('{}') }}
            steps:
              - run: echo ${{ matrix.in_a_computed_matrix }}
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
              - run: echo ${{ matrix.beside_a_computed_axis }}
          include-expression:
            runs-on: ubuntu-latest
            strategy:
              matrix:
                os: [a]
                include: ${{ fromJSON('[]') }}
            steps:
              - run: echo ${{ matrix.beside_a_computed_include }}
          include-entry-expression:
            runs-on: ubuntu-latest
            strategy:
              matrix:
                os: [a]
                include: ['${{ fromJSON(''{}'') }}']
            steps:
              - run: echo ${{ matrix.beside_a_computed_include_entry }}
          include-computed-key:
            runs-on: ubuntu-latest
            strategy:
              matrix:
                os: [a]
                include:
                  - ${{ github.ref }}: 1
            steps:
              - run: echo ${{ matrix.beside_an_include_with_a_computed_key }}
    "#});
    let project = builder.build();
    similar_asserts::assert_eq!(
        actual: analysed_types(&project, workflow, &["matrix"]),
        expected: typed(vec![
            ("matrix.in_a_computed_strategy", ValueType::Any, 0),
            ("matrix.in_a_computed_matrix", ValueType::Any, 0),
            ("matrix", ObjectType::strict().into_value_type(), 0),
            ("matrix.beside_a_computed_axis", ValueType::Any, 0),
            ("matrix.beside_a_computed_include", ValueType::Any, 0),
            ("matrix.beside_a_computed_include_entry", ValueType::Any, 0),
            ("matrix.beside_an_include_with_a_computed_key", ValueType::Any, 0),
        ]),
    );
}

#[test]
fn step_outputs_follow_the_outputs_the_action_of_each_step_declares() {
    let (mut builder, workflow) = workflow_builder(indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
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
              - run: echo ${{ steps.run_step.outputs }} ${{ steps.inside.outcome }} ${{ steps.javascript.outputs }} ${{ steps.composite.outputs }} ${{ steps.docker.outputs }}
    "#});
    for (path, manifest) in [
        (
            "javascript",
            indoc! {r#"
                name: j
                description: d
                outputs:
                  declared:
                    description: d
                runs:
                  using: node20
                  main: index.js
            "#},
        ),
        (
            "composite",
            indoc! {r#"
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
            "#},
        ),
    ] {
        let manifest = builder
            .add_document(
                format!("{path}/action.yml"),
                manifest,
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
        resolve_uses(
            &mut builder,
            &format!("./{path}"),
            UsesResolution::Action(action),
        );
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
    resolve_uses(
        &mut builder,
        "docker://alpine",
        UsesResolution::Action(docker),
    );
    let project = builder.build();
    let any_string_outputs = || ObjectType::map_of(ValueType::String);
    similar_asserts::assert_eq!(
        actual: analysed_types(&project, workflow, &["steps."]),
        expected: typed(vec![
            ("steps.run_step.outputs", any_string_outputs().into_value_type(), 0),
            ("steps.inside.outcome", ValueType::String, 0),
            (
                "steps.javascript.outputs",
                any_string_outputs()
                    .with_property("declared", ValueType::String)
                    .into_value_type(),
                0,
            ),
            (
                "steps.composite.outputs",
                ObjectType::strict()
                    .with_property("declared", ValueType::String)
                    .into_value_type(),
                0,
            ),
            ("steps.docker.outputs", any_string_outputs().into_value_type(), 0),
        ]),
    );
}

#[test]
fn the_strategy_runner_job_and_secrets_contexts_have_their_documented_properties() {
    let (builder, workflow) = workflow_builder(indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo ${{ strategy.job-index }} ${{ runner.os }} ${{ job.services }} ${{ secrets.GITHUB_TOKEN }}
    "#});
    let project = builder.build();
    let service = ObjectType::strict().with_properties([
        ("id", ValueType::String),
        ("network", ValueType::String),
        (
            "ports",
            ObjectType::map_of(ValueType::String).into_value_type(),
        ),
    ]);
    similar_asserts::assert_eq!(
        actual: analysed_types(&project, workflow, &["strategy.", "runner.", "job.", "secrets."]),
        expected: typed(vec![
            ("strategy.job-index", ValueType::Number, 0),
            ("runner.os", ValueType::String, 0),
            (
                "job.services",
                ObjectType::map_of(service.into_value_type()).into_value_type(),
                0,
            ),
            ("secrets.GITHUB_TOKEN", ValueType::String, 0),
        ]),
    );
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
    let expressions = TypedProjectExpressions::new(&project);
    let typed: Vec<(String, String)> = expressions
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
    similar_asserts::assert_eq!(
        actual: typed,
        expected: [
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
    let expressions = TypedProjectExpressions::new(&project);
    expressions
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
    similar_asserts::assert_eq!(
        actual: event_expressions_typed_under(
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
        expected: owned(&[
            ("github.event.issue.number", "number", 0),
            ("github.event.action", "string", 0),
            ("github.event.undocumented", "any", 1),
            ("github.event[github.ref]", "any", 0),
        ])
    );
    similar_asserts::assert_eq!(
        actual: event_expressions_typed_under(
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
        expected: owned(&[
            ("github.event.head_commit.id", "string", 0),
            ("github.event.pull_request.number", "number", 0),
            ("github.event.undocumented", "any", 1),
        ])
    );
    similar_asserts::assert_eq!(
        actual: event_expressions_typed_under(
            indoc! {r#"
                on:
                  issues:
                    types: []
            "#},
            &["github.event.issue.number"]
        ),
        expected: owned(&[("github.event.issue.number", "number", 0)])
    );
}

#[test]
fn repository_dispatch_and_workflow_run_payloads_follow_their_special_shapes() {
    similar_asserts::assert_eq!(
        actual: event_expressions_typed_under(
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
        expected: owned(&[
            ("github.event.client_payload.chosen.by.sender", "any", 0),
            ("github.event.action", "string", 0),
            ("github.event.undocumented", "any", 1),
        ])
    );
    similar_asserts::assert_eq!(
        actual: event_expressions_typed_under(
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
        expected: owned(&[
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
    similar_asserts::assert_eq!(
        actual: event_expressions_typed_under(
            indoc! {r#"
                on:
                  project_column:
            "#},
            &["github.event.anything", "github.event.project_column.name"]
        ),
        expected: owned(&[
            ("github.event.anything", "any", 1),
            ("github.event.project_column.name", "string", 0)
        ])
    );
}

#[test]
fn a_scheduled_run_has_the_payload_that_the_language_services_list() {
    let schedule = indoc! {r#"
        on:
          schedule:
            - cron: '0 0 * * *'
    "#};
    let read = [
        "github.event.schedule",
        "github.event.workflow",
        "github.event.repository.full_name",
        "github.event.organization.login",
        "github.event.pull_request.number",
        "github.event.head_commit.id",
    ];
    similar_asserts::assert_eq!(
        actual: event_expressions_typed_under(schedule, &read),
        expected: owned(&[
            ("github.event.schedule", "string", 0),
            ("github.event.workflow", "string", 0),
            ("github.event.repository.full_name", "any", 0),
            ("github.event.organization.login", "any", 0),
            ("github.event.pull_request.number", "any", 1),
            ("github.event.head_commit.id", "any", 1),
        ])
    );
    similar_asserts::assert_eq!(
        actual: event_expressions_typed_under(&format!("{schedule}  push:\n"), &read),
        expected: owned(&[
            ("github.event.schedule", "string", 0),
            ("github.event.workflow", "string", 0),
            ("github.event.repository.full_name", "any", 0),
            ("github.event.organization.login", "any", 0),
            ("github.event.pull_request.number", "any", 1),
            ("github.event.head_commit.id", "string", 0),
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
        "on: [push, image_version]\n",
        indoc! {r#"
            on:
              push:
              workflow_call:
        "#},
        "on: not_an_event\n",
        "name: no triggers\n",
    ] {
        similar_asserts::assert_eq!(
            actual: event_expressions_typed_under(triggers, &["github.event.anything"]),
            expected: owned(&[("github.event.anything", "any", 0)]),
            "{triggers}"
        );
    }
}

#[test]
fn declared_workflow_dispatch_inputs_replace_the_documented_inputs_property() {
    similar_asserts::assert_eq!(
        actual: event_expressions_typed_under(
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
        expected: owned(&[
            ("github.event.inputs.name", "string", 0),
            ("github.event.inputs.undeclared", "any", 1),
            ("github.event.head_commit.id", "string", 0),
        ])
    );
    similar_asserts::assert_eq!(
        actual: event_expressions_typed_under(
            "on: workflow_dispatch\n",
            &["github.event.inputs.anything", "github.event.ref"]
        ),
        expected: owned(&[
            ("github.event.inputs.anything", "any", 0),
            ("github.event.ref", "string", 0),
        ])
    );
}

#[test]
fn every_event_and_activity_type_resolves_inside_the_payload_tables() {
    let mut typed_events = std::collections::BTreeSet::new();
    for (_, event) in actionlint_workflow_documents::model::TRIGGER_EVENT_NAMES {
        for (_, activity) in actionlint_workflow_documents::model::ACTIVITY_TYPE_NAMES {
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
    similar_asserts::assert_eq!(
        actual: typed_events.into_iter().collect::<Vec<_>>(),
        expected: [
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
            "schedule",
            "watch",
            "workflow_dispatch",
            "workflow_run",
        ]
    );
}

#[test]
fn undeclared_needs_jobs_later_steps_and_missing_matrix_keys_or_inputs_are_problems() {
    similar_asserts::assert_eq!(
        actual: typed_expressions(indoc! {r#"
            on:
              workflow_dispatch:
                inputs:
                  level:
                    type: number
            jobs:
              first:
                runs-on: ubuntu-latest
                outputs:
                  version: ${{ steps.read.outputs.version }}
                steps:
                  - id: read
                    run: echo
              second:
                needs: first
                runs-on: ${{ matrix.os }}
                strategy:
                  matrix:
                    os: [ubuntu-latest]
                    include:
                      - extra: 1
                steps:
                  - run: echo ${{ needs.first.outputs.version }} ${{ needs.first.outputs.missing }} ${{ needs.other.result }}
                  - run: echo ${{ steps.later.outputs.x }} ${{ matrix.extra }} ${{ matrix.missing }} ${{ inputs.level }} ${{ inputs.missing }}
                  - id: later
                    run: echo
        "#}),
        expected: owned(&[
            ("steps.read.outputs.version", "string", 0),
            ("matrix.os", "string", 0),
            ("needs.first.outputs.version", "string", 0),
            ("needs.first.outputs.missing", "any", 1),
            ("needs.other.result", "any", 1),
            ("steps.later.outputs.x", "any", 1),
            ("matrix.extra", "number", 0),
            ("matrix.missing", "any", 1),
            ("inputs.level", "number", 0),
            ("inputs.missing", "any", 1),
        ]),
    );
}

#[test]
fn a_composite_action_reads_its_declared_inputs_without_case() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "inner/action.yml",
            indoc! {r#"
                name: inner
                description: test
                inputs:
                  Token:
                    description: t
                runs:
                  using: composite
                  steps:
                    - run: echo ${{ inputs.token }} ${{ inputs.other }}
                      shell: bash
            "#},
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let project = builder.build();
    let expressions = TypedProjectExpressions::new(&project);
    let typed: Vec<(String, String, usize)> = expressions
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
        .collect();
    similar_asserts::assert_eq!(
        actual: typed,
        expected: owned(&[("inputs.token", "string", 0), ("inputs.other", "any", 1)]),
    );
}
