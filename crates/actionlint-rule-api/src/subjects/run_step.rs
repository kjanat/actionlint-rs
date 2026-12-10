use actionlint_semantic_facts::SemanticFacts;
use actionlint_workflow_model::{RunScriptStep, Step, StepExecution};

use crate::subject::{NotACallSite, Occurrence, Subject};
use crate::subjects::step_context::{PrecedingSteps, StepSettings, step_invocations, step_scope};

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
        let mut occurrences = Vec::new();
        for site in facts.step_sites() {
            let StepExecution::RunScript(run) = &site.step.execution else {
                continue;
            };
            for invocation in step_invocations(facts, &site) {
                occurrences.push(
                    Occurrence::new(
                        RunStepView {
                            step: site.step,
                            run,
                        },
                        step_scope(&site),
                        invocation.settings,
                        invocation.preceding,
                        NotACallSite,
                    )
                    .with_called_through(invocation.called_through),
                );
            }
        }
        occurrences
    }
}
