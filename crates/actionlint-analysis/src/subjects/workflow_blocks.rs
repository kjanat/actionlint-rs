use actionlint_project_model::ProjectCallGraph;
use actionlint_project_model::ProjectDocument;
use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_workflow_documents::model::ActionExecution;
use actionlint_workflow_documents::model::ActionManifest;
use actionlint_workflow_documents::model::CacheMode;
use actionlint_workflow_documents::model::Concurrency;
use actionlint_workflow_documents::model::Container;
use actionlint_workflow_documents::model::Defaults;
use actionlint_workflow_documents::model::EnvironmentVariables;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::Permissions;
use actionlint_workflow_documents::model::Spanned;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model::Workflow;

use crate::rule_interface::NotACallSite;
use crate::rule_interface::NothingInherited;
use crate::rule_interface::NothingPrecedes;
use crate::rule_interface::Occurrence;
use crate::rule_interface::Scope;
use crate::rule_interface::Subject;
use crate::subjects::document_iteration::action_manifests_of;
use crate::subjects::document_iteration::job_scope;
use crate::subjects::document_iteration::manifest_scope;
use crate::subjects::document_iteration::workflow_scope;
use crate::subjects::document_iteration::workflows_of;
use crate::subjects::step_context::step_scope;
use crate::subjects::workflow_file::occurrence_without_context;

pub struct PermissionsBlock;

pub struct ConcurrencyBlock;

pub struct DefaultsBlock;

pub struct CacheModeDeclaration;

pub struct EnvironmentBlock;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BlockSite<'project> {
    Workflow,
    Job { job: &'project Job },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlockView<'project, Block> {
    pub block: &'project Block,
    pub site: BlockSite<'project>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EnvironmentBlockSite<'project> {
    Workflow,
    Job {
        job: &'project Job,
    },
    Step {
        step: &'project Step,
    },
    JobContainer {
        job: &'project Job,
    },
    ServiceContainer {
        job: &'project Job,
        service: &'project Spanned<String>,
    },
    ContainerAction {
        manifest: &'project ActionManifest,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnvironmentBlockView<'project> {
    pub variables: &'project Templated<EnvironmentVariables>,
    pub site: EnvironmentBlockSite<'project>,
}

fn block_occurrences<'project, S, Block: 'project>(
    call_graph: &ProjectCallGraph<'project>,
    of_workflow: impl Fn(&'project Workflow) -> Option<&'project Block>,
    of_job: impl Fn(&'project Job) -> Option<&'project Block>,
) -> Vec<Occurrence<'project, S>>
where
    S: Subject<
            View<'project> = BlockView<'project, Block>,
            Inherited<'project> = NothingInherited,
            Preceding<'project> = NothingPrecedes,
            Callee<'project> = NotACallSite,
        >,
{
    let mut occurrences = Vec::new();
    for (document, workflow) in workflows_of(call_graph.project()) {
        if let Some(block) = of_workflow(workflow) {
            occurrences.push(occurrence_without_context(
                BlockView {
                    block,
                    site: BlockSite::Workflow,
                },
                workflow_scope(document, workflow),
            ));
        }
        for job in workflow.jobs.iter().flat_map(|jobs| &jobs.jobs) {
            if let Some(block) = of_job(job) {
                occurrences.push(occurrence_without_context(
                    BlockView {
                        block,
                        site: BlockSite::Job { job },
                    },
                    job_scope(document, workflow, job),
                ));
            }
        }
    }
    occurrences
}

fn step_running_defaults(job: &Job) -> Option<&Defaults> {
    match &job.kind {
        JobKind::StepRunning(step_running) => step_running.defaults.as_ref(),
        JobKind::ReusableWorkflowCall(_) => None,
    }
}

impl Subject for PermissionsBlock {
    type View<'project> = BlockView<'project, Permissions>;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "PermissionsBlock";
    const OCCURS_IN: &'static str = "permissions: of a workflow and of each job";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        block_occurrences(
            call_graph,
            |workflow| workflow.permissions.as_ref(),
            |job| job.permissions.as_ref(),
        )
    }
}

impl Subject for ConcurrencyBlock {
    type View<'project> = BlockView<'project, Concurrency>;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "ConcurrencyBlock";
    const OCCURS_IN: &'static str = "concurrency: of a workflow and of each job";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        block_occurrences(
            call_graph,
            |workflow| workflow.concurrency.as_ref(),
            |job| job.concurrency.as_ref(),
        )
    }
}

impl Subject for DefaultsBlock {
    type View<'project> = BlockView<'project, Defaults>;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "DefaultsBlock";
    const OCCURS_IN: &'static str = "defaults: of a workflow and of each job that runs steps";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        block_occurrences(
            call_graph,
            |workflow| workflow.defaults.as_ref(),
            step_running_defaults,
        )
    }
}

impl Subject for CacheModeDeclaration {
    type View<'project> = BlockView<'project, Spanned<CacheMode>>;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "CacheModeDeclaration";
    const OCCURS_IN: &'static str = "cache-mode: of a workflow and of each job";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        block_occurrences(
            call_graph,
            |workflow| workflow.cache_mode.as_ref(),
            |job| job.cache_mode.as_ref(),
        )
    }
}

fn environment_occurrence<'project>(
    variables: &'project Templated<EnvironmentVariables>,
    site: EnvironmentBlockSite<'project>,
    scope: Scope<'project>,
) -> Occurrence<'project, EnvironmentBlock> {
    occurrence_without_context(EnvironmentBlockView { variables, site }, scope)
}

fn container_environment(
    container: &Templated<Container>,
) -> Option<&Templated<EnvironmentVariables>> {
    match container.literal()? {
        Container::Image(_) => None,
        Container::Configured(configuration) => configuration.environment_variables.as_ref(),
    }
}

fn job_environment_occurrences<'project>(
    document: &'project ProjectDocument,
    workflow: &'project Workflow,
    job: &'project Job,
    occurrences: &mut Vec<Occurrence<'project, EnvironmentBlock>>,
) {
    let JobKind::StepRunning(step_running) = &job.kind else {
        return;
    };
    let scope = job_scope(document, workflow, job);
    if let Some(variables) = &step_running.environment_variables {
        occurrences.push(environment_occurrence(
            variables,
            EnvironmentBlockSite::Job { job },
            scope,
        ));
    }
    if let Some(variables) = step_running
        .container
        .as_ref()
        .and_then(container_environment)
    {
        occurrences.push(environment_occurrence(
            variables,
            EnvironmentBlockSite::JobContainer { job },
            scope,
        ));
    }
    let services = step_running
        .services
        .as_ref()
        .and_then(Templated::literal)
        .into_iter()
        .flat_map(|services| &services.entries);
    for entry in services {
        let TemplatedMappingEntry::Named { name, value } = entry else {
            continue;
        };
        if let Some(variables) = container_environment(value) {
            occurrences.push(environment_occurrence(
                variables,
                EnvironmentBlockSite::ServiceContainer { job, service: name },
                scope,
            ));
        }
    }
}

impl Subject for EnvironmentBlock {
    type View<'project> = EnvironmentBlockView<'project>;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "EnvironmentBlock";
    const OCCURS_IN: &'static str = "env: of a workflow, a job, a job container, a service container, a step and a Docker container action manifest";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        let mut occurrences = Vec::new();
        for (document, workflow) in workflows_of(call_graph.project()) {
            if let Some(variables) = &workflow.environment_variables {
                occurrences.push(environment_occurrence(
                    variables,
                    EnvironmentBlockSite::Workflow,
                    workflow_scope(document, workflow),
                ));
            }
            for job in workflow.jobs.iter().flat_map(|jobs| &jobs.jobs) {
                job_environment_occurrences(document, workflow, job, &mut occurrences);
            }
        }
        for (document, manifest) in action_manifests_of(call_graph.project()) {
            let Some(ActionExecution::Container(container)) =
                manifest.runs.as_ref().map(|runs| &runs.execution)
            else {
                continue;
            };
            if let Some(variables) = &container.environment_variables {
                occurrences.push(environment_occurrence(
                    variables,
                    EnvironmentBlockSite::ContainerAction { manifest },
                    manifest_scope(document, manifest),
                ));
            }
        }
        for site in call_graph.step_sites() {
            if let Some(variables) = site.step.environment_variables() {
                occurrences.push(environment_occurrence(
                    variables,
                    EnvironmentBlockSite::Step { step: site.step },
                    step_scope(&site),
                ));
            }
        }
        occurrences.sort_by_key(|occurrence: &Occurrence<'project, Self>| {
            (
                occurrence.scope.document.id(),
                occurrence.view.variables.span(),
            )
        });
        occurrences
    }
}
