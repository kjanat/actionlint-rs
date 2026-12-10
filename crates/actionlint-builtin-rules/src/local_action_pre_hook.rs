use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_project_model::{
    Action, ActionContract, ActionDeclaration, DocumentId, Project, UsesResolution, UsesSiteId,
};
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Resolution, Rule, RuleCode, RuleContext, RuleMetadata, UsesStep,
    UsesStepView,
};
use actionlint_workflow_model::{ActionExecution, Step, StepExecution, UsesReference};

pub struct LocalActionPreHook;

pub const PRE_HOOK_OF_LOCAL_ACTION_SKIPPED: RuleCode = RuleCode {
    name: "pre-hook-of-local-action-skipped",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

const NESTED_COMPOSITE_DEPTH_LIMIT: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreHookOwner {
    CalledAction,
    NestedAction { uses: String },
    NoPreHook,
}

impl Rule for LocalActionPreHook {
    type Subject = UsesStep;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "local-action-pre-hook",
        description: "Report pre hooks that the runner skips for actions called with ./",
        codes: &[&PRE_HOOK_OF_LOCAL_ACTION_SKIPPED],
        code_families: &[],
    };

    /// The runner prepares pre steps only for actions outside the self repository, and `./` maps
    /// to the self alias.
    ///
    /// - pre steps: [`ActionManager.cs`, line 375][pre-steps-outside-self]
    /// - `./`: [`PipelineTemplateConverter.cs`, line 606][dot-slash-self-alias]
    ///
    /// [pre-steps-outside-self]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionManager.cs#L375
    /// [dot-slash-self-alias]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTPipelines/Pipelines/ObjectTemplating/PipelineTemplateConverter.cs#L606
    fn check<'project>(
        &self,
        subject: &UsesStepView<'project>,
        context: &RuleContext<'project, UsesStep>,
        report: &mut Reporter,
    ) {
        let UsesReference::Workspace { .. } = subject.uses.reference else {
            return;
        };
        let Resolution::Resolved(action) = context.callee() else {
            return;
        };
        let uses = &subject.uses.text;
        let statement = match pre_hook_of(context.project(), action, NESTED_COMPOSITE_DEPTH_LIMIT) {
            PreHookOwner::CalledAction => format!(
                "the runner skips the pre hook of \"{}\", because the step calls it with ./",
                uses.value
            ),
            PreHookOwner::NestedAction { uses: nested } => format!(
                "the runner skips the pre hook of \"{nested}\" inside \"{}\", because the step calls the composite action with ./",
                uses.value
            ),
            PreHookOwner::NoPreHook => return,
        };
        report.report(
            &PRE_HOOK_OF_LOCAL_ACTION_SKIPPED,
            uses.span,
            DiagnosticWording::stating(statement).with_help(
                "run its setup in an earlier step, or call the action by repository and ref",
            ),
        );
    }
}

fn pre_hook_of(project: &Project, action: &Action, remaining_depth: usize) -> PreHookOwner {
    let ActionContract::Declared { manifest } = project.action_contract(action) else {
        return PreHookOwner::NoPreHook;
    };
    let Some(runs) = &manifest.runs else {
        return PreHookOwner::NoPreHook;
    };
    match &runs.execution {
        ActionExecution::JavaScript(javascript) if javascript.pre.is_some() => {
            PreHookOwner::CalledAction
        }
        ActionExecution::Container(container) if container.pre_entrypoint.is_some() => {
            PreHookOwner::CalledAction
        }
        ActionExecution::Composite(composite) => {
            let (Some(steps), Some(remaining_depth), Some(document)) = (
                &composite.steps,
                remaining_depth.checked_sub(1),
                manifest_document(project, action),
            ) else {
                return PreHookOwner::NoPreHook;
            };
            steps
                .value
                .iter()
                .find_map(|step| nested_pre_hook(project, document, step, remaining_depth))
                .unwrap_or(PreHookOwner::NoPreHook)
        }
        ActionExecution::JavaScript(_)
        | ActionExecution::Container(_)
        | ActionExecution::Plugin(_)
        | ActionExecution::Undetermined => PreHookOwner::NoPreHook,
    }
}

fn nested_pre_hook(
    project: &Project,
    document: DocumentId,
    step: &Step,
    remaining_depth: usize,
) -> Option<PreHookOwner> {
    let StepExecution::UsesAction(uses_step) = &step.execution else {
        return None;
    };
    let uses = uses_step.uses.as_ref()?;
    let resolution = project.uses_resolution(UsesSiteId::step(document, uses))?;
    let UsesResolution::Action(nested) = resolution else {
        return None;
    };
    let nested = project.action(nested)?;
    match pre_hook_of(project, nested, remaining_depth) {
        PreHookOwner::CalledAction | PreHookOwner::NestedAction { .. } => {
            Some(PreHookOwner::NestedAction {
                uses: uses.text.value.clone(),
            })
        }
        PreHookOwner::NoPreHook => None,
    }
}

fn manifest_document(project: &Project, action: &Action) -> Option<DocumentId> {
    match &action.declaration {
        ActionDeclaration::ManifestFile { manifest } => {
            project.document(*manifest).map(|document| document.id())
        }
        ActionDeclaration::DockerfileWithoutManifest { .. }
        | ActionDeclaration::ContainerImageInUses { .. } => None,
    }
}
