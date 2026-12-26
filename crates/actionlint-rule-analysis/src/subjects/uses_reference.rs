use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::UsesSpecification;

use crate::rule_interface::NotACallSite;
use crate::rule_interface::NothingInherited;
use crate::rule_interface::NothingPrecedes;
use crate::rule_interface::Occurrence;
use crate::rule_interface::Scope;
use crate::rule_interface::ScopeOwner;
use crate::rule_interface::Subject;
use crate::subjects::step_context::step_scope;

pub struct UsesReference;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UsesReferenceSite<'project> {
    Step { step: &'project Step },
    ReusableWorkflowCall { job: &'project Job },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UsesReferenceView<'project> {
    pub specification: &'project UsesSpecification,
    pub site: UsesReferenceSite<'project>,
}

impl Subject for UsesReference {
    type View<'project> = UsesReferenceView<'project>;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "UsesReference";
    const OCCURS_IN: &'static str =
        "each uses: of a step, and of a job that calls a reusable workflow";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        let mut occurrences = Vec::new();
        for site in call_graph.step_sites() {
            let StepExecution::UsesAction(uses_step) = &site.step.execution else {
                continue;
            };
            let Some(specification) = &uses_step.uses else {
                continue;
            };
            occurrences.push(Occurrence::new(
                UsesReferenceView {
                    specification,
                    site: UsesReferenceSite::Step { step: site.step },
                },
                step_scope(&site),
                NothingInherited,
                NothingPrecedes,
                NotACallSite,
            ));
        }
        for document in call_graph.project().documents() {
            let Some(workflow) = document.workflow() else {
                continue;
            };
            for job in workflow.jobs.iter().flat_map(|jobs| &jobs.jobs) {
                let JobKind::ReusableWorkflowCall(call) = &job.kind else {
                    continue;
                };
                let Some(specification) = &call.uses else {
                    continue;
                };
                occurrences.push(Occurrence::new(
                    UsesReferenceView {
                        specification,
                        site: UsesReferenceSite::ReusableWorkflowCall { job },
                    },
                    Scope {
                        document,
                        owner: ScopeOwner::Job { workflow, job },
                        alias_uses: &job.alias_uses,
                    },
                    NothingInherited,
                    NothingPrecedes,
                    NotACallSite,
                ));
            }
        }
        occurrences.sort_by_key(|occurrence: &Occurrence<'project, Self>| {
            (
                occurrence.scope.document.id(),
                occurrence.view.specification.text.span,
            )
        });
        occurrences
    }
}
