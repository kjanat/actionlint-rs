use actionlint_project_model::UsesLocation;
use actionlint_semantic_facts::{
    EffectiveShell, EffectiveWorkingDirectory, InheritedEnvironment, RunnerKnowledge,
    RunnerOperatingSystem, SemanticFacts, StepPosition, StepSequenceInvocation, StepSite,
    WorkspaceCheckout,
};

use actionlint_workflow_model::StepSequenceOwner;

use crate::context::{Scope, ScopeOwner};
use crate::subjects::cache_modes::{StepCacheMode, job_cache_mode};

#[derive(Debug, Clone, PartialEq)]
pub struct StepSettings<'project> {
    pub runner: RunnerKnowledge,
    pub operating_system: RunnerOperatingSystem,
    pub shell: EffectiveShell<'project>,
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

pub(crate) struct StepInvocationFacts<'project> {
    pub(crate) settings: StepSettings<'project>,
    pub(crate) preceding: PrecedingSteps<'project>,
    pub(crate) called_through: Vec<UsesLocation>,
}

pub(crate) fn step_invocations<'project>(
    facts: &SemanticFacts<'project>,
    site: &StepSite<'project>,
) -> Vec<StepInvocationFacts<'project>> {
    facts
        .step_sequence_invocations(site.document, site.owner)
        .into_iter()
        .map(|invocation| StepInvocationFacts {
            settings: step_settings(facts, site, &invocation),
            preceding: PrecedingSteps {
                position: site.position,
                workspace: facts.workspace_before(site, &invocation),
            },
            called_through: invocation.called_through,
        })
        .collect()
}

pub(crate) fn step_settings_per_invocation<'project>(
    facts: &SemanticFacts<'project>,
    site: &StepSite<'project>,
) -> Vec<(StepSettings<'project>, Vec<UsesLocation>)> {
    facts
        .step_sequence_invocations(site.document, site.owner)
        .into_iter()
        .map(|invocation| {
            (
                step_settings(facts, site, &invocation),
                invocation.called_through,
            )
        })
        .collect()
}

fn step_settings<'project>(
    facts: &SemanticFacts<'project>,
    site: &StepSite<'project>,
    invocation: &StepSequenceInvocation<'project>,
) -> StepSettings<'project> {
    StepSettings {
        runner: invocation.runner,
        operating_system: invocation.operating_system,
        shell: facts.effective_shell(site),
        working_directory: facts.effective_working_directory(site),
        environment: facts.inherited_environment(site, invocation),
        cache_mode: step_cache_mode(facts, site),
    }
}

fn step_cache_mode<'project>(
    facts: &SemanticFacts<'project>,
    site: &StepSite<'project>,
) -> StepCacheMode<'project> {
    match site.owner {
        StepSequenceOwner::Job { workflow, job } => {
            StepCacheMode::StepOfAJob(job_cache_mode(facts, site.document, workflow, job))
        }
        StepSequenceOwner::CompositeAction { .. } => StepCacheMode::CompositeActionStep,
    }
}
