use actionlint_project_model::EffectiveShell;
use actionlint_project_model::EffectiveWorkingDirectory;
use actionlint_project_model::InheritedEnvironment;
use actionlint_project_model::ProjectCallGraph;
use actionlint_project_model::StepPosition;
use actionlint_project_model::StepSequenceInvocation;
use actionlint_project_model::StepSite;
use actionlint_project_model::UsesLocation;
use actionlint_project_model::WorkspaceCheckout;
use actionlint_project_model::step_shells::PossibleStepShell;

use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model_queries::RunnerKnowledge;
use actionlint_workflow_documents::model_queries::RunnerOperatingSystem;

use crate::rule_interface::Scope;
use crate::rule_interface::ScopeOwner;
use crate::subjects::cache_modes::StepCacheMode;
use crate::subjects::cache_modes::job_cache_mode;

#[derive(Debug, Clone, PartialEq)]
pub struct StepSettings<'project> {
    pub runner: RunnerKnowledge,
    pub operating_system: RunnerOperatingSystem,
    pub shell: EffectiveShell<'project>,
    pub possible_shells: Vec<PossibleStepShell>,
    pub working_directory: EffectiveWorkingDirectory<'project>,
    pub environment: InheritedEnvironment<'project>,
    pub cache_mode: StepCacheMode<'project>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrecedingSteps<'project> {
    pub position: StepPosition<'project>,
    pub workspace: WorkspaceCheckout,
}

pub(crate) fn step_scope<'project>(site: &StepSite<'project>) -> Scope<'project> {
    Scope {
        document: site.document,
        owner: ScopeOwner::Steps(site.owner),
        alias_uses: &site.step.alias_uses,
    }
}

pub(crate) struct StepInvocation<'project> {
    pub(crate) settings: StepSettings<'project>,
    pub(crate) preceding: PrecedingSteps<'project>,
    pub(crate) called_through: Vec<UsesLocation>,
}

pub(crate) fn step_invocations<'project>(
    call_graph: &ProjectCallGraph<'project>,
    site: &StepSite<'project>,
) -> Vec<StepInvocation<'project>> {
    call_graph
        .step_sequence_invocations(site.document, site.owner)
        .into_iter()
        .map(|invocation| StepInvocation {
            settings: step_settings(call_graph, site, &invocation),
            preceding: PrecedingSteps {
                position: site.position,
                workspace: call_graph.workspace_before(site, &invocation),
            },
            called_through: invocation.called_through,
        })
        .collect()
}

pub(crate) fn step_settings_per_invocation<'project>(
    call_graph: &ProjectCallGraph<'project>,
    site: &StepSite<'project>,
) -> Vec<(StepSettings<'project>, Vec<UsesLocation>)> {
    call_graph
        .step_sequence_invocations(site.document, site.owner)
        .into_iter()
        .map(|invocation| {
            (
                step_settings(call_graph, site, &invocation),
                invocation.called_through,
            )
        })
        .collect()
}

fn step_settings<'project>(
    call_graph: &ProjectCallGraph<'project>,
    site: &StepSite<'project>,
    invocation: &StepSequenceInvocation<'project>,
) -> StepSettings<'project> {
    StepSettings {
        runner: invocation.runner,
        operating_system: invocation.operating_system,
        shell: site.effective_shell(),
        possible_shells: call_graph.possible_shells_in_invocation(site, invocation),
        working_directory: site.effective_working_directory(),
        environment: site.inherited_environment(invocation),
        cache_mode: step_cache_mode(call_graph, site),
    }
}

fn step_cache_mode<'project>(
    call_graph: &ProjectCallGraph<'project>,
    site: &StepSite<'project>,
) -> StepCacheMode<'project> {
    match site.owner {
        StepSequenceOwner::Job { workflow, job } => {
            StepCacheMode::StepOfAJob(job_cache_mode(call_graph, site.document, workflow, job))
        }
        StepSequenceOwner::CompositeAction { .. } => StepCacheMode::CompositeActionStep,
    }
}
