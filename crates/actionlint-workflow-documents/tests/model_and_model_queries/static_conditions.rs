use actionlint_github_actions_expressions::runner_values::RunnerExpressionValue;
use actionlint_workflow_documents::model::ActionExecution;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::StepSequenceItem;
use actionlint_workflow_documents::model_queries::StaticCondition;
use actionlint_workflow_documents::model_queries::calls_a_status_function_that_can_be_true_after_a_skipped_need;
use actionlint_workflow_documents::model_queries::static_condition;
use actionlint_workflow_documents::model_queries::static_condition_with_known_references;

use crate::lowered_action_manifest;
use crate::lowered_workflow;

fn static_condition_of_step(step: &Step) -> StaticCondition {
    match &step.execution {
        StepExecution::RunScript(run) => static_condition(run.condition.as_ref()),
        StepExecution::UsesAction(_)
        | StepExecution::WaitForBackgroundSteps(_)
        | StepExecution::WaitForAllBackgroundSteps(_)
        | StepExecution::CancelBackgroundStep(_)
        | StepExecution::Ambiguous(_)
        | StepExecution::Undetermined => panic!("{:?}", step.execution),
    }
}

fn condition_entry(condition: Option<&str>) -> String {
    condition.map_or_else(String::new, |condition| format!("if: {condition}"))
}

fn static_condition_of_a_workflow_step(condition: Option<&str>) -> StaticCondition {
    let workflow = lowered_workflow(
        &include_str!("fixtures/workflow-step-under-a-condition-workflow.yml")
            .replace("if: CONDITION", &condition_entry(condition)),
    );
    let JobKind::StepRunning(job) = &workflow.jobs.as_ref().unwrap().jobs[0].kind else {
        panic!("{:?}", workflow.jobs)
    };
    let StepSequenceItem::Step(step) = &job.steps.as_ref().unwrap().items[0] else {
        panic!("{:?}", job.steps)
    };
    static_condition_of_step(step)
}

fn static_condition_of_a_composite_step(condition: Option<&str>) -> StaticCondition {
    let manifest = lowered_action_manifest(
        &include_str!("fixtures/composite-step-under-a-condition-action.yml")
            .replace("if: CONDITION", &condition_entry(condition)),
    );
    let ActionExecution::Composite(composite) = &manifest.runs.as_ref().unwrap().execution else {
        panic!("{:?}", manifest.runs)
    };
    static_condition_of_step(&composite.steps.as_ref().unwrap().value[0])
}

fn static_condition_of_a_job(condition: Option<&str>) -> StaticCondition {
    let workflow = lowered_workflow(
        &include_str!("fixtures/job-under-a-condition-workflow.yml")
            .replace("if: CONDITION", &condition_entry(condition)),
    );
    static_condition(workflow.jobs.as_ref().unwrap().jobs[0].condition.as_ref())
}

/// `success()` and an absent condition gave the same conclusion in ten settings, among them a
/// workflow step after a failed step in run 51732406228, a job after a failed need in run
/// 51732406065 and a composite step after a failed one in run 51735184820. `always()` ran after a
/// failure on a step in run 51732406406, on a composite step in run 51735184820 and on a job in
/// run 51735185269.
#[test]
fn a_constant_an_absent_condition_and_a_status_call_that_equals_it_are_known_before_a_run() {
    similar_asserts::assert_eq!(
        actual: [
            static_condition_of_a_workflow_step(None),
            static_condition_of_a_job(None),
            static_condition_of_a_composite_step(None),
        ],
        expected: [StaticCondition::Absent; 3]
    );
    for (condition, expected) in [
        ("''", StaticCondition::Absent),
        ("true", StaticCondition::ConstantTrue),
        ("${{ (false) }}", StaticCondition::ConstantFalse),
        ("0", StaticCondition::ConstantFalse),
        ("${{ 0 }}", StaticCondition::ConstantFalse),
        ("${{ 1 }}", StaticCondition::ConstantTrue),
        ("${{ null }}", StaticCondition::ConstantFalse),
        ("format('{0}', 'yes')", StaticCondition::ConstantTrue),
        ("github.ref", StaticCondition::DependsOnRuntime),
        ("success()", StaticCondition::ConstantTrue),
        ("${{ (SUCCESS()) }}", StaticCondition::ConstantTrue),
        ("always()", StaticCondition::ConstantTrue),
        ("${{ (Always()) }}", StaticCondition::ConstantTrue),
        ("failure()", StaticCondition::DependsOnRuntime),
        ("cancelled()", StaticCondition::DependsOnRuntime),
        ("success() && github.ref", StaticCondition::DependsOnRuntime),
        (
            "${{ fromJSON('[false]')[0] }}",
            StaticCondition::ConstantFalse,
        ),
        (
            "${{ fromJSON('[false]')['0'] }}",
            StaticCondition::ConstantFalse,
        ),
        (
            "${{ fromJSON('[false]')[0.5] }}",
            StaticCondition::ConstantFalse,
        ),
        ("true || (", StaticCondition::DependsOnRuntime),
        ("${{ false && ( }}", StaticCondition::DependsOnRuntime),
    ] {
        similar_asserts::assert_eq!(
            actual: [
                static_condition_of_a_workflow_step(Some(condition)),
                static_condition_of_a_job(Some(condition)),
                static_condition_of_a_composite_step(Some(condition)),
            ],
            expected: [expected; 3],
            "{condition}"
        );
    }
}

/// - `''`: runs 51732406270, 51732406325 and the 2026-12-16 probe ran the job and the steps.
/// - `' '`: run 51735184886 ran the step.
/// - `'false'`: runs 51732406224 and 51732406146 skipped the job and the composite step.
/// - `'0'` and `'null'`: runs 51732406119 and 51735184994 skipped the step.
/// - `'text'`: runs 51732396033 and 51735183167 stopped at load.
/// - `'success()'` and `'always()'`: the 2026-12-16 probes ran the steps.
#[test]
fn a_condition_in_one_string_literal_has_the_truth_of_its_text() {
    for (condition, expected) in [
        ("${{ '' }}", StaticCondition::Absent),
        ("${{ ' ' }}", StaticCondition::Absent),
        ("${{ 'false' }}", StaticCondition::ConstantFalse),
        ("${{ '0' }}", StaticCondition::ConstantFalse),
        ("${{ 'null' }}", StaticCondition::ConstantFalse),
        ("${{ 'true' }}", StaticCondition::ConstantTrue),
        ("${{ 'success()' }}", StaticCondition::ConstantTrue),
        ("${{ 'always()' }}", StaticCondition::ConstantTrue),
        ("${{ 'text' }}", StaticCondition::DependsOnRuntime),
        ("${{ 'github.ref' }}", StaticCondition::DependsOnRuntime),
        ("${{ 'a b' }}", StaticCondition::DependsOnRuntime),
    ] {
        similar_asserts::assert_eq!(
            actual: [
                static_condition_of_a_workflow_step(Some(condition)),
                static_condition_of_a_job(Some(condition)),
                static_condition_of_a_composite_step(Some(condition)),
            ],
            expected: [expected; 3],
            "{condition}"
        );
    }
}

/// - `x ${{ false }}`: runs 51732406286, 51732406278 and 51732406232 ran the step, the job and the
///   composite step.
/// - `x ${{ always() }}`: run 51735184941 ran the step after a failed step.
/// - `"${{ false }} ${{ false }}"`: run 51735185095 ran the step.
#[test]
fn text_around_an_expression_makes_the_condition_true_unless_a_status_call_can_change_it() {
    for (condition, expected) in [
        ("x ${{ false }}", StaticCondition::ConstantTrue),
        ("${{ github.ref }} and more", StaticCondition::ConstantTrue),
        ("x ${{ always() }}", StaticCondition::ConstantTrue),
        (
            r#""${{ false }} ${{ false }}""#,
            StaticCondition::ConstantTrue,
        ),
        ("x ${{ success() }}", StaticCondition::DependsOnRuntime),
        ("x ${{ !failure() }}", StaticCondition::DependsOnRuntime),
        (
            "x ${{ always() && cancelled() }}",
            StaticCondition::DependsOnRuntime,
        ),
        ("x ${{ ( }}", StaticCondition::DependsOnRuntime),
        (
            "${{ false }}${{ false }}",
            StaticCondition::DependsOnRuntime,
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: [
                static_condition_of_a_workflow_step(Some(condition)),
                static_condition_of_a_job(Some(condition)),
                static_condition_of_a_composite_step(Some(condition)),
            ],
            expected: [expected; 3],
            "{condition}"
        );
    }
}

/// Runs 51732406199, 51735185057 and 51735184960 skipped the workflow step and the job. Run
/// 51735185473 ran the step under `"${{ true }} "`, and run 51735185167 ran the composite step
/// under `"${{ false }} "`.
#[test]
fn whitespace_at_the_ends_of_a_condition_counts_as_text_only_in_a_composite_step() {
    for (condition, in_a_workflow, in_a_composite_step) in [
        (
            r#""${{ false }} ""#,
            StaticCondition::ConstantFalse,
            StaticCondition::ConstantTrue,
        ),
        (
            r#"" ${{ false }}""#,
            StaticCondition::ConstantFalse,
            StaticCondition::ConstantTrue,
        ),
        (
            r#""${{ true }} ""#,
            StaticCondition::ConstantTrue,
            StaticCondition::ConstantTrue,
        ),
        (
            r#""${{ github.ref }} ""#,
            StaticCondition::DependsOnRuntime,
            StaticCondition::ConstantTrue,
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: [
                static_condition_of_a_workflow_step(Some(condition)),
                static_condition_of_a_job(Some(condition)),
                static_condition_of_a_composite_step(Some(condition)),
            ],
            expected: [in_a_workflow, in_a_workflow, in_a_composite_step],
            "{condition}"
        );
    }
}

/// `&&` gives its first false operand, as `And.cs` of the runner shows, so an operand that is known
/// to be false decides whatever the others yield.
#[test]
fn a_known_value_decides_a_condition_that_reads_it_and_a_false_operand_decides_a_conjunction() {
    let known_value = |path: &[&str]| match path {
        ["inputs", "mode"] => Some(RunnerExpressionValue::String("quick".to_owned())),
        [..] => None,
    };
    for (condition, expected) in [
        ("inputs.mode == 'quick'", StaticCondition::ConstantTrue),
        (
            "${{ inputs.mode == 'full' }}",
            StaticCondition::ConstantFalse,
        ),
        ("github.ref == 'x'", StaticCondition::DependsOnRuntime),
        (
            "github.ref == 'x' && inputs.mode == 'full'",
            StaticCondition::ConstantFalse,
        ),
        (
            "always() && (github.ref && inputs.mode == 'full')",
            StaticCondition::ConstantFalse,
        ),
        (
            "(github.ref && false) || inputs.mode == 'full'",
            StaticCondition::ConstantFalse,
        ),
        (
            "github.ref == 'x' || inputs.mode == 'full'",
            StaticCondition::DependsOnRuntime,
        ),
        (
            "github.ref == 'x' && inputs.mode == 'quick'",
            StaticCondition::DependsOnRuntime,
        ),
        ("a ${{ inputs.mode }}", StaticCondition::ConstantTrue),
        ("inputs.mode == (", StaticCondition::DependsOnRuntime),
        ("''", StaticCondition::Absent),
    ] {
        let workflow = lowered_workflow(
            &include_str!("fixtures/job-under-a-condition-workflow.yml")
                .replace("if: CONDITION", &condition_entry(Some(condition))),
        );
        similar_asserts::assert_eq!(
            actual: static_condition_with_known_references(
                workflow.jobs.as_ref().unwrap().jobs[0].condition.as_ref(),
                &known_value,
            ),
            expected: expected,
            "{condition}"
        );
    }
}

#[test]
fn a_condition_that_can_be_true_without_success_can_run_a_job_after_a_skipped_need() {
    for (condition, expected) in [
        ("always()", true),
        ("${{ !Cancelled() }}", true),
        ("github.ref && failure()", true),
        ("run ${{ always() }}", true),
        ("${{ !success() }}", true),
        ("success() || github.ref_type == 'tag'", true),
        ("github.ref && (success() == false)", true),
        ("success()", false),
        ("(success()) && github.ref_type != 'tag'", false),
        ("success() && !success()", false),
        ("needs.build.result == 'skipped'", false),
        ("run ${{ github.ref }}", false),
        ("''", false),
    ] {
        let workflow = lowered_workflow(
            &include_str!("fixtures/job-under-a-condition-workflow.yml")
                .replace("if: CONDITION", &condition_entry(Some(condition))),
        );
        let job = &workflow.jobs.as_ref().unwrap().jobs[0];
        similar_asserts::assert_eq!(
            actual: calls_a_status_function_that_can_be_true_after_a_skipped_need(
                job.condition.as_ref().unwrap(),
            ),
            expected: expected,
            "{condition}"
        );
    }
}
