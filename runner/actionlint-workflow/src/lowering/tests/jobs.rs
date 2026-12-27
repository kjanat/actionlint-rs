use std::sync::Arc;

use crate::lowering::ExpectedShape;
use crate::lowering::FoundShape;
use crate::lowering::GithubAcceptance;
use crate::lowering::LoweringProblemKind;
use crate::lowering::ValueDomain;
use crate::model::CalledWorkflowSecrets;
use crate::model::Concurrency;
use crate::model::Condition;
use crate::model::Container;
use crate::model::DeploymentEnvironment;
use crate::model::JobKind;
use crate::model::MappingPosition;
use crate::model::RunsOn;
use crate::model::ScalarValue;
use crate::model::Snapshot;
use crate::model::Templated;
use crate::model::TemplatedMappingEntry;
use crate::model::UsesReference;
use crate::model::recognised_keys;
use indoc::indoc;

use crate::lowering::tests::common::Fixture;
use crate::lowering::tests::common::first_job;
use crate::lowering::tests::common::implicit_condition;
use crate::lowering::tests::common::literal;
use crate::lowering::tests::common::problem_texts;
use crate::lowering::tests::common::reusable_call;
use crate::lowering::tests::common::step_running;
use crate::lowering::tests::common::text;
use crate::lowering::tests::common::workflow_without_problems;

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
    similar_asserts::assert_eq!(actual: job.id.value, expected: "build");
    assert!(matches!(job.name, Some(Templated::Interpolated(_))));
    let needs: Vec<_> = job
        .needs
        .as_ref()
        .unwrap()
        .job_ids
        .iter()
        .map(|id| id.value.as_str())
        .collect();
    similar_asserts::assert_eq!(actual: needs, expected: ["lint", "test"]);
    similar_asserts::assert_eq!(
        actual: implicit_condition(job.condition.as_ref().unwrap()).text,
        expected: "github.event_name == 'push'"
    );
    assert!(job.strategy.is_some());
    assert!(job.permissions.is_some());
    assert!(matches!(job.concurrency, Some(Concurrency::Configured(_))));
    let running = step_running(job);
    assert!(matches!(
        running.runs_on,
        Some(Templated::SingleExpression(_))
    ));
    similar_asserts::assert_eq!(actual: literal(running.timeout_minutes.as_ref().unwrap()), expected: &30.0);
    similar_asserts::assert_eq!(
        actual: literal(running.cancel_timeout_minutes.as_ref().unwrap()),
        expected: &5.0
    );
    similar_asserts::assert_eq!(actual: literal(running.continue_on_error.as_ref().unwrap()), expected: &false);
    similar_asserts::assert_eq!(
        actual: literal(running.container.as_ref().unwrap()),
        expected: &Container::Image("node:22".to_owned())
    );
    let services = literal(running.services.as_ref().unwrap());
    let TemplatedMappingEntry::Named { name, value } = &services.entries[0] else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: name.value, expected: "redis");
    similar_asserts::assert_eq!(actual: literal(value), expected: &Container::Image("redis:7".to_owned()));
    assert!(running.environment_variables.is_some());
    similar_asserts::assert_eq!(
        actual: literal(running.deployment_environment.as_ref().unwrap()),
        expected: &DeploymentEnvironment::Name("production".to_owned())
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
    similar_asserts::assert_eq!(actual: image.value, expected: "my-image");
    similar_asserts::assert_eq!(actual: running.steps.as_ref().unwrap().items.len(), expected: 1);
    similar_asserts::assert_eq!(actual: fixture.slice(job.id.span), expected: "build");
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
    similar_asserts::assert_eq!(
        actual: values,
        expected: [
            Some(ScalarValue::String("production".to_owned())),
            Some(ScalarValue::Boolean(true)),
            None,
        ]
    );
    assert!(matches!(
        call.secrets,
        Some(CalledWorkflowSecrets::Inherit { .. })
    ));
    similar_asserts::assert_eq!(actual: jobs[0].needs.as_ref().unwrap().job_ids[0].value, expected: "build");
    assert!(matches!(
        jobs[0].condition,
        Some(Condition::SingleExpression(_))
    ));
    assert!(matches!(jobs[0].concurrency, Some(Concurrency::Group(_))));
    let local = reusable_call(&jobs[1]);
    similar_asserts::assert_eq!(
        actual: local.uses.as_ref().unwrap().reference,
        expected: UsesReference::SelfRepository {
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
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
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
                    valid_keys_in_the_mapping: vec!["uses", "secrets"],
                    unknown_keys_in_the_mapping: Arc::from(["steps".to_owned()]),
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
                    usage: crate::lowering::ExpressionUsage::InsertDirective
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
    similar_asserts::assert_eq!(actual: jobs.len(), expected: 3);
    assert!(matches!(jobs[2].kind, JobKind::StepRunning(_)));
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              call:
                uses: o/r/.github/workflows/w.yml@v1
                secrets: [a]
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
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
    similar_asserts::assert_eq!(actual: text(&labels[0]), expected: "self-hosted");
    assert!(matches!(labels[1], Templated::SingleExpression(_)));
    let RunsOn::Group { group, labels } = literal(step_running(&jobs[1]).runs_on.as_ref().unwrap())
    else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: text(group.as_ref().unwrap()), expected: "large");
    similar_asserts::assert_eq!(actual: text(&literal(labels.as_ref().unwrap())[0]), expected: "linux");
    let RunsOn::Group { labels, .. } = literal(step_running(&jobs[2]).runs_on.as_ref().unwrap())
    else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: literal(labels.as_ref().unwrap()).len(), expected: 2);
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
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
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
