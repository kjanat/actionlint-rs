use actionlint_project_model::Action;
use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::StepInputs;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::UsesActionStep;
use actionlint_workflow_documents::model::UsesSpecification;

use crate::rule_interface::Occurrence;
use crate::rule_interface::Resolution;
use crate::rule_interface::Subject;
use crate::subjects::call_sites::action_callee;
use crate::subjects::step_context::PrecedingSteps;
use crate::subjects::step_context::StepSettings;
use crate::subjects::step_context::step_invocations;
use crate::subjects::step_context::step_scope;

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

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        let mut occurrences = Vec::new();
        for site in call_graph.step_sites() {
            let StepExecution::UsesAction(uses_step) = &site.step.execution else {
                continue;
            };
            let Some(uses) = uses_step.uses.as_ref() else {
                continue;
            };
            let callee = action_callee(call_graph.project(), site.document, uses);
            for invocation in step_invocations(call_graph, &site) {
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
