use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_model::{
    CancelBackgroundStep, ParallelSteps, RunScriptStep, StepExecution, StepExecutionCandidate,
    UsesActionStep, WaitForAllBackgroundSteps, WaitForBackgroundSteps,
};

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
    let wait = WaitForBackgroundSteps {
        step_ids: Vec::new(),
    };
    let wait_all = WaitForAllBackgroundSteps { value: None };
    let cancel = CancelBackgroundStep { step_id: None };
    assert_eq!(
        StepExecutionCandidate::RunScript(run_script_step()).into_step_execution(),
        Ok(StepExecution::RunScript(run_script_step()))
    );
    assert_eq!(
        StepExecutionCandidate::UsesAction(uses_action_step()).into_step_execution(),
        Ok(StepExecution::UsesAction(uses_action_step()))
    );
    assert_eq!(
        StepExecutionCandidate::WaitForBackgroundSteps(wait.clone()).into_step_execution(),
        Ok(StepExecution::WaitForBackgroundSteps(wait))
    );
    assert_eq!(
        StepExecutionCandidate::WaitForAllBackgroundSteps(wait_all.clone()).into_step_execution(),
        Ok(StepExecution::WaitForAllBackgroundSteps(wait_all))
    );
    assert_eq!(
        StepExecutionCandidate::CancelBackgroundStep(cancel.clone()).into_step_execution(),
        Ok(StepExecution::CancelBackgroundStep(cancel))
    );
}

#[test]
fn a_parallel_candidate_is_returned_as_parallel_steps() {
    let parallel = ParallelSteps {
        span: Span::new(ByteOffset::new(3), ByteOffset::new(9)).unwrap(),
        steps: Vec::new(),
    };
    assert_eq!(
        StepExecutionCandidate::Parallel(parallel.clone()).into_step_execution(),
        Err(parallel)
    );
}
