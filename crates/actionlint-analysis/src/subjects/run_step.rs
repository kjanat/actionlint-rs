use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_workflow_documents::model::RunScriptStep;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepExecution;

use crate::rule_interface::NotACallSite;
use crate::rule_interface::Occurrence;
use crate::rule_interface::Subject;
use crate::subjects::step_context::PrecedingSteps;
use crate::subjects::step_context::StepSettings;
use crate::subjects::step_context::step_invocations;
use crate::subjects::step_context::step_scope;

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

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        let mut occurrences = Vec::new();
        for site in call_graph.step_sites() {
            let StepExecution::RunScript(run) = &site.step.execution else {
                continue;
            };
            for invocation in step_invocations(call_graph, &site) {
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
