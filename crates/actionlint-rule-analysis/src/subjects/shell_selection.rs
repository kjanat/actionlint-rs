use actionlint_project_model::StepSequenceInvocation;
use actionlint_project_model::step_shells::ShellProgramLookup;
use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_workflow_documents::model::{
    Defaults, JobKind, Step, StepExecution, StepSequenceOwner, Templated,
};
use actionlint_workflow_documents::model_queries::{RunnerKnowledge, UndeterminedRunnerPlatform};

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

/// The runner that finds and runs the program of a shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShellSelectionSettings {
    pub runner: RunnerKnowledge,
    pub program_lookup: ShellProgramLookup,
}

impl ShellSelectionSettings {
    fn of(invocation: &StepSequenceInvocation<'_>) -> Self {
        Self {
            runner: invocation.runner,
            program_lookup: invocation.shell_program_lookup(),
        }
    }
}

impl Subject for ShellSelection {
    type View<'project> = ShellSelectionView<'project>;
    type Inherited<'project> = ShellSelectionSettings;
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
                    ShellSelectionSettings {
                        runner: RunnerKnowledge::undetermined(
                            UndeterminedRunnerPlatform::WorkflowDefaultsForEveryJob,
                        ),
                        program_lookup: ShellProgramLookup::IgnoringCaseOrUnmeasured,
                    },
                    NothingPrecedes,
                    NotACallSite,
                ));
            }
            for job in workflow.jobs.iter().flat_map(|jobs| &jobs.jobs) {
                let JobKind::StepRunning(step_running) = &job.kind else {
                    continue;
                };
                let Some(selection) = default_shell(step_running.defaults.as_ref()) else {
                    continue;
                };
                let steps = StepSequenceOwner::Job { workflow, job };
                for invocation in call_graph.step_sequence_invocations(document, steps) {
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
                        ShellSelectionSettings::of(&invocation),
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
                        ShellSelectionSettings::of(&invocation),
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
