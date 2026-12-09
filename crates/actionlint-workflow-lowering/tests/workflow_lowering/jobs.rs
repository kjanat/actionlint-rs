use actionlint_workflow_lowering::{
    ExpectedShape, FoundShape, GithubAcceptance, LoweringProblemKind, ValueDomain, recognised_keys,
};
use actionlint_workflow_model::{
    CalledWorkflowSecrets, Concurrency, Condition, Container, DeploymentEnvironment, JobKind,
    MappingPosition, RunsOn, ScalarValue, Snapshot, Templated, TemplatedMappingEntry,
    UsesReference,
};
use indoc::indoc;

use crate::common::{
    Fixture, first_job, implicit_condition, literal, problem_texts, reusable_call, step_running,
    text, workflow_without_problems,
};

#[test]
fn a_step_running_job_lowers_every_key() {
    let (fixture, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            jobs:
              build:
                name: Build ${{ matrix.os }}
                needs: [lint, test]
                if: github.event_name == 'push'
                strategy:
                  matrix:
                    os: [ubuntu-latest]
                runs-on: ${{ matrix.os }}
                timeout-minutes: 30
                cancel-timeout-minutes: 5
                continue-on-error: false
                container: node:22
                services:
                  redis: redis:7
                env:
                  CI: 'true'
                environment: production
                permissions:
                  contents: read
                concurrency:
                  group: build
                outputs:
                  digest: ${{ steps.build.outputs.digest }}
                defaults:
                  run:
                    working-directory: ${{ github.workspace }}
                snapshot: my-image
                steps:
                  - run: make
        "#});
    let job = first_job(&workflow);
    assert_eq!(job.id.value, "build");
    assert!(matches!(job.name, Some(Templated::Interpolated(_))));
    let needs: Vec<_> = job
        .needs
        .as_ref()
        .unwrap()
        .job_ids
        .iter()
        .map(|id| id.value.as_str())
        .collect();
    assert_eq!(needs, ["lint", "test"]);
    assert_eq!(
        implicit_condition(job.condition.as_ref().unwrap()).text,
        "github.event_name == 'push'"
    );
    assert!(job.strategy.is_some());
    assert!(job.permissions.is_some());
    assert!(matches!(job.concurrency, Some(Concurrency::Configured(_))));
    let running = step_running(job);
    assert!(matches!(
        running.runs_on,
        Some(Templated::SingleExpression(_))
    ));
    assert_eq!(literal(running.timeout_minutes.as_ref().unwrap()), &30.0);
    assert_eq!(
        literal(running.cancel_timeout_minutes.as_ref().unwrap()),
        &5.0
    );
    assert_eq!(literal(running.continue_on_error.as_ref().unwrap()), &false);
    assert_eq!(
        literal(running.container.as_ref().unwrap()),
        &Container::Image("node:22".to_owned())
    );
    let services = literal(running.services.as_ref().unwrap());
    let TemplatedMappingEntry::Named { name, value } = &services.entries[0] else {
        panic!()
    };
    assert_eq!(name.value, "redis");
    assert_eq!(literal(value), &Container::Image("redis:7".to_owned()));
    assert!(running.environment_variables.is_some());
    assert_eq!(
        literal(running.deployment_environment.as_ref().unwrap()),
        &DeploymentEnvironment::Name("production".to_owned())
    );
    let outputs = running.outputs.as_ref().unwrap();
    assert!(matches!(
        &outputs.entries[0],
        TemplatedMappingEntry::Named {
            value: Templated::SingleExpression(_),
            ..
        }
    ));
    let defaults = running.defaults.as_ref().unwrap();
    let run = literal(defaults.run.as_ref().unwrap());
    assert!(matches!(
        run.working_directory,
        Some(Templated::SingleExpression(_))
    ));
    let Some(Snapshot::ImageName(image)) = &running.snapshot else {
        panic!()
    };
    assert_eq!(image.value, "my-image");
    assert_eq!(running.steps.as_ref().unwrap().items.len(), 1);
    assert_eq!(fixture.slice(job.id.span), "build");
}

#[test]
fn a_job_with_uses_calls_a_reusable_workflow() {
    let (_, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            jobs:
              call:
                name: Call
                uses: octo/repo/.github/workflows/deploy.yml@v1
                with:
                  environment: production
                  dry-run: true
                  retries: ${{ github.run_attempt }}
                secrets: inherit
                needs: build
                if: ${{ always() }}
                permissions: write-all
                concurrency: deploy
                strategy:
                  max-parallel: 2
              local:
                uses: ./.github/workflows/local.yml
                secrets:
                  token: ${{ secrets.TOKEN }}
        "#});
    let jobs = &workflow.jobs.as_ref().unwrap().jobs;
    let call = reusable_call(&jobs[0]);
    assert!(matches!(
        call.uses.as_ref().unwrap().reference,
        UsesReference::Repository(_)
    ));
    let inputs = call.inputs.as_ref().unwrap();
    let values: Vec<_> = inputs
        .entries
        .iter()
        .map(|entry| match entry {
            TemplatedMappingEntry::Named { value, .. } => value.literal().cloned(),
            other @ TemplatedMappingEntry::ComputedName { .. }
            | other @ TemplatedMappingEntry::Inserted { .. } => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        values,
        [
            Some(ScalarValue::String("production".to_owned())),
            Some(ScalarValue::Boolean(true)),
            None,
        ]
    );
    assert!(matches!(
        call.secrets,
        Some(CalledWorkflowSecrets::Inherit { .. })
    ));
    assert_eq!(jobs[0].needs.as_ref().unwrap().job_ids[0].value, "build");
    assert!(matches!(jobs[0].condition, Some(Condition::Templated(_))));
    assert!(matches!(jobs[0].concurrency, Some(Concurrency::Group(_))));
    let local = reusable_call(&jobs[1]);
    assert_eq!(
        local.uses.as_ref().unwrap().reference,
        UsesReference::SelfRepository {
            path: ".github/workflows/local.yml".to_owned()
        }
    );
    assert!(matches!(
        local.secrets,
        Some(CalledWorkflowSecrets::Passed(_))
    ));
}

#[test]
fn job_problems() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              '':
                uses: o/r/.github/workflows/w.yml@v1
                secrets: share
                steps: []
              numbers:
                uses: o/r/.github/workflows/w.yml@v1
                secrets: 3
                with:
                  ${{ insert }}: {}
              listed: [a]
              plain:
                steps: []
        "#});
    let lowered = fixture.workflow();
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [
            ("''", LoweringProblemKind::EmptyString),
            (
                "share",
                LoweringProblemKind::DisallowedValue {
                    domain: ValueDomain::CalledWorkflowSecrets,
                    found: "share".to_owned(),
                    allowed: &["inherit"],
                }
            ),
            (
                "steps",
                LoweringProblemKind::UnknownKey {
                    key: "steps".to_owned(),
                    position: MappingPosition::ReusableWorkflowCallJob,
                    valid_keys: recognised_keys(MappingPosition::ReusableWorkflowCallJob),
                    acceptance: GithubAcceptance::Rejected,
                }
            ),
            (
                "3",
                LoweringProblemKind::DisallowedValue {
                    domain: ValueDomain::CalledWorkflowSecrets,
                    found: "3".to_owned(),
                    allowed: &["inherit"],
                }
            ),
            (
                "${{ insert }}",
                LoweringProblemKind::ExpressionNotAllowed {
                    usage: actionlint_workflow_lowering::ExpressionUsage::InsertDirective
                }
            ),
            (
                "[a]",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::Mapping],
                    found: FoundShape::Sequence,
                }
            ),
            (
                "steps: []",
                LoweringProblemKind::MissingRequiredKey {
                    key: "runs-on",
                    position: MappingPosition::StepRunningJob,
                }
            ),
        ]
    );
    let workflow = lowered.value.unwrap();
    let jobs = &workflow.jobs.unwrap().jobs;
    assert_eq!(jobs.len(), 3);
    assert!(matches!(jobs[2].kind, JobKind::StepRunning(_)));
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              call:
                uses: o/r/.github/workflows/w.yml@v1
                secrets: [a]
        "#});
    let lowered = fixture.workflow();
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [(
            "[a]",
            LoweringProblemKind::WrongValueShape {
                expected: &[ExpectedShape::String, ExpectedShape::Mapping],
                found: FoundShape::Sequence,
            }
        )]
    );
}

#[test]
fn runs_on_accepts_labels_groups_and_expressions() {
    let (_, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: [self-hosted, '${{ matrix.arch }}']
              b:
                runs-on:
                  group: large
                  labels: linux
              c:
                runs-on:
                  labels: [x64, gpu]
              d:
                runs-on:
                  labels: ${{ fromJSON(inputs.labels) }}
        "#});
    let jobs = &workflow.jobs.as_ref().unwrap().jobs;
    let RunsOn::Labels(labels) = literal(step_running(&jobs[0]).runs_on.as_ref().unwrap()) else {
        panic!()
    };
    assert_eq!(text(&labels[0]), "self-hosted");
    assert!(matches!(labels[1], Templated::SingleExpression(_)));
    let RunsOn::Group { group, labels } = literal(step_running(&jobs[1]).runs_on.as_ref().unwrap())
    else {
        panic!()
    };
    assert_eq!(text(group.as_ref().unwrap()), "large");
    assert_eq!(text(&literal(labels.as_ref().unwrap())[0]), "linux");
    let RunsOn::Group { labels, .. } = literal(step_running(&jobs[2]).runs_on.as_ref().unwrap())
    else {
        panic!()
    };
    assert_eq!(literal(labels.as_ref().unwrap()).len(), 2);
    let RunsOn::Group { labels, .. } = literal(step_running(&jobs[3]).runs_on.as_ref().unwrap())
    else {
        panic!()
    };
    assert!(matches!(labels, Some(Templated::SingleExpression(_))));
    let fixture = Fixture::new(indoc! {r#"
        on: push
        jobs:
          a:
            runs-on:
              labels: {x: y}
    "#});
    let lowered = fixture.workflow();
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [(
            "{x: y}",
            LoweringProblemKind::WrongValueShape {
                expected: &[
                    ExpectedShape::String,
                    ExpectedShape::Sequence,
                    ExpectedShape::Mapping
                ],
                found: FoundShape::Mapping,
            }
        )]
    );
}
