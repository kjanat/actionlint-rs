use actionlint_semantic_facts::SemanticFacts;
use actionlint_workflow_model::{Job, JobKind, Step, StepExecution, UsesSpecification};

use crate::context::{Scope, ScopeOwner};
use crate::subject::{NotACallSite, NothingInherited, NothingPrecedes, Occurrence, Subject};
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

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>> {
        let mut occurrences = Vec::new();
        for site in facts.step_sites() {
            let StepExecution::UsesAction(uses_step) = &site.step.execution else {
                continue;
            };
            let Some(specification) = &uses_step.uses else {
                continue;
            };
            occurrences.push(Occurrence {
                view: UsesReferenceView {
                    specification,
                    site: UsesReferenceSite::Step { step: site.step },
                },
                scope: step_scope(&site),
                inherited: NothingInherited,
                preceding: NothingPrecedes,
                callee: NotACallSite,
                called_through: Vec::new(),
            });
        }
        for document in facts.project().documents() {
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
                occurrences.push(Occurrence {
                    view: UsesReferenceView {
                        specification,
                        site: UsesReferenceSite::ReusableWorkflowCall { job },
                    },
                    scope: Scope {
                        document,
                        owner: ScopeOwner::Job { workflow, job },
                        alias_uses: &job.alias_uses,
                    },
                    inherited: NothingInherited,
                    preceding: NothingPrecedes,
                    callee: NotACallSite,
                    called_through: Vec::new(),
                });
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
