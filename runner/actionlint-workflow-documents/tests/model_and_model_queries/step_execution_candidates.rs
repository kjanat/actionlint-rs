use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_workflow_documents::model::CancelBackgroundStep;
use actionlint_workflow_documents::model::ParallelSteps;
use actionlint_workflow_documents::model::RunScriptStep;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::StepExecutionCandidate;
use actionlint_workflow_documents::model::UsesActionStep;
use actionlint_workflow_documents::model::WaitForAllBackgroundSteps;
use actionlint_workflow_documents::model::WaitForBackgroundSteps;

fn run_script_step() -> RunScriptStep {
    RunScriptStep {
        condition: None,
        timeout_minutes: None,
        environment_variables: None,
        script: None,
        script_text: None,
        working_directory: None,
        shell: None,
        background: None,
    }
}

fn uses_action_step() -> UsesActionStep {
    UsesActionStep {
        condition: None,
        timeout_minutes: None,
        environment_variables: None,
        uses: None,
        inputs: None,
        background: None,
    }
}

#[test]
fn every_step_kind_candidate_becomes_the_matching_step_execution() {
    let wait = WaitForBackgroundSteps { step_ids: None };
    let wait_all = WaitForAllBackgroundSteps { value: None };
    let cancel = CancelBackgroundStep { step_id: None };
    similar_asserts::assert_eq!(
        actual: StepExecutionCandidate::RunScript(run_script_step()).into_step_execution(),
        expected: Ok(StepExecution::RunScript(run_script_step()))
    );
    similar_asserts::assert_eq!(
        actual: StepExecutionCandidate::UsesAction(uses_action_step()).into_step_execution(),
        expected: Ok(StepExecution::UsesAction(uses_action_step()))
    );
    similar_asserts::assert_eq!(
        actual: StepExecutionCandidate::WaitForBackgroundSteps(wait.clone()).into_step_execution(),
        expected: Ok(StepExecution::WaitForBackgroundSteps(wait))
    );
    similar_asserts::assert_eq!(
        actual: StepExecutionCandidate::WaitForAllBackgroundSteps(wait_all.clone()).into_step_execution(),
        expected: Ok(StepExecution::WaitForAllBackgroundSteps(wait_all))
    );
    similar_asserts::assert_eq!(
        actual: StepExecutionCandidate::CancelBackgroundStep(cancel.clone()).into_step_execution(),
        expected: Ok(StepExecution::CancelBackgroundStep(cancel))
    );
}

#[test]
fn a_parallel_candidate_is_returned_as_parallel_steps() {
    let parallel = ParallelSteps {
        span: Span::new(ByteOffset::new(3), ByteOffset::new(9)).unwrap(),
        steps: Vec::new(),
    };
    similar_asserts::assert_eq!(
        actual: StepExecutionCandidate::Parallel(parallel.clone()).into_step_execution(),
        expected: Err(parallel)
    );
}
