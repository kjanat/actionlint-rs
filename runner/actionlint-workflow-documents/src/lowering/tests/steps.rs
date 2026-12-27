use std::sync::Arc;

use crate::lowering::ExpectedShape;
use crate::lowering::ExpressionUsage;
use crate::lowering::FoundShape;
use crate::lowering::GithubAcceptance;
use crate::lowering::LoweringProblemKind;
use crate::model::LiteralActionInput;
use crate::model::MappingPosition;
use crate::model::StepExecution;
use crate::model::StepExecutionCandidate;
use crate::model::StepSequenceItem;
use crate::model::Templated;
use crate::model::TemplatedMappingEntry;
use crate::model::WaitAllValue;
use crate::model::recognised_keys;
use indoc::indoc;

use crate::lowering::tests::common::Fixture;
use crate::lowering::tests::common::first_job;
use crate::lowering::tests::common::implicit_condition;
use crate::lowering::tests::common::literal;
use crate::lowering::tests::common::manifest_without_problems;
use crate::lowering::tests::common::problem_texts;
use crate::lowering::tests::common::single_expression;
use crate::lowering::tests::common::step_running;
use crate::lowering::tests::common::steps;
use crate::lowering::tests::common::text;
use crate::lowering::tests::common::workflow_without_problems;

#[test]
fn run_and_uses_steps_lower_every_key() {
    let (_, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - name: Compile
                    id: compile
                    if: success()
                    timeout-minutes: 10
                    run: make ${{ matrix.target }}
                    continue-on-error: ${{ matrix.experimental }}
                    env:
                      CC: clang
                    working-directory: src
                    shell: bash
                    background: true
                  - uses: actions/cache@v5
                    id: cache
                    if: ${{ github.ref == 'refs/heads/main' }}
                    timeout-minutes: 2
                    with:
                      path: ~/.cache
                      key: ${{ runner.os }}
                    env:
                      X: y
                    background: false
        "#});
    let steps = steps(&workflow);
    let run_step = steps[0];
    similar_asserts::assert_eq!(actual: text(run_step.name.as_ref().unwrap()), expected: "Compile");
    similar_asserts::assert_eq!(actual: run_step.id.as_ref().unwrap().value, expected: "compile");
    assert!(matches!(
        run_step.continue_on_error,
        Some(Templated::SingleExpression(_))
    ));
    let StepExecution::RunScript(run) = &run_step.execution else {
        panic!()
    };
    similar_asserts::assert_eq!(
        actual: implicit_condition(run.condition.as_ref().unwrap()).text,
        expected: "success()"
    );
    similar_asserts::assert_eq!(actual: literal(run.timeout_minutes.as_ref().unwrap()), expected: &10.0);
    assert!(matches!(run.script, Some(Templated::Interpolated(_))));
    similar_asserts::assert_eq!(actual: text(run.working_directory.as_ref().unwrap()), expected: "src");
    similar_asserts::assert_eq!(actual: text(run.shell.as_ref().unwrap()), expected: "bash");
    assert!(run.background.as_ref().unwrap().value);
    assert!(run.environment_variables.is_some());
    let StepExecution::UsesAction(uses) = &steps[1].execution else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: uses.uses.as_ref().unwrap().text.value, expected: "actions/cache@v5");
    let inputs = literal(uses.inputs.as_ref().unwrap());
    let TemplatedMappingEntry::Named { name, value } = &inputs.entries[0] else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: (name.value.as_str(), literal(value)), expected: ("path", &LiteralActionInput::Text("~/.cache".to_owned())));
    assert!(!uses.background.as_ref().unwrap().value);
    assert!(uses.condition.is_some());
    assert!(uses.timeout_minutes.is_some());
    assert!(uses.environment_variables.is_some());
}

#[test]
fn background_steps_wait_cancel_and_parallel_groups() {
    let (_, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - wait: server
                    name: Wait
                    id: waiting
                    continue-on-error: true
                  - wait: [server, worker]
                  - wait-all:
                  - wait-all: true
                  - cancel: server
                  - parallel:
                      - run: echo a
                      - parallel:
                          - run: echo b
        "#});
    let items = &step_running(first_job(&workflow))
        .steps
        .as_ref()
        .unwrap()
        .items;
    let executions: Vec<_> = items
        .iter()
        .filter_map(|item| match item {
            StepSequenceItem::Step(step) => Some(&step.execution),
            StepSequenceItem::Parallel(_) => None,
        })
        .collect();
    let StepExecution::WaitForBackgroundSteps(wait) = executions[0] else {
        panic!()
    };
    let Some(Templated::Literal(targets)) = &wait.step_ids else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: targets.value[0].value, expected: "server");
    let StepExecution::WaitForBackgroundSteps(wait) = executions[1] else {
        panic!()
    };
    let Some(Templated::Literal(targets)) = &wait.step_ids else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: targets.value.len(), expected: 2);
    let StepExecution::WaitForAllBackgroundSteps(wait_all) = executions[2] else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: wait_all.value.as_ref().unwrap().value, expected: WaitAllValue::Null);
    let StepExecution::WaitForAllBackgroundSteps(wait_all) = executions[3] else {
        panic!()
    };
    similar_asserts::assert_eq!(
        actual: wait_all.value.as_ref().unwrap().value,
        expected: WaitAllValue::Boolean(true)
    );
    let StepExecution::CancelBackgroundStep(cancel) = executions[4] else {
        panic!()
    };
    let Some(Templated::Literal(target)) = &cancel.step_id else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: target.value, expected: "server");
    let StepSequenceItem::Parallel(parallel) = &items[5] else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: parallel.steps.len(), expected: 2);
    assert!(matches!(parallel.steps[1], StepSequenceItem::Parallel(_)));
}

#[test]
fn wait_and_cancel_keep_their_expressions_and_background_rejects_them() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - id: server
                    run: sleep 1
                    background: ${{ github.event_name == 'push' }}
                  - wait: ${{ github.run_id }}
                  - cancel: ${{ github.run_id }}
                  - cancel: step-${{ github.run_id }}
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "${{ github.event_name == 'push' }}",
            LoweringProblemKind::ExpressionNotAllowed {
                usage: ExpressionUsage::Value
            }
        )]
    );
    let workflow = lowered.value.unwrap();
    let executions: Vec<_> = step_running(first_job(&workflow))
        .steps
        .as_ref()
        .unwrap()
        .items
        .iter()
        .filter_map(|item| match item {
            StepSequenceItem::Step(step) => Some(&step.execution),
            StepSequenceItem::Parallel(_) => None,
        })
        .collect();
    let StepExecution::WaitForBackgroundSteps(wait) = executions[1] else {
        panic!()
    };
    let Some(Templated::SingleExpression(target)) = &wait.step_ids else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: fixture.slice(target.delimited_span), expected: "${{ github.run_id }}");
    let StepExecution::CancelBackgroundStep(cancel) = executions[2] else {
        panic!()
    };
    let Some(Templated::SingleExpression(target)) = &cancel.step_id else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: fixture.slice(target.delimited_span), expected: "${{ github.run_id }}");
    let StepExecution::CancelBackgroundStep(cancel) = executions[3] else {
        panic!()
    };
    let Some(Templated::Interpolated(target)) = &cancel.step_id else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: fixture.slice(target.span), expected: "step-${{ github.run_id }}");
}

/// GitHub run 49587800193 rejected a step with `wait` and `wait-all` at the `wait-all` key:
/// "Unexpected value 'wait-all'".
#[test]
fn a_step_with_wait_and_wait_all_is_ambiguous_at_the_wait_all_key() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - wait: build
                    wait-all:
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "wait-all",
            LoweringProblemKind::AmbiguousStepKind {
                keys: vec!["wait", "wait-all"],
                position: MappingPosition::UndeterminedStep,
            }
        )]
    );
}

#[test]
fn a_step_with_run_and_parallel_keeps_the_parallel_children() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo outer
                    parallel:
                      - run: echo first
                      - uses: actions/checkout@v6
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            indoc! {r#"
                run: echo outer
                        parallel:
                          - run: echo first
                          - uses: actions/checkout@v6"#},
            LoweringProblemKind::AmbiguousStepKind {
                keys: vec!["run", "parallel"],
                position: MappingPosition::UndeterminedStep,
            }
        )]
    );
    let workflow = lowered.value.unwrap();
    let StepSequenceItem::Step(step) = &step_running(first_job(&workflow))
        .steps
        .as_ref()
        .unwrap()
        .items[0]
    else {
        panic!()
    };
    let StepExecution::Ambiguous(candidates) = &step.execution else {
        panic!("{step:?}")
    };
    let [
        StepExecutionCandidate::RunScript(run),
        StepExecutionCandidate::Parallel(parallel),
    ] = candidates.as_slice()
    else {
        panic!("{candidates:?}")
    };
    similar_asserts::assert_eq!(actual: text(run.script.as_ref().unwrap()), expected: "echo outer");
    let [
        StepSequenceItem::Step(first),
        StepSequenceItem::Step(second),
    ] = parallel.steps.as_slice()
    else {
        panic!("{parallel:?}")
    };
    let StepExecution::RunScript(first) = &first.execution else {
        panic!("{first:?}")
    };
    similar_asserts::assert_eq!(actual: text(first.script.as_ref().unwrap()), expected: "echo first");
    assert!(matches!(second.execution, StepExecution::UsesAction(_)));
}

#[test]
fn step_problems() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - name: nothing to do
                  - run: echo a
                    uses: actions/checkout@v6
                    wait: x
                  - run: echo b
                    shell: ${{ env.SHELL }}
                  - wait-all: maybe
                  - parallel: {}
                  - plain text
                  - run: echo c
                    parallel: []
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
            (
                "name: nothing to do",
                LoweringProblemKind::MissingOneOfKeys {
                    keys: &["run", "uses", "wait", "wait-all", "cancel", "parallel"],
                    position: MappingPosition::UndeterminedStep,
                }
            ),
            (
                indoc! {r#"
                    run: echo a
                            uses: actions/checkout@v6
                            wait: x"#},
                LoweringProblemKind::AmbiguousStepKind {
                    keys: vec!["run", "uses", "wait"],
                    position: MappingPosition::UndeterminedStep,
                }
            ),
            (
                "${{ env.SHELL }}",
                LoweringProblemKind::ExpressionNotAllowed {
                    usage: ExpressionUsage::Value
                }
            ),
            (
                "maybe",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::Null, ExpectedShape::Boolean],
                    found: FoundShape::String,
                }
            ),
            (
                "{}",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::Sequence],
                    found: FoundShape::Mapping,
                }
            ),
            (
                "plain text",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::Mapping],
                    found: FoundShape::String,
                }
            ),
            (
                indoc! {r#"
                    run: echo c
                            parallel: []"#},
                LoweringProblemKind::AmbiguousStepKind {
                    keys: vec!["run", "parallel"],
                    position: MappingPosition::UndeterminedStep,
                }
            ),
        ]
    );
    let workflow = lowered.value.unwrap();
    let items = &step_running(first_job(&workflow))
        .steps
        .as_ref()
        .unwrap()
        .items;
    let StepSequenceItem::Step(undetermined) = &items[0] else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: undetermined.execution, expected: StepExecution::Undetermined);
    let StepSequenceItem::Step(ambiguous) = &items[1] else {
        panic!()
    };
    let StepExecution::Ambiguous(candidates) = &ambiguous.execution else {
        panic!("{ambiguous:?}")
    };
    assert!(matches!(
        candidates.as_slice(),
        [
            StepExecutionCandidate::RunScript(_),
            StepExecutionCandidate::UsesAction(_),
            StepExecutionCandidate::WaitForBackgroundSteps(_)
        ]
    ));
    let StepSequenceItem::Step(run_and_parallel) = &items[5] else {
        panic!()
    };
    let StepExecution::Ambiguous(candidates) = &run_and_parallel.execution else {
        panic!()
    };
    assert!(matches!(
        candidates.as_slice(),
        [
            StepExecutionCandidate::RunScript(_),
            StepExecutionCandidate::Parallel(_)
        ]
    ));
    let StepSequenceItem::Parallel(parallel) = &items[4] else {
        panic!()
    };
    assert!(parallel.steps.is_empty());
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: x
                steps: ${{ fromJSON('[]') }}
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "${{ fromJSON('[]') }}",
            LoweringProblemKind::ExpressionNotAllowed {
                usage: ExpressionUsage::Value
            }
        )]
    );
}

/// GitHub loaded an action with `shell: ''` and ran the step.
///
/// - [run 51735184906][empty-literal]
///
/// [empty-literal]: https://github.com/kjanat/action-ref-lab/actions/runs/51735184906
#[test]
fn a_composite_step_takes_an_empty_shell_and_a_job_step_takes_none() {
    let (_, manifest) = manifest_without_problems(indoc! {r#"
        runs:
          using: composite
          steps:
            - run: echo
              shell: ''
    "#});
    let crate::model::ActionExecution::Composite(composite) =
        &manifest.runs.as_ref().unwrap().execution
    else {
        panic!()
    };
    let StepExecution::RunScript(run) = &composite.steps.as_ref().unwrap().value[0].execution
    else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: text(run.shell.as_ref().unwrap()), expected: "");
    let fixture = Fixture::new(indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo
                shell: ''
    "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [("''", LoweringProblemKind::EmptyString)]
    );
}

#[test]
fn composite_steps_allow_shell_expressions_and_only_run_or_uses() {
    let (_, manifest) = manifest_without_problems(indoc! {r#"
            name: composite
            runs:
              using: composite
              steps:
                - run: echo hi
                  shell: ${{ inputs.shell }}
                  id: hi
                - uses: actions/checkout@v6
                  with:
                    fetch-depth: 0
        "#});
    let crate::model::ActionExecution::Composite(composite) =
        &manifest.runs.as_ref().unwrap().execution
    else {
        panic!()
    };
    let steps = &composite.steps.as_ref().unwrap().value;
    let StepExecution::RunScript(run) = &steps[0].execution else {
        panic!()
    };
    similar_asserts::assert_eq!(
        actual: single_expression(run.shell.as_ref().unwrap()).text.as_str(),
        expected: " inputs.shell "
    );
    let StepExecution::UsesAction(_) = &steps[1].execution else {
        panic!("{:?}", steps[1].execution)
    };
    let fixture = Fixture::new(indoc! {r#"
            runs:
              using: composite
              steps:
                - run: echo
                - wait: x
                - run: a
                  uses: b/c@d
                  shell: bash
        "#});
    let lowered = fixture.manifest();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
            (
                "run: echo",
                LoweringProblemKind::MissingRequiredKey {
                    key: "shell",
                    position: MappingPosition::CompositeRunScriptStep,
                }
            ),
            (
                "wait",
                LoweringProblemKind::UnknownKey {
                    key: "wait".to_owned(),
                    position: MappingPosition::UndeterminedCompositeStep,
                    valid_keys: recognised_keys(MappingPosition::UndeterminedCompositeStep),
                    valid_keys_in_the_mapping: Vec::new(),
                    unknown_keys_in_the_mapping: Arc::from(["wait".to_owned()]),
                    acceptance: GithubAcceptance::Rejected,
                }
            ),
            (
                "wait: x",
                LoweringProblemKind::MissingOneOfKeys {
                    keys: &["run", "uses"],
                    position: MappingPosition::UndeterminedCompositeStep,
                }
            ),
            (
                indoc! {r#"
                    run: a
                          uses: b/c@d
                          shell: bash"#},
                LoweringProblemKind::AmbiguousStepKind {
                    keys: vec!["run", "uses"],
                    position: MappingPosition::UndeterminedCompositeStep,
                }
            ),
        ]
    );
}
