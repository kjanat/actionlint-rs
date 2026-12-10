use actionlint_project_model::Action;
use actionlint_semantic_facts::SemanticFacts;
use actionlint_workflow_model::{
    Step, StepExecution, StepInputs, Templated, UsesActionStep, UsesSpecification,
};

use crate::context::Resolution;
use crate::subject::{Occurrence, Subject};
use crate::subjects::call_sites::action_callee;
use crate::subjects::step_context::{PrecedingSteps, StepSettings, step_invocations, step_scope};

pub struct UsesStep;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UsesStepView<'project> {
    pub step: &'project Step,
    pub uses_step: &'project UsesActionStep,
    pub uses: &'project UsesSpecification,
    pub inputs: Option<&'project Templated<StepInputs>>,
}

impl Subject for UsesStep {
    type View<'project> = UsesStepView<'project>;
    type Inherited<'project> = StepSettings<'project>;
    type Preceding<'project> = PrecedingSteps<'project>;
    type Callee<'project> = Resolution<'project, Action>;

    const NAME: &'static str = "UsesStep";
    const OCCURS_IN: &'static str = "each uses: step of a job and of a composite action";

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>> {
        let mut occurrences = Vec::new();
        for site in facts.step_sites() {
            let StepExecution::UsesAction(uses_step) = &site.step.execution else {
                continue;
            };
            let Some(uses) = uses_step.uses.as_ref() else {
                continue;
            };
            let callee = action_callee(facts.project(), site.document, uses);
            for invocation in step_invocations(facts, &site) {
                occurrences.push(
                    Occurrence::new(
                        UsesStepView {
                            step: site.step,
                            uses_step,
                            uses,
                            inputs: uses_step.inputs.as_ref(),
                        },
                        step_scope(&site),
                        invocation.settings,
                        invocation.preceding,
                        callee,
                    )
                    .with_called_through(invocation.called_through),
                );
            }
        }
        occurrences
    }
}
