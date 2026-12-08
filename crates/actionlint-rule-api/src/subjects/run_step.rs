use actionlint_semantic_facts::SemanticFacts;
use actionlint_workflow_model::{RunScriptStep, Step, StepExecution};

use crate::subject::{NotACallSite, Occurrence, Subject};
use crate::subjects::step_context::{
    PrecedingSteps, StepSettings, preceding_steps, step_scope, step_settings,
};

pub struct RunStep;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RunStepView<'project> {
    pub step: &'project Step,
    pub run: &'project RunScriptStep,
}

impl Subject for RunStep {
    type View<'project> = RunStepView<'project>;
    type Inherited<'project> = StepSettings<'project>;
    type Preceding<'project> = PrecedingSteps<'project>;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "RunStep";
    const OCCURS_IN: &'static str = "each run: step of a job and of a composite action";

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>> {
        facts
            .step_sites()
            .into_iter()
            .filter_map(|site| {
                let StepExecution::RunScript(run) = &site.step.execution else {
                    return None;
                };
                Some(Occurrence {
                    view: RunStepView {
                        step: site.step,
                        run,
                    },
                    scope: step_scope(&site),
                    inherited: step_settings(facts, &site),
                    preceding: preceding_steps(facts, &site),
                    callee: NotACallSite,
                })
            })
            .collect()
    }
}
