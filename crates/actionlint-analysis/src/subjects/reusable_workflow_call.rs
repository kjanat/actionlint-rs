use actionlint_project_model::PermissionGrant;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectCallGraph;
use actionlint_project_model::ProjectDocument;
use actionlint_project_model::UnavailableReference;
use actionlint_project_model::UsesLocation;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::WorkflowCallSite;
use actionlint_project_model::WorkflowCallTrigger;
use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_project_model::typed_expressions::ExpressionInputValue;
use actionlint_project_model::workflow_call_configuration;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::ReusableWorkflowCallJob;
use actionlint_workflow_documents::model::UsesSpecification;
use actionlint_workflow_documents::model::Workflow;

use crate::rule_interface::CalleeAvailability;
use crate::rule_interface::NothingPrecedes;
use crate::rule_interface::Occurrence;
use crate::rule_interface::Scope;
use crate::rule_interface::ScopeOwner;
use crate::rule_interface::Subject;
use crate::subjects::cache_modes::WorkflowCallGrants;
use crate::subjects::cache_modes::job_cache_mode;

pub struct ReusableWorkflowCall;

#[derive(Debug, Clone, PartialEq)]
pub struct ReusableWorkflowCallView<'project> {
    pub job: &'project Job,
    pub call: &'project ReusableWorkflowCallJob,
    pub uses: &'project UsesSpecification,
    pub expression_input_values: Vec<ExpressionInputValue<'project>>,
    pub deepest_call_chain_to_calling_workflow: Vec<UsesLocation>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReusableWorkflowCallee<'project> {
    Callable {
        document: &'project ProjectDocument,
        workflow: &'project Workflow,
        trigger: WorkflowCallTrigger<'project>,
        calls_back_into_caller: bool,
    },
    LacksWorkflowCallTrigger {
        document: &'project ProjectDocument,
    },
    FileHoldsNoWorkflow {
        document: &'project ProjectDocument,
    },
    FileFailsToLoad {
        document: &'project ProjectDocument,
    },
    LocalWorkflowFileMissing,
    Unavailable(&'project UnavailableReference),
    Unresolved,
}

impl CalleeAvailability for ReusableWorkflowCallee<'_> {
    fn unavailable_reference(&self) -> Option<&UnavailableReference> {
        match self {
            Self::Unavailable(unavailable) => Some(unavailable),
            Self::Callable { .. }
            | Self::LacksWorkflowCallTrigger { .. }
            | Self::FileHoldsNoWorkflow { .. }
            | Self::FileFailsToLoad { .. }
            | Self::LocalWorkflowFileMissing
            | Self::Unresolved => None,
        }
    }
}

impl Subject for ReusableWorkflowCall {
    type View<'project> = ReusableWorkflowCallView<'project>;
    type Inherited<'project> = WorkflowCallGrants<'project>;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = ReusableWorkflowCallee<'project>;

    const NAME: &'static str = "ReusableWorkflowCall";
    const OCCURS_IN: &'static str = "each job that calls a reusable workflow with uses:";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        let mut occurrences = Vec::new();
        for call in call_graph.workflow_call_sites() {
            let JobKind::ReusableWorkflowCall(job_call) = &call.job.kind else {
                continue;
            };
            let callee = workflow_callee(call_graph, &call);
            let expression_input_values = graph_and_expressions
                .expressions()
                .expression_input_values_of_call(job_call);
            let deepest_call_chain_to_calling_workflow =
                call_graph.deepest_call_chain_to_workflow(call.document.id());
            let declared = call
                .job
                .permissions
                .as_ref()
                .or(call.workflow.permissions.as_ref());
            let grants = match declared {
                Some(permissions) => vec![(PermissionGrant::Declared(permissions), Vec::new())],
                None => call_graph
                    .workflow_invocations(call.document)
                    .into_iter()
                    .map(|invocation| (invocation.granted.permissions, invocation.called_through))
                    .collect(),
            };
            let cache_mode = job_cache_mode(call_graph, call.document, call.workflow, call.job);
            for (grant, called_through) in grants {
                occurrences.push(
                    Occurrence::new(
                        ReusableWorkflowCallView {
                            job: call.job,
                            call: job_call,
                            uses: call.uses,
                            expression_input_values: expression_input_values.clone(),
                            deepest_call_chain_to_calling_workflow:
                                deepest_call_chain_to_calling_workflow.clone(),
                        },
                        Scope {
                            document: call.document,
                            owner: ScopeOwner::Job {
                                workflow: call.workflow,
                                job: call.job,
                            },
                            alias_uses: &call.job.alias_uses,
                        },
                        WorkflowCallGrants {
                            permissions: grant,
                            cache_mode: cache_mode.clone(),
                        },
                        NothingPrecedes,
                        callee,
                    )
                    .with_called_through(called_through),
                );
            }
        }
        occurrences
    }
}

fn workflow_callee<'project>(
    call_graph: &ProjectCallGraph<'project>,
    call: &WorkflowCallSite<'project>,
) -> ReusableWorkflowCallee<'project> {
    let project: &'project Project = call_graph.project();
    let site = call.site_id();
    match project.uses_resolution(site) {
        Some(UsesResolution::ReusableWorkflow(callee)) => {
            let Some(document) = project.document(callee) else {
                return ReusableWorkflowCallee::Unresolved;
            };
            let Some(workflow) = document.workflow() else {
                return if document.holds_a_yaml_document() {
                    ReusableWorkflowCallee::FileFailsToLoad { document }
                } else {
                    ReusableWorkflowCallee::FileHoldsNoWorkflow { document }
                };
            };
            match workflow_call_configuration(workflow) {
                Some(trigger) => ReusableWorkflowCallee::Callable {
                    document,
                    workflow,
                    trigger,
                    calls_back_into_caller: call_graph
                        .workflow_call_returns_to_caller(call.document.id(), callee),
                },
                None => ReusableWorkflowCallee::LacksWorkflowCallTrigger { document },
            }
        }
        Some(UsesResolution::LocalWorkflowFileMissing) => {
            ReusableWorkflowCallee::LocalWorkflowFileMissing
        }
        Some(UsesResolution::Action(_) | UsesResolution::DependsOnCallerCheckout) => {
            ReusableWorkflowCallee::Unresolved
        }
        None => project
            .unavailable_reference(site)
            .map_or(ReusableWorkflowCallee::Unresolved, |unavailable| {
                ReusableWorkflowCallee::Unavailable(unavailable)
            }),
    }
}
