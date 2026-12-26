use actionlint_project_model::EffectiveShell;
use actionlint_project_model::ProjectCallGraph;
use actionlint_project_model::SettingOrigin;
use actionlint_project_model::StepSequenceInvocation;
use actionlint_project_model::StepSite;
use actionlint_project_model::step_shells::ShellProgramLookup;
use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_workflow_documents::model::Defaults;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model_queries::RunnerKnowledge;
use actionlint_workflow_documents::model_queries::StaticCondition;
use actionlint_workflow_documents::model_queries::UndeterminedRunnerPlatform;
use actionlint_workflow_documents::model_queries::static_condition;

use crate::rule_interface::NotACallSite;
use crate::rule_interface::NothingPrecedes;
use crate::rule_interface::Occurrence;
use crate::rule_interface::Scope;
use crate::rule_interface::ScopeOwner;
use crate::rule_interface::Subject;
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
        let step_sites = call_graph.step_sites();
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
                        program_lookup: program_lookup_of_a_default_shell(
                            call_graph,
                            step_sites
                                .iter()
                                .filter(|site| site.document.id() == document.id()),
                            SettingOrigin::WorkflowDefaults,
                        ),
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
                let program_lookup = program_lookup_of_a_default_shell(
                    call_graph,
                    step_sites.iter().filter(|site| match site.owner {
                        StepSequenceOwner::Job { job: owner, .. } => std::ptr::eq(owner, job),
                        StepSequenceOwner::CompositeAction { .. } => false,
                    }),
                    SettingOrigin::JobDefaults,
                );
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
                        ShellSelectionSettings {
                            runner: invocation.runner,
                            program_lookup,
                        },
                        NothingPrecedes,
                        NotACallSite,
                    ));
                }
            }
        }
        for site in step_sites {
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

/// The runner looks the program of a default shell up for each step that runs under it. One
/// step on a runner that looks the name up as written decides for the default shell.
fn program_lookup_of_a_default_shell<'sites, 'project: 'sites>(
    call_graph: &ProjectCallGraph<'project>,
    steps: impl Iterator<Item = &'sites StepSite<'project>>,
    origin: SettingOrigin,
) -> ShellProgramLookup {
    let looked_up_as_written = steps
        .filter(|site| runs_a_script_under_the_default_shell(site, origin))
        .flat_map(|site| call_graph.step_sequence_invocations(site.document, site.owner))
        .any(|invocation| invocation.shell_program_lookup() == ShellProgramLookup::AsWritten);
    if looked_up_as_written {
        ShellProgramLookup::AsWritten
    } else {
        ShellProgramLookup::IgnoringCaseOrUnmeasured
    }
}

fn runs_a_script_under_the_default_shell(site: &StepSite<'_>, default: SettingOrigin) -> bool {
    let StepSequenceOwner::Job { job, .. } = site.owner else {
        return false;
    };
    let StepExecution::RunScript(run) = &site.step.execution else {
        return false;
    };
    let runs_under_the_default = matches!(
        site.effective_shell(),
        EffectiveShell::Selected { origin, .. } if origin == default
    );
    runs_under_the_default
        && [&job.condition, &run.condition]
            .into_iter()
            .all(|condition| static_condition(condition.as_ref()) != StaticCondition::ConstantFalse)
}

fn default_shell(defaults: Option<&Defaults>) -> Option<&Templated<String>> {
    match defaults?.run.as_ref()? {
        Templated::Literal(run) => run.value.shell.as_ref(),
        Templated::SingleExpression(_) | Templated::Interpolated(_) => None,
    }
}
