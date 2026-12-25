use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_workflow_documents::model::{Defaults, JobKind, Step, StepExecution, Templated};
use actionlint_workflow_documents::model_queries::{
    RunnerKnowledge, UndeterminedRunnerPlatform, runner_knowledge_of_job,
};

use crate::rule_interface::{NotACallSite, NothingPrecedes, Occurrence, Subject};
use crate::rule_interface::{Scope, ScopeOwner};
use crate::subjects::step_context::step_scope;

pub struct ShellSelection;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShellSelectionSite<'project> {
    RunStep { step: &'project Step },
    JobDefaults,
    WorkflowDefaults,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShellSelectionView<'project> {
    pub selection: &'project Templated<String>,
    pub site: ShellSelectionSite<'project>,
}

impl Subject for ShellSelection {
    type View<'project> = ShellSelectionView<'project>;
    type Inherited<'project> = RunnerKnowledge;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "ShellSelection";
    const OCCURS_IN: &'static str =
        "shell: of each run: step, and defaults.run.shell of a workflow and of a job";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        let mut occurrences = Vec::new();
        for document in call_graph.project().documents() {
            let Some(workflow) = document.workflow() else {
                continue;
            };
            if let Some(selection) = default_shell(workflow.defaults.as_ref()) {
                occurrences.push(Occurrence::new(
                    ShellSelectionView {
                        selection,
                        site: ShellSelectionSite::WorkflowDefaults,
                    },
                    Scope {
                        document,
                        owner: ScopeOwner::Workflow { workflow },
                        alias_uses: &workflow.alias_uses,
                    },
                    RunnerKnowledge::undetermined(
                        UndeterminedRunnerPlatform::WorkflowDefaultsForEveryJob,
                    ),
                    NothingPrecedes,
                    NotACallSite,
                ));
            }
            for job in workflow.jobs.iter().flat_map(|jobs| &jobs.jobs) {
                let JobKind::StepRunning(step_running) = &job.kind else {
                    continue;
                };
                if let Some(selection) = default_shell(step_running.defaults.as_ref()) {
                    occurrences.push(Occurrence::new(
                        ShellSelectionView {
                            selection,
                            site: ShellSelectionSite::JobDefaults,
                        },
                        Scope {
                            document,
                            owner: ScopeOwner::Job { workflow, job },
                            alias_uses: &job.alias_uses,
                        },
                        runner_knowledge_of_job(job),
                        NothingPrecedes,
                        NotACallSite,
                    ));
                }
            }
        }
        for site in call_graph.step_sites() {
            let StepExecution::RunScript(run) = &site.step.execution else {
                continue;
            };
            let Some(selection) = &run.shell else {
                continue;
            };
            for invocation in call_graph.step_sequence_invocations(site.document, site.owner) {
                occurrences.push(
                    Occurrence::new(
                        ShellSelectionView {
                            selection,
                            site: ShellSelectionSite::RunStep { step: site.step },
                        },
                        step_scope(&site),
                        invocation.runner,
                        NothingPrecedes,
                        NotACallSite,
                    )
                    .with_called_through(invocation.called_through),
                );
            }
        }
        occurrences.sort_by_key(|occurrence: &Occurrence<'project, Self>| {
            (
                occurrence.scope.document.id(),
                occurrence.view.selection.span(),
            )
        });
        occurrences
    }
}

fn default_shell(defaults: Option<&Defaults>) -> Option<&Templated<String>> {
    match defaults?.run.as_ref()? {
        Templated::Literal(run) => run.value.shell.as_ref(),
        Templated::SingleExpression(_) | Templated::Interpolated(_) => None,
    }
}
