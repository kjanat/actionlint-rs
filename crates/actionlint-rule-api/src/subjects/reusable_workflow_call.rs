use actionlint_project_model::ProjectDocument;
use actionlint_semantic_facts::SemanticFacts;
use actionlint_workflow_model::{Job, JobKind, ReusableWorkflowCallJob, UsesSpecification};

use crate::context::{Resolution, Scope, ScopeOwner};
use crate::subject::{NothingInherited, NothingPrecedes, Occurrence, Subject};
use crate::subjects::call_sites::workflow_callee;

pub struct ReusableWorkflowCall;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReusableWorkflowCallView<'project> {
    pub job: &'project Job,
    pub call: &'project ReusableWorkflowCallJob,
    pub uses: &'project UsesSpecification,
}

impl Subject for ReusableWorkflowCall {
    type View<'project> = ReusableWorkflowCallView<'project>;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = Resolution<'project, ProjectDocument>;

    const NAME: &'static str = "ReusableWorkflowCall";
    const OCCURS_IN: &'static str = "each job that calls a reusable workflow with uses:";

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>> {
        let project = facts.project();
        let mut occurrences = Vec::new();
        for document in project.documents() {
            let Some(workflow) = document.workflow() else {
                continue;
            };
            for job in workflow.jobs.iter().flat_map(|jobs| &jobs.jobs) {
                let JobKind::ReusableWorkflowCall(call) = &job.kind else {
                    continue;
                };
                let Some(uses) = &call.uses else {
                    continue;
                };
                occurrences.push(Occurrence {
                    view: ReusableWorkflowCallView { job, call, uses },
                    scope: Scope {
                        document,
                        owner: ScopeOwner::Job { workflow, job },
                        alias_uses: &job.alias_uses,
                    },
                    inherited: NothingInherited,
                    preceding: NothingPrecedes,
                    callee: workflow_callee(project, document, uses),
                });
            }
        }
        occurrences
    }
}
