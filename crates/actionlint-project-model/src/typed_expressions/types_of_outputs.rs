use std::rc::Rc;

use actionlint_github_actions_expressions::builtin_context_types::string_map_type;
use actionlint_github_actions_expressions::value_types::ObjectType;
use actionlint_github_actions_expressions::value_types::ValueType;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::ActionExecution;
use actionlint_workflow_documents::model::ActionManifest;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::StepRunningJob;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model::TriggerConfiguration;
use actionlint_workflow_documents::model::Workflow;

use crate::actions::ActionId;
use crate::documents::DocumentId;
use crate::documents::ProjectDocument;
use crate::project::Project;
use crate::readings_by_key::ReadingsByKey;
use crate::uses_sites::UsesResolution;
use crate::uses_sites::UsesSiteId;

/// The types of the outputs of jobs and steps. The many jobs that need one job, or steps that use
/// one action, share the type of its outputs.
pub(crate) struct TypesOfOutputs<'project> {
    project: &'project Project,
    of_step_running_jobs: ReadingsByKey<(DocumentId, Span), ValueType>,
    of_reusable_workflows: ReadingsByKey<DocumentId, ValueType>,
    of_actions: ReadingsByKey<ActionId, ValueType>,
}

impl<'project> TypesOfOutputs<'project> {
    pub(crate) fn new(project: &'project Project) -> Self {
        Self {
            project,
            of_step_running_jobs: ReadingsByKey::default(),
            of_reusable_workflows: ReadingsByKey::default(),
            of_actions: ReadingsByKey::default(),
        }
    }

    pub(crate) fn of_job(&self, document: &ProjectDocument, job: &Job) -> ValueType {
        match &job.kind {
            JobKind::StepRunning(step_running) => {
                ValueType::clone(&self.of_step_running_job(document, job, step_running))
            }
            JobKind::ReusableWorkflowCall(call) => call
                .uses
                .as_ref()
                .and_then(|uses| {
                    self.project
                        .uses_resolution(UsesSiteId::job(document.id(), uses))
                })
                .and_then(|resolution| match resolution {
                    UsesResolution::ReusableWorkflow(callee) => self.of_reusable_workflow(callee),
                    UsesResolution::Action(_)
                    | UsesResolution::LocalWorkflowFileMissing
                    | UsesResolution::DependsOnCallerCheckout => None,
                })
                .map_or_else(string_map_type, |shared| ValueType::clone(&shared)),
        }
    }

    pub(crate) fn of_step(&self, document: &ProjectDocument, step: &Step) -> ValueType {
        let StepExecution::UsesAction(uses_step) = &step.execution else {
            return string_map_type();
        };
        uses_step
            .uses
            .as_ref()
            .and_then(|uses| {
                self.project
                    .uses_resolution(UsesSiteId::step(document.id(), uses))
            })
            .and_then(|resolution| match resolution {
                UsesResolution::Action(action) => self.of_action(action),
                UsesResolution::ReusableWorkflow(_)
                | UsesResolution::LocalWorkflowFileMissing
                | UsesResolution::DependsOnCallerCheckout => None,
            })
            .map_or_else(string_map_type, |shared| ValueType::clone(&shared))
    }

    fn of_step_running_job(
        &self,
        document: &ProjectDocument,
        job: &Job,
        step_running: &StepRunningJob,
    ) -> Rc<ValueType> {
        self.of_step_running_jobs
            .get_or_read((document.id(), job.id.span), || {
                step_running
                    .outputs
                    .iter()
                    .flat_map(|outputs| &outputs.entries)
                    .filter_map(|entry| match entry {
                        TemplatedMappingEntry::Named { name, .. } => Some(name.value.as_str()),
                        TemplatedMappingEntry::ComputedName { .. }
                        | TemplatedMappingEntry::Inserted { .. } => None,
                    })
                    .fold(ObjectType::strict(), |object, name| {
                        object.with_property(name, ValueType::String)
                    })
                    .into_value_type()
            })
    }

    fn of_reusable_workflow(&self, callee: DocumentId) -> Option<Rc<ValueType>> {
        let workflow = self
            .project
            .document(callee)
            .and_then(ProjectDocument::workflow)?;
        Some(self.of_reusable_workflows.get_or_read(callee, || {
            declared_outputs_of_reusable_workflow(workflow).into_value_type()
        }))
    }

    fn of_action(&self, action: ActionId) -> Option<Rc<ValueType>> {
        let manifest = self
            .project
            .action(action)
            .and_then(|action| self.project.manifest_of_action(action))?;
        Some(self.of_actions.get_or_read(action, || {
            manifest
                .outputs
                .iter()
                .flat_map(|section| &section.declarations)
                .fold(declared_outputs_base(manifest), |object, output| {
                    object.with_property(&output.id.value, ValueType::String)
                })
                .into_value_type()
        }))
    }
}

fn declared_outputs_of_reusable_workflow(workflow: &Workflow) -> ObjectType {
    workflow
        .triggers
        .iter()
        .flat_map(|triggers| &triggers.triggers)
        .filter_map(|trigger| match &trigger.configuration {
            TriggerConfiguration::WorkflowCall(call) => call.outputs.as_ref(),
            TriggerConfiguration::Unconfigured
            | TriggerConfiguration::Unreadable
            | TriggerConfiguration::Webhook(_)
            | TriggerConfiguration::Schedule(_)
            | TriggerConfiguration::WorkflowDispatch(_)
            | TriggerConfiguration::RepositoryDispatch(_) => None,
        })
        .flat_map(|section| &section.declarations)
        .fold(ObjectType::strict(), |object, output| {
            object.with_property(&output.name.value, ValueType::String)
        })
}

/// A composite action maps only its declared outputs.
///
/// - [`CompositeActionHandler.cs`, line 204][composite-outputs]
///
/// [composite-outputs]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/CompositeActionHandler.cs#L204
fn declared_outputs_base(manifest: &ActionManifest) -> ObjectType {
    let composite = manifest
        .runs
        .as_ref()
        .is_some_and(|runs| matches!(runs.execution, ActionExecution::Composite(_)));
    if composite {
        ObjectType::strict()
    } else {
        ObjectType::map_of(ValueType::String)
    }
}

#[cfg(test)]
mod tests {
    use actionlint_workflow_documents::model::DocumentKind;

    use super::*;
    use crate::actions::Action;
    use crate::actions::ActionDeclaration;
    use crate::actions::ActionIdentity;
    use crate::documents::DocumentRole;
    use crate::project::ProjectBuilder;

    fn names_of(outputs: &ValueType) -> Vec<&str> {
        let ValueType::Object(object) = outputs else {
            panic!("{outputs}");
        };
        object
            .properties()
            .map(|property| property.spelling.as_str())
            .collect()
    }

    #[test]
    fn a_job_a_called_workflow_and_an_action_each_have_one_type_of_outputs_for_all_who_read_them() {
        let mut builder = ProjectBuilder::new();
        let workflow = builder
            .add_document(
                ".github/workflows/ci.yml",
                include_str!("fixtures/job-with-two-outputs-workflow.yml"),
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        let called = builder
            .add_document(
                ".github/workflows/called.yml",
                include_str!("fixtures/called-with-an-output-workflow.yml"),
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        let manifest = builder
            .add_document(
                "tool/action.yml",
                include_str!("fixtures/composite-with-an-output-action.yml"),
                DocumentKind::ActionManifest,
                DocumentRole::ActionReferencedByUses,
            )
            .unwrap();
        let action = builder
            .add_action(Action {
                identity: ActionIdentity::DirectoryInProject {
                    path: "tool".to_owned(),
                },
                declaration: ActionDeclaration::ManifestFile { manifest },
            })
            .unwrap();
        let project = builder.build();
        let document = project.document(workflow).unwrap();
        let build = document.job_named("build").unwrap();
        let JobKind::StepRunning(step_running) = &build.kind else {
            panic!()
        };
        let types = TypesOfOutputs::new(&project);
        let read = || {
            [
                types.of_step_running_job(document, build, step_running),
                types.of_reusable_workflow(called).unwrap(),
                types.of_action(action).unwrap(),
            ]
        };
        let [first, again] = [read(), read()];
        similar_asserts::assert_eq!(
            actual: first.each_ref().map(|outputs| names_of(outputs)),
            expected: [vec!["digest", "version"], vec!["address"], vec!["path"]]
        );
        similar_asserts::assert_eq!(
            actual: [0, 1, 2].map(|index| Rc::ptr_eq(&first[index], &again[index])),
            expected: [true, true, true]
        );
    }
}
