use std::collections::HashMap;

use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_project_model::Action;
use actionlint_project_model::ActionDeclaration;
use actionlint_project_model::DocumentId;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectDocument;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::UsesSiteId;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Resolution;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::UsesStep;
use actionlint_rule_analysis::subjects::UsesStepView;
use actionlint_workflow_documents::model::ActionExecution;
use actionlint_workflow_documents::model::ActionManifest;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::UsesReference;

pub struct LocalActionPreHook;

pub const PRE_HOOK_OF_LOCAL_ACTION_SKIPPED: RuleCode =
    RuleCode::new("pre-hook-of-local-action-skipped", Severity::Warning);

const NESTED_COMPOSITE_DEPTH_LIMIT: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreHookOwner {
    CalledAction,
    NestedAction { uses: String },
    NoPreHook,
}

impl Rule for LocalActionPreHook {
    type Subject = UsesStep;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "local-action-pre-hook",
        "Report pre hooks that the runner skips for actions called with ./",
        &[&PRE_HOOK_OF_LOCAL_ACTION_SKIPPED],
    );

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
        let project = context.project();
        let owner = PreHookSearch::new(project, |document| action_manifest_in(project, document))
            .pre_hook_of(action, NESTED_COMPOSITE_DEPTH_LIMIT);
        let statement = match owner {
            PreHookOwner::CalledAction => format!(
                "GitHub skips the pre script of \"{}\", because the step calls it with ./",
                uses.value
            ),
            PreHookOwner::NestedAction { uses: nested } => format!(
                "GitHub skips the pre script of \"{nested}\" inside \"{}\", because the step calls the action with ./",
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

/// The answers of one search, by the manifest of the action and the number of nested composite
/// actions that the search still follows.
struct PreHookSearch<'project, ReadManifest> {
    project: &'project Project,
    read_manifest: ReadManifest,
    owners: HashMap<(DocumentId, usize), PreHookOwner>,
}

impl<'project, ReadManifest> PreHookSearch<'project, ReadManifest>
where
    ReadManifest: Fn(DocumentId) -> Option<&'project ActionManifest>,
{
    fn new(project: &'project Project, read_manifest: ReadManifest) -> Self {
        Self {
            project,
            read_manifest,
            owners: HashMap::new(),
        }
    }

    fn pre_hook_of(&mut self, action: &Action, remaining_depth: usize) -> PreHookOwner {
        let ActionDeclaration::ManifestFile { manifest } = action.declaration else {
            return PreHookOwner::NoPreHook;
        };
        if let Some(owner) = self.owners.get(&(manifest, remaining_depth)) {
            return owner.clone();
        }
        let owner = self.pre_hook_declared_in(manifest, remaining_depth);
        self.owners
            .insert((manifest, remaining_depth), owner.clone());
        owner
    }

    fn pre_hook_declared_in(
        &mut self,
        document: DocumentId,
        remaining_depth: usize,
    ) -> PreHookOwner {
        let Some(runs) = (self.read_manifest)(document).and_then(|manifest| manifest.runs.as_ref())
        else {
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
                let (Some(steps), Some(remaining_depth)) =
                    (&composite.steps, remaining_depth.checked_sub(1))
                else {
                    return PreHookOwner::NoPreHook;
                };
                steps
                    .value
                    .iter()
                    .find_map(|step| self.nested_pre_hook(document, step, remaining_depth))
                    .unwrap_or(PreHookOwner::NoPreHook)
            }
            ActionExecution::JavaScript(_)
            | ActionExecution::Container(_)
            | ActionExecution::Plugin(_)
            | ActionExecution::Undetermined => PreHookOwner::NoPreHook,
        }
    }

    fn nested_pre_hook(
        &mut self,
        document: DocumentId,
        step: &Step,
        remaining_depth: usize,
    ) -> Option<PreHookOwner> {
        let StepExecution::UsesAction(uses_step) = &step.execution else {
            return None;
        };
        let uses = uses_step.uses.as_ref()?;
        let project = self.project;
        let resolution = project.uses_resolution(UsesSiteId::step(document, uses))?;
        let UsesResolution::Action(nested) = resolution else {
            return None;
        };
        let nested = project.action(nested)?;
        match self.pre_hook_of(nested, remaining_depth) {
            PreHookOwner::CalledAction | PreHookOwner::NestedAction { .. } => {
                Some(PreHookOwner::NestedAction {
                    uses: uses.text.value.clone(),
                })
            }
            PreHookOwner::NoPreHook => None,
        }
    }
}

fn action_manifest_in(project: &Project, document: DocumentId) -> Option<&ActionManifest> {
    project
        .document(document)
        .and_then(ProjectDocument::action_manifest)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::path::Path;

    use actionlint_project_model::Project;
    use actionlint_project_model::UsesResolution;
    use actionlint_project_model::hosts_without_effects::InMemoryFileSystem;
    use actionlint_project_model::hosts_without_effects::InMemoryRemoteRepositoryFiles;
    use actionlint_project_model::hosts_without_effects::NoGitRepository;
    use actionlint_project_model::loading::discover_directory_selecting;
    use actionlint_project_model::loading::resolve_references;

    use super::NESTED_COMPOSITE_DEPTH_LIMIT;
    use super::PreHookOwner;
    use super::PreHookSearch;
    use super::action_manifest_in;

    /// Each action calls the next one four times, and the last calls the first.
    fn loop_of_actions(length: usize) -> Project {
        let files = InMemoryFileSystem::new().with_file(
            ".github/workflows/ci.yml",
            include_str!("local_action_pre_hook_fixtures/caller-of-one-action-workflow.yml"),
        );
        let files = (0..length).fold(files, |files, number| {
            files.with_file(
                &format!("number-{number}/action.yml"),
                include_str!("local_action_pre_hook_fixtures/action-with-four-calls-action.yml")
                    .replace("CALLED", &format!("number-{}", (number + 1) % length)),
            )
        });
        let root = Path::new("");
        let discovered =
            discover_directory_selecting(&files, &NoGitRepository, root, &|_| true).unwrap();
        resolve_references(discovered, &files, &InMemoryRemoteRepositoryFiles::new()).unwrap()
    }

    #[test]
    fn an_action_in_a_loop_of_calls_is_read_once_at_each_depth() {
        let owner_and_readings = [1, 2, 3].map(|length| {
            let project = loop_of_actions(length);
            let call = project
                .uses_sites()
                .into_iter()
                .find(|site| site.specification.text.value == "./number-0")
                .unwrap();
            let Some(UsesResolution::Action(action)) = project.uses_resolution(call.id) else {
                panic!("{:?}", project.uses_resolution(call.id));
            };
            let readings = Cell::new(0);
            let owner = PreHookSearch::new(&project, |document| {
                readings.set(readings.get() + 1);
                action_manifest_in(&project, document)
            })
            .pre_hook_of(
                project.action(action).unwrap(),
                NESTED_COMPOSITE_DEPTH_LIMIT,
            );
            (owner, readings.get())
        });
        let every_depth = NESTED_COMPOSITE_DEPTH_LIMIT + 1;
        similar_asserts::assert_eq!(
            actual: owner_and_readings,
            expected: [1, 2, 3].map(|_| (PreHookOwner::NoPreHook, every_depth))
        );
    }
}
