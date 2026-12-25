use actionlint_workflow_documents::model::{JobKind, StepExecution, StepSequenceItem};
use actionlint_workflow_documents::model_queries::{StaticCondition, static_condition};
use indoc::indoc;

use crate::lowered_workflow;

#[test]
fn static_conditions_recognise_constants_by_their_truth_and_success_as_an_absent_condition() {
    let workflow = lowered_workflow(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: a
                  - run: b
                    if: true
                  - run: c
                    if: ${{ (false) }}
                  - run: d
                    if: github.ref
                  - run: e
                    if: ${{ github.ref }} and more
                  - run: f
                    if: ''
                  - run: g
                    if: success()
                  - run: h
                    if: ${{ (SUCCESS()) }}
                  - run: i
                    if: ${{ 1 }}
                  - run: j
                    if: format('{0}', 'yes')
                  - run: k
                    if: ${{ 0 }}
                  - run: l
                    if: ${{ null }}
                  - run: m
                    if: always()
                  - run: n
                    if: success() && github.ref
                  - run: o
                    if: ${{ '' }}
                  - run: p
                    if: ${{ 'false' }}
                  - run: q
                    if: ${{ 'success()' }}
                  - run: r
                    if: ${{ 'always()' }}
        "#});
    let JobKind::StepRunning(job) = &workflow.jobs.as_ref().unwrap().jobs[0].kind else {
        panic!("{:?}", workflow.jobs)
    };
    let conditions: Vec<StaticCondition> = job
        .steps
        .as_ref()
        .unwrap()
        .items
        .iter()
        .map(|item| {
            let StepSequenceItem::Step(step) = item else {
                panic!("{item:?}")
            };
            match &step.execution {
                StepExecution::RunScript(run) => static_condition(run.condition.as_ref()),
                StepExecution::UsesAction(_)
                | StepExecution::WaitForBackgroundSteps(_)
                | StepExecution::WaitForAllBackgroundSteps(_)
                | StepExecution::CancelBackgroundStep(_)
                | StepExecution::Ambiguous(_)
                | StepExecution::Undetermined => panic!("{:?}", step.execution),
            }
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: conditions,
        expected: [
            StaticCondition::Absent,
            StaticCondition::ConstantTrue,
            StaticCondition::ConstantFalse,
            StaticCondition::DependsOnRuntime,
            StaticCondition::DependsOnRuntime,
            StaticCondition::Absent,
            StaticCondition::ConstantTrue,
            StaticCondition::ConstantTrue,
            StaticCondition::ConstantTrue,
            StaticCondition::ConstantTrue,
            StaticCondition::ConstantFalse,
            StaticCondition::ConstantFalse,
            StaticCondition::DependsOnRuntime,
            StaticCondition::DependsOnRuntime,
            StaticCondition::Absent,
            StaticCondition::ConstantFalse,
            StaticCondition::ConstantTrue,
            StaticCondition::DependsOnRuntime,
        ]
    );
}

#[test]
fn a_condition_that_indexes_a_constant_array_is_a_constant() {
    let workflow = lowered_workflow(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: a
                    if: ${{ fromJSON('[false]')[0] }}
                  - run: b
                    if: ${{ fromJSON('[false]')['0'] }}
                  - run: c
                    if: ${{ fromJSON('[false]')[0.5] }}
        "#});
    let JobKind::StepRunning(job) = &workflow.jobs.as_ref().unwrap().jobs[0].kind else {
        panic!("{:?}", workflow.jobs)
    };
    let conditions: Vec<StaticCondition> = job
        .steps
        .as_ref()
        .unwrap()
        .items
        .iter()
        .map(|item| match item {
            StepSequenceItem::Step(step) => match &step.execution {
                StepExecution::RunScript(run) => static_condition(run.condition.as_ref()),
                StepExecution::UsesAction(_)
                | StepExecution::WaitForBackgroundSteps(_)
                | StepExecution::WaitForAllBackgroundSteps(_)
                | StepExecution::CancelBackgroundStep(_)
                | StepExecution::Ambiguous(_)
                | StepExecution::Undetermined => panic!("{:?}", step.execution),
            },
            StepSequenceItem::Parallel(_) => panic!("{item:?}"),
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: conditions,
        expected: [StaticCondition::ConstantFalse; 3]
    );
}
