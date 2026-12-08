use actionlint_semantic_facts::{
    EffectiveShell, EffectiveWorkingDirectory, InheritedEnvironment, RunnerKnowledge,
    RunnerOperatingSystem, SemanticFacts, StepPosition, StepSite, WorkspaceCheckout,
};

use crate::context::{Scope, ScopeOwner};

#[derive(Debug, Clone, PartialEq)]
pub struct StepSettings<'project> {
    pub runner: RunnerKnowledge,
    pub operating_system: RunnerOperatingSystem,
    pub shell: EffectiveShell<'project>,
    pub working_directory: EffectiveWorkingDirectory<'project>,
    pub environment: InheritedEnvironment<'project>,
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

pub(crate) fn step_settings<'project>(
    facts: &SemanticFacts<'project>,
    site: &StepSite<'project>,
) -> StepSettings<'project> {
    StepSettings {
        runner: facts.runner_of_steps(site.document, site.owner),
        operating_system: facts.runner_operating_system_of_steps(site.document, site.owner),
        shell: facts.effective_shell(site),
        working_directory: facts.effective_working_directory(site),
        environment: facts.inherited_environment(site),
    }
}

pub(crate) fn preceding_steps<'project>(
    facts: &SemanticFacts<'project>,
    site: &StepSite<'project>,
) -> PrecedingSteps<'project> {
    PrecedingSteps {
        position: site.position,
        workspace: facts.workspace_before(site),
    }
}
