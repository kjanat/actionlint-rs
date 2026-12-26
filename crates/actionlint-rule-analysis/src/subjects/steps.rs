use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_workflow_documents::model::RunScriptStep;
use actionlint_workflow_documents::model::Step as StepDeclaration;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::TextWithSourceMap;

use crate::rule_interface::NotACallSite;
use crate::rule_interface::Occurrence;
use crate::rule_interface::Subject;
use crate::subjects::step_context::PrecedingSteps;
use crate::subjects::step_context::StepSettings;
use crate::subjects::step_context::step_invocations;
use crate::subjects::step_context::step_scope;

pub struct Step;

pub struct RunScript;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RunScriptView<'project> {
    pub step: &'project StepDeclaration,
    pub run: &'project RunScriptStep,
    pub script: &'project TextWithSourceMap,
}

impl Subject for Step {
    type View<'project> = &'project StepDeclaration;
    type Inherited<'project> = StepSettings<'project>;
    type Preceding<'project> = PrecedingSteps<'project>;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "Step";
    const OCCURS_IN: &'static str = "each step of a job and of a composite action";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        call_graph
            .step_sites()
            .into_iter()
            .flat_map(|site| {
                step_invocations(call_graph, &site)
                    .into_iter()
                    .map(move |invocation| {
                        Occurrence::new(
                            site.step,
                            step_scope(&site),
                            invocation.settings,
                            invocation.preceding,
                            NotACallSite,
                        )
                        .with_called_through(invocation.called_through)
                    })
            })
            .collect()
    }
}

impl Subject for RunScript {
    type View<'project> = RunScriptView<'project>;
    type Inherited<'project> = StepSettings<'project>;
    type Preceding<'project> = PrecedingSteps<'project>;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "RunScript";
    const OCCURS_IN: &'static str =
        "the script of each run: step of a job and of a composite action";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        let mut occurrences = Vec::new();
        for site in call_graph.step_sites() {
            let StepExecution::RunScript(run) = &site.step.execution else {
                continue;
            };
            let Some(script) = run.script_text.as_ref() else {
                continue;
            };
            for invocation in step_invocations(call_graph, &site) {
                occurrences.push(
                    Occurrence::new(
                        RunScriptView {
                            step: site.step,
                            run,
                            script,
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
