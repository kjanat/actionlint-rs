use actionlint_semantic_facts::{RunnerKnowledge, SemanticFacts, runner_knowledge_of_job};
use actionlint_workflow_model::{Defaults, JobKind, Step, StepExecution, Templated};

use crate::context::{Scope, ScopeOwner};
use crate::subject::{NotACallSite, NothingPrecedes, Occurrence, Subject};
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

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>> {
        let mut occurrences = Vec::new();
        for document in facts.project().documents() {
            let Some(workflow) = document.workflow() else {
                continue;
            };
            if let Some(selection) = default_shell(workflow.defaults.as_ref()) {
                occurrences.push(Occurrence {
                    view: ShellSelectionView {
                        selection,
                        site: ShellSelectionSite::WorkflowDefaults,
                    },
                    scope: Scope {
                        document,
                        owner: ScopeOwner::Workflow { workflow },
                        alias_uses: &workflow.alias_uses,
                    },
                    inherited: RunnerKnowledge::UNDETERMINED,
                    preceding: NothingPrecedes,
                    callee: NotACallSite,
                    called_through: Vec::new(),
                });
            }
            for job in workflow.jobs.iter().flat_map(|jobs| &jobs.jobs) {
                let JobKind::StepRunning(step_running) = &job.kind else {
                    continue;
                };
                if let Some(selection) = default_shell(step_running.defaults.as_ref()) {
                    occurrences.push(Occurrence {
                        view: ShellSelectionView {
                            selection,
                            site: ShellSelectionSite::JobDefaults,
                        },
                        scope: Scope {
                            document,
                            owner: ScopeOwner::Job { workflow, job },
                            alias_uses: &job.alias_uses,
                        },
                        inherited: runner_knowledge_of_job(job),
                        preceding: NothingPrecedes,
                        callee: NotACallSite,
                        called_through: Vec::new(),
                    });
                }
            }
        }
        for site in facts.step_sites() {
            let StepExecution::RunScript(run) = &site.step.execution else {
                continue;
            };
            let Some(selection) = &run.shell else {
                continue;
            };
            for invocation in facts.step_sequence_invocations(site.document, site.owner) {
                occurrences.push(Occurrence {
                    view: ShellSelectionView {
                        selection,
                        site: ShellSelectionSite::RunStep { step: site.step },
                    },
                    scope: step_scope(&site),
                    inherited: invocation.runner,
                    preceding: NothingPrecedes,
                    callee: NotACallSite,
                    called_through: invocation.called_through,
                });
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
