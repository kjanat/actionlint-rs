use actionlint_project_model::Action;
use actionlint_semantic_facts::SemanticFacts;
use actionlint_workflow_model::{
    Step, StepExecution, StepInputs, Templated, UsesActionStep, UsesSpecification,
};

use crate::context::Resolution;
use crate::subject::{Occurrence, Subject};
use crate::subjects::call_sites::action_callee;
use crate::subjects::step_context::{
    PrecedingSteps, StepSettings, preceding_steps, step_scope, step_settings,
};

pub struct StepWith;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepWithView<'project> {
    pub step: &'project Step,
    pub uses_step: &'project UsesActionStep,
    pub uses: &'project UsesSpecification,
    pub inputs: &'project Templated<StepInputs>,
}

impl Subject for StepWith {
    type View<'project> = StepWithView<'project>;
    type Inherited<'project> = StepSettings<'project>;
    type Preceding<'project> = PrecedingSteps<'project>;
    type Callee<'project> = Resolution<'project, Action>;

    const NAME: &'static str = "StepWith";
    const OCCURS_IN: &'static str = "with: of each uses: step of a job and of a composite action";

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>> {
        let project = facts.project();
        facts
            .step_sites()
            .into_iter()
            .filter_map(|site| {
                let StepExecution::UsesAction(uses_step) = &site.step.execution else {
                    return None;
                };
                let inputs = uses_step.inputs.as_ref()?;
                let uses = uses_step.uses.as_ref()?;
                let callee = action_callee(project, site.document, uses);
                Some(Occurrence {
                    view: StepWithView {
                        step: site.step,
                        uses_step,
                        uses,
                        inputs,
                    },
                    scope: step_scope(&site),
                    inherited: step_settings(facts, &site),
                    preceding: preceding_steps(facts, &site),
                    callee,
                })
            })
            .collect()
    }
}
