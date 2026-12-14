use actionlint_workflow_model::{
    JobKind, StaticCondition, StepExecution, StepSequenceItem, static_condition,
};
use indoc::indoc;

use crate::lowered_workflow;

#[test]
fn static_conditions_recognise_boolean_constants() {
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
        ]
    );
}
