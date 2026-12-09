use actionlint_workflow_lowering::{
    ExpectedShape, ExpressionUsage, FoundShape, LoweringProblemKind, ValueDomain,
    permission_levels_of,
};
use actionlint_workflow_model::{
    Concurrency, ConcurrencyQueue, Container, DeploymentEnvironment, MappingPosition,
    PermissionGrant, PermissionLevel, PermissionScope, RawValueKind, ScalarValue, Snapshot,
    Templated, TemplatedMappingEntry,
};
use indoc::indoc;

use crate::common::{
    Fixture, first_job, literal, problem_texts, step_running, text, workflow_without_problems,
};

#[test]
fn permissions_accept_shorthands_and_scopes() {
    let (_, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            permissions:
              contents: write
              id-token: write
              models: read
              pull-requests: none
            jobs:
              a:
                runs-on: x
                permissions: write-all
        "#});
    let PermissionGrant::PerScope(scopes) = &workflow.permissions.as_ref().unwrap().grant else {
        panic!()
    };
    let pairs: Vec<_> = scopes
        .iter()
        .map(|scope| (scope.scope.value, scope.level.value))
        .collect();
    assert_eq!(
        pairs,
        [
            (PermissionScope::Contents, PermissionLevel::Write),
            (PermissionScope::IdToken, PermissionLevel::Write),
            (PermissionScope::Models, PermissionLevel::Read),
            (PermissionScope::PullRequests, PermissionLevel::NoAccess),
        ]
    );
    assert_eq!(
        first_job(&workflow).permissions.as_ref().unwrap().grant,
        PermissionGrant::WriteAll
    );
    let fixture = Fixture::new(indoc! {r#"
            on: push
            permissions:
              id-token: read
              contents: admin
              issues: [read]
            jobs:
              a:
                runs-on: x
                permissions: read
              b:
                runs-on: x
                permissions: [read-all]
        "#});
    let lowered = fixture.workflow();
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [
            (
                "read",
                LoweringProblemKind::DisallowedValue {
                    domain: ValueDomain::PermissionLevel {
                        scope: PermissionScope::IdToken
                    },
                    found: "read".to_owned(),
                    allowed: &["write", "none"],
                }
            ),
            (
                "admin",
                LoweringProblemKind::DisallowedValue {
                    domain: ValueDomain::PermissionLevel {
                        scope: PermissionScope::Contents
                    },
                    found: "admin".to_owned(),
                    allowed: &["read", "write", "none"],
                }
            ),
            (
                "[read]",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::String],
                    found: FoundShape::Sequence,
                }
            ),
            (
                "read",
                LoweringProblemKind::DisallowedValue {
                    domain: ValueDomain::PermissionsShorthand,
                    found: "read".to_owned(),
                    allowed: &["read-all", "write-all"],
                }
            ),
            (
                "[read-all]",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::String, ExpectedShape::Mapping],
                    found: FoundShape::Sequence,
                }
            ),
        ]
    );
    assert_eq!(
        permission_levels_of(PermissionScope::VulnerabilityAlerts),
        ["read", "none"]
    );
    assert_eq!(
        permission_levels_of(PermissionScope::CopilotRequests),
        ["write", "none"]
    );
}

#[test]
fn concurrency_takes_a_group_or_a_mapping() {
    let (_, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            concurrency: ${{ github.workflow }}
            jobs:
              a:
                runs-on: x
                concurrency:
                  group: deploy-${{ github.ref }}
                  cancel-in-progress: ${{ github.ref != 'refs/heads/main' }}
                  queue: max
              b:
                runs-on: x
                concurrency:
                  group: b
                  cancel-in-progress: true
                  queue: single
        "#});
    assert!(matches!(
        workflow.concurrency,
        Some(Concurrency::Group(Templated::SingleExpression(_)))
    ));
    let jobs = &workflow.jobs.as_ref().unwrap().jobs;
    let Some(Concurrency::Configured(configured)) = &jobs[0].concurrency else {
        panic!()
    };
    assert!(matches!(configured.group, Some(Templated::Interpolated(_))));
    assert!(matches!(
        configured.cancel_in_progress,
        Some(Templated::SingleExpression(_))
    ));
    assert_eq!(
        literal(configured.queue.as_ref().unwrap()),
        &ConcurrencyQueue::Maximum
    );
    let Some(Concurrency::Configured(configured)) = &jobs[1].concurrency else {
        panic!()
    };
    assert_eq!(
        literal(configured.cancel_in_progress.as_ref().unwrap()),
        &true
    );
    assert_eq!(
        literal(configured.queue.as_ref().unwrap()),
        &ConcurrencyQueue::Single
    );
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                concurrency:
                  cancel-in-progress: yes
                  queue: all
              b:
                runs-on: x
                concurrency: ''
              c:
                runs-on: x
                concurrency:
                  ${{ insert }}: ${{ fromJSON('{}') }}
        "#});
    let lowered = fixture.workflow();
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [
            (
                indoc! {r#"
                    cancel-in-progress: yes
                          queue: all"#},
                LoweringProblemKind::MissingRequiredKey {
                    key: "group",
                    position: MappingPosition::Concurrency,
                }
            ),
            (
                "yes",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::Boolean],
                    found: FoundShape::String,
                }
            ),
            (
                "all",
                LoweringProblemKind::DisallowedValue {
                    domain: ValueDomain::ConcurrencyQueue,
                    found: "all".to_owned(),
                    allowed: &["single", "max"],
                }
            ),
            ("''", LoweringProblemKind::EmptyString),
        ]
    );
    let workflow = lowered.value.unwrap();
    assert_eq!(workflow.unrecognized.computed_keys.len(), 1);
    assert_eq!(
        workflow.unrecognized.computed_keys[0].position,
        MappingPosition::Concurrency
    );
}

#[test]
fn defaults_allow_expressions_only_at_job_level() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            defaults:
              run:
                shell: ${{ inputs.shell }}
            jobs:
              a:
                runs-on: x
                defaults:
                  run: ${{ fromJSON(inputs.defaults) }}
        "#});
    let lowered = fixture.workflow();
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [(
            "${{ inputs.shell }}",
            LoweringProblemKind::ExpressionNotAllowed {
                usage: ExpressionUsage::Value
            }
        )]
    );
    let workflow = lowered.value.unwrap();
    let defaults = step_running(first_job(&workflow))
        .defaults
        .as_ref()
        .unwrap();
    assert!(matches!(defaults.run, Some(Templated::SingleExpression(_))));
}

#[test]
fn strategy_and_matrix_keep_axes_inserts_and_combinations() {
    let (fixture, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                strategy:
                  fail-fast: false
                  max-parallel: 0x1F
                  matrix:
                    os: [ubuntu-latest, 1, true, ~, 2.5, .inf, -.inf, 0o17, .nan]
                    version: ${{ fromJSON(inputs.versions) }}
                    ${{ inputs.axis }}: [a]
                    ${{ insert }}: ${{ fromJSON(inputs.extra) }}
                    include:
                      - os: windows-latest
                        experimental: true
                      - ${{ fromJSON(inputs.combination) }}
                    exclude: ${{ fromJSON(inputs.exclusions) }}
              b:
                runs-on: x
                strategy: ${{ fromJSON(inputs.strategy) }}
              c:
                runs-on: x
                strategy:
                  matrix: ${{ fromJSON(inputs.matrix) }}
        "#});
    let jobs = &workflow.jobs.as_ref().unwrap().jobs;
    let strategy = literal(jobs[0].strategy.as_ref().unwrap());
    assert_eq!(literal(strategy.fail_fast.as_ref().unwrap()), &false);
    assert_eq!(literal(strategy.max_parallel.as_ref().unwrap()), &31.0);
    let matrix = literal(strategy.matrix.as_ref().unwrap());
    let TemplatedMappingEntry::Named { name, value } = &matrix.axes[0] else {
        panic!()
    };
    assert_eq!(name.value, "os");
    let values: Vec<_> = literal(value)
        .iter()
        .map(|value| match &value.kind {
            RawValueKind::Scalar(ScalarValue::Number(number)) if number.is_nan() => {
                "nan".to_owned()
            }
            RawValueKind::Scalar(scalar) => format!("{scalar:?}"),
            other @ RawValueKind::SingleExpression(_)
            | other @ RawValueKind::Interpolated(_)
            | other @ RawValueKind::Sequence(_)
            | other @ RawValueKind::Mapping(_)
            | other @ RawValueKind::Unavailable => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        values,
        [
            "String(\"ubuntu-latest\")",
            "Number(1.0)",
            "Boolean(true)",
            "Null",
            "Number(2.5)",
            "Number(inf)",
            "Number(-inf)",
            "Number(15.0)",
            "nan",
        ]
    );
    assert!(matches!(
        &matrix.axes[1],
        TemplatedMappingEntry::Named {
            value: Templated::SingleExpression(_),
            ..
        }
    ));
    assert!(matches!(
        &matrix.axes[2],
        TemplatedMappingEntry::ComputedName { .. }
    ));
    let TemplatedMappingEntry::Inserted {
        directive_span,
        value,
    } = &matrix.axes[3]
    else {
        panic!()
    };
    assert_eq!(fixture.slice(*directive_span), "${{ insert }}");
    assert!(matches!(value.kind, RawValueKind::SingleExpression(_)));
    let include = literal(matrix.include.as_ref().unwrap());
    assert_eq!(literal(&include[0]).len(), 2);
    assert!(matches!(include[1], Templated::SingleExpression(_)));
    assert!(matches!(
        matrix.exclude,
        Some(Templated::SingleExpression(_))
    ));
    assert!(matches!(
        jobs[1].strategy,
        Some(Templated::SingleExpression(_))
    ));
    let strategy = literal(jobs[2].strategy.as_ref().unwrap());
    assert!(matches!(
        strategy.matrix,
        Some(Templated::SingleExpression(_))
    ));
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                strategy:
                  matrix:
                    '': [a]
                    os: linux
        "#});
    let lowered = fixture.workflow();
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [
            ("''", LoweringProblemKind::EmptyString),
            (
                "linux",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::Sequence],
                    found: FoundShape::String,
                }
            ),
        ]
    );
}

#[test]
fn containers_services_environments_and_snapshots() {
    let (_, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                container:
                  image: node:22
                  options: --cpus 2
                  env:
                    NODE_ENV: test
                  ports: [80, '${{ matrix.port }}']
                  volumes: [/data:/data]
                  credentials:
                    username: ${{ github.actor }}
                    password: ${{ secrets.TOKEN }}
                services:
                  db:
                    image: postgres
                    entrypoint: /bin/sh
                    command: -c true
                  cache: ${{ matrix.cache }}
                environment:
                  name: production
                  url: ${{ steps.deploy.outputs.url }}
                  deployment: false
                snapshot:
                  image-name: custom
                  if: github.ref == 'refs/heads/main'
                  version: '2'
        "#});
    let running = step_running(first_job(&workflow));
    let Container::Configured(container) = literal(running.container.as_ref().unwrap()) else {
        panic!()
    };
    assert_eq!(text(container.image.as_ref().unwrap()), "node:22");
    assert_eq!(text(container.options.as_ref().unwrap()), "--cpus 2");
    assert!(container.environment_variables.is_some());
    assert_eq!(literal(container.ports.as_ref().unwrap()).len(), 2);
    assert_eq!(literal(container.volumes.as_ref().unwrap()).len(), 1);
    let credentials = literal(container.credentials.as_ref().unwrap());
    assert!(credentials.username.is_some() && credentials.password.is_some());
    let services = literal(running.services.as_ref().unwrap());
    let TemplatedMappingEntry::Named { value, .. } = &services.entries[0] else {
        panic!()
    };
    let Container::Configured(database) = literal(value) else {
        panic!()
    };
    assert_eq!(text(database.entrypoint.as_ref().unwrap()), "/bin/sh");
    assert_eq!(text(database.command.as_ref().unwrap()), "-c true");
    let TemplatedMappingEntry::Named { value, .. } = &services.entries[1] else {
        panic!()
    };
    assert!(matches!(value, Templated::SingleExpression(_)));
    let DeploymentEnvironment::Configured {
        name,
        url,
        deployment,
    } = literal(running.deployment_environment.as_ref().unwrap())
    else {
        panic!()
    };
    assert_eq!(text(name.as_ref().unwrap()), "production");
    assert!(matches!(url, Some(Templated::SingleExpression(_))));
    assert_eq!(literal(deployment.as_ref().unwrap()), &false);
    let Some(Snapshot::Configured {
        image_name,
        condition,
        version,
        ..
    }) = &running.snapshot
    else {
        panic!()
    };
    assert_eq!(image_name.as_ref().unwrap().value, "custom");
    assert!(condition.is_some());
    assert_eq!(version.as_ref().unwrap().value, "2");
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: x
                container: [node]
                services:
                  db: ''
                environment: [prod]
                snapshot: [image]
        "#});
    let lowered = fixture.workflow();
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [
            (
                "[node]",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::String, ExpectedShape::Mapping],
                    found: FoundShape::Sequence,
                }
            ),
            ("''", LoweringProblemKind::EmptyString),
            (
                "[prod]",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::String, ExpectedShape::Mapping],
                    found: FoundShape::Sequence,
                }
            ),
            (
                "[image]",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::String, ExpectedShape::Mapping],
                    found: FoundShape::Sequence,
                }
            ),
        ]
    );
}

#[test]
fn environment_variable_values_follow_runner_string_conversion() {
    let (_, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            env:
              NULL_VALUE: ~
              BOOLEAN_VALUE: True
              NUMBER_VALUE: 1.50
              LITERAL_EXPRESSION: ${{ 'quoted' }}
            jobs: {}
        "#});
    let environment = literal(workflow.environment_variables.as_ref().unwrap());
    let values: Vec<_> = environment
        .entries
        .iter()
        .map(|entry| match entry {
            TemplatedMappingEntry::Named { value, .. } => text(value).to_owned(),
            other @ TemplatedMappingEntry::ComputedName { .. }
            | other @ TemplatedMappingEntry::Inserted { .. } => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(values, ["", "true", "1.50", "quoted"]);
}
