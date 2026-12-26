use actionlint_project_model::CacheModeGrant;
use actionlint_project_model::PermissionGrant;
use actionlint_project_model::ProjectCallGraph;
use actionlint_project_model::ProjectDocument;
use actionlint_project_model::UsesLocation;
use actionlint_workflow_documents::model::CacheMode;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::Spanned;
use actionlint_workflow_documents::model::Workflow;

#[derive(Debug, Clone, PartialEq)]
pub enum JobCacheMode<'project> {
    DeclaredByTheJob(&'project Spanned<CacheMode>),
    DeclaredByTheWorkflow(&'project Spanned<CacheMode>),
    InheritedFromCallers(Vec<CallerCacheMode<'project>>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct CallerCacheMode<'project> {
    pub grant: CacheModeGrant<'project>,
    pub called_through: Vec<UsesLocation>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StepCacheMode<'project> {
    StepOfAJob(JobCacheMode<'project>),
    CompositeActionStep,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowCallGrants<'project> {
    pub permissions: PermissionGrant<'project>,
    pub cache_mode: JobCacheMode<'project>,
}

pub(crate) fn job_cache_mode<'project>(
    call_graph: &ProjectCallGraph<'project>,
    document: &ProjectDocument,
    workflow: &'project Workflow,
    job: &'project Job,
) -> JobCacheMode<'project> {
    if let Some(declared) = &job.cache_mode {
        return JobCacheMode::DeclaredByTheJob(declared);
    }
    if let Some(declared) = &workflow.cache_mode {
        return JobCacheMode::DeclaredByTheWorkflow(declared);
    }
    let mut callers: Vec<CallerCacheMode<'project>> = Vec::new();
    for invocation in call_graph.workflow_invocations(document) {
        let grant = invocation.granted.cache_mode;
        match callers.iter_mut().find(|caller| caller.grant == grant) {
            Some(caller) => {
                caller.called_through.extend(invocation.called_through);
                caller.called_through.sort_unstable();
                caller.called_through.dedup();
            }
            None => callers.push(CallerCacheMode {
                grant,
                called_through: invocation.called_through,
            }),
        }
    }
    JobCacheMode::InheritedFromCallers(callers)
}
