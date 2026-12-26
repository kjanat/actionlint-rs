use actionlint_project_model::Project;
use actionlint_project_model::ProjectDocument;
use actionlint_workflow_documents::model::ActionManifest;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::Workflow;

use crate::rule_interface::Scope;
use crate::rule_interface::ScopeOwner;

pub(crate) fn workflows_of(
    project: &Project,
) -> impl Iterator<Item = (&ProjectDocument, &Workflow)> {
    project
        .documents()
        .iter()
        .filter_map(|document| document.workflow().map(|workflow| (document, workflow)))
}

pub(crate) fn jobs_of(
    project: &Project,
) -> impl Iterator<Item = (&ProjectDocument, &Workflow, &Job)> {
    workflows_of(project).flat_map(|(document, workflow)| {
        workflow
            .jobs
            .iter()
            .flat_map(|jobs| &jobs.jobs)
            .map(move |job| (document, workflow, job))
    })
}

pub(crate) fn action_manifests_of(
    project: &Project,
) -> impl Iterator<Item = (&ProjectDocument, &ActionManifest)> {
    project.documents().iter().filter_map(|document| {
        document
            .action_manifest()
            .map(|manifest| (document, manifest))
    })
}

pub(crate) fn workflow_scope<'project>(
    document: &'project ProjectDocument,
    workflow: &'project Workflow,
) -> Scope<'project> {
    Scope {
        document,
        owner: ScopeOwner::Workflow { workflow },
        alias_uses: &workflow.alias_uses,
    }
}

pub(crate) fn job_scope<'project>(
    document: &'project ProjectDocument,
    workflow: &'project Workflow,
    job: &'project Job,
) -> Scope<'project> {
    Scope {
        document,
        owner: ScopeOwner::Job { workflow, job },
        alias_uses: &job.alias_uses,
    }
}

pub(crate) fn manifest_scope<'project>(
    document: &'project ProjectDocument,
    manifest: &'project ActionManifest,
) -> Scope<'project> {
    Scope {
        document,
        owner: ScopeOwner::ActionManifest { manifest },
        alias_uses: &manifest.alias_uses,
    }
}
