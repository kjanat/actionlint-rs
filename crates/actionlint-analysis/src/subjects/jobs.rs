use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_workflow_documents::model::Container;
use actionlint_workflow_documents::model::Job as JobDeclaration;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::JobNeeds as JobNeedsDeclaration;
use actionlint_workflow_documents::model::RunsOn as RunsOnDeclaration;
use actionlint_workflow_documents::model::Spanned;
use actionlint_workflow_documents::model::Strategy;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model_queries::RejectedNeed;
use actionlint_workflow_documents::model_queries::RunnerOperatingSystem;
use actionlint_workflow_documents::model_queries::job_graph_of;
use actionlint_workflow_documents::model_queries::runner_operating_system_of_job;

use crate::rule_interface::NotACallSite;
use crate::rule_interface::NothingInherited;
use crate::rule_interface::NothingPrecedes;
use crate::rule_interface::Occurrence;
use crate::rule_interface::Subject;
use crate::subjects::document_iteration::job_scope;
use crate::subjects::document_iteration::jobs_of;
use crate::subjects::document_iteration::workflows_of;
use crate::subjects::workflow_file::occurrence_without_context;

pub struct Job;

pub struct JobNeeds;

pub struct RunsOn;

pub struct MatrixStrategy;

pub struct ContainerOrService;

#[derive(Debug, Clone, PartialEq)]
pub struct JobNeedsView<'project> {
    pub job: &'project JobDeclaration,
    pub needs: &'project JobNeedsDeclaration,
    pub rejected: Vec<RejectedNeed<'project>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RunsOnView<'project> {
    pub job: &'project JobDeclaration,
    pub runs_on: &'project Templated<RunsOnDeclaration>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatrixStrategyView<'project> {
    pub job: &'project JobDeclaration,
    pub strategy: &'project Templated<Strategy>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ContainerRole<'project> {
    JobContainer,
    ServiceContainer { name: &'project Spanned<String> },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContainerOrServiceView<'project> {
    pub job: &'project JobDeclaration,
    pub container: &'project Templated<Container>,
    pub role: ContainerRole<'project>,
}

impl Subject for Job {
    type View<'project> = &'project JobDeclaration;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "Job";
    const OCCURS_IN: &'static str = "each job of a workflow";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        jobs_of(call_graph.project())
            .map(|(document, workflow, job)| {
                occurrence_without_context(job, job_scope(document, workflow, job))
            })
            .collect()
    }
}

impl Subject for JobNeeds {
    type View<'project> = JobNeedsView<'project>;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "JobNeeds";
    const OCCURS_IN: &'static str = "needs: of each job";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        let mut occurrences = Vec::new();
        for (document, workflow) in workflows_of(call_graph.project()) {
            let graph = job_graph_of(workflow);
            for job in workflow.jobs.iter().flat_map(|jobs| &jobs.jobs) {
                let Some(needs) = &job.needs else {
                    continue;
                };
                occurrences.push(occurrence_without_context(
                    JobNeedsView {
                        job,
                        needs,
                        rejected: graph.rejected_needs_of(job),
                    },
                    job_scope(document, workflow, job),
                ));
            }
        }
        occurrences
    }
}

impl Subject for RunsOn {
    type View<'project> = RunsOnView<'project>;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "RunsOn";
    const OCCURS_IN: &'static str = "runs-on: of each job that runs steps";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        jobs_of(call_graph.project())
            .filter_map(|(document, workflow, job)| {
                let JobKind::StepRunning(step_running) = &job.kind else {
                    return None;
                };
                let runs_on = step_running.runs_on.as_ref()?;
                Some(occurrence_without_context(
                    RunsOnView { job, runs_on },
                    job_scope(document, workflow, job),
                ))
            })
            .collect()
    }
}

impl Subject for MatrixStrategy {
    type View<'project> = MatrixStrategyView<'project>;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "MatrixStrategy";
    const OCCURS_IN: &'static str = "strategy: of each job";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        jobs_of(call_graph.project())
            .filter_map(|(document, workflow, job)| {
                let strategy = job.strategy.as_ref()?;
                Some(occurrence_without_context(
                    MatrixStrategyView { job, strategy },
                    job_scope(document, workflow, job),
                ))
            })
            .collect()
    }
}

impl Subject for ContainerOrService {
    type View<'project> = ContainerOrServiceView<'project>;
    type Inherited<'project> = RunnerOperatingSystem;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "ContainerOrService";
    const OCCURS_IN: &'static str =
        "container: and each entry under services: of a job that runs steps";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        let mut occurrences = Vec::new();
        for (document, workflow, job) in jobs_of(call_graph.project()) {
            let JobKind::StepRunning(step_running) = &job.kind else {
                continue;
            };
            let runner = runner_operating_system_of_job(job);
            let mut add = |container, role| {
                occurrences.push(Occurrence::new(
                    ContainerOrServiceView {
                        job,
                        container,
                        role,
                    },
                    job_scope(document, workflow, job),
                    runner,
                    NothingPrecedes,
                    NotACallSite,
                ));
            };
            if let Some(container) = &step_running.container {
                add(container, ContainerRole::JobContainer);
            }
            let services = step_running
                .services
                .as_ref()
                .and_then(Templated::literal)
                .into_iter()
                .flat_map(|services| &services.entries);
            for entry in services {
                if let TemplatedMappingEntry::Named { name, value } = entry {
                    add(value, ContainerRole::ServiceContainer { name });
                }
            }
        }
        occurrences
    }
}
