use actionlint_project_model::ProjectDocument;
use actionlint_semantic_facts::{
    ConditionOccurrence, ExpressionOccurrence, ExpressionOwner, SemanticFacts,
};

use crate::context::{Scope, ScopeOwner};
use crate::subject::{NotACallSite, NothingInherited, NothingPrecedes, Occurrence, Subject};

pub struct Expression;

pub struct Condition;

fn expression_scope<'project>(
    document: &'project ProjectDocument,
    owner: ExpressionOwner<'project>,
) -> Scope<'project> {
    let (owner, alias_uses): (ScopeOwner<'project>, &'project [_]) = match owner {
        ExpressionOwner::Workflow { workflow } => {
            (ScopeOwner::Workflow { workflow }, &workflow.alias_uses)
        }
        ExpressionOwner::Job { workflow, job } => {
            (ScopeOwner::Job { workflow, job }, &job.alias_uses)
        }
        ExpressionOwner::Step(site) => (ScopeOwner::Steps(site.owner), &site.step.alias_uses),
        ExpressionOwner::ActionManifest { manifest } => (
            ScopeOwner::ActionManifest { manifest },
            &manifest.alias_uses,
        ),
    };
    Scope {
        document,
        owner,
        alias_uses,
    }
}

impl Subject for Expression {
    type View<'project> = ExpressionOccurrence<'project>;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "Expression";
    const OCCURS_IN: &'static str = "each ${{ }} expression in a workflow or an action manifest";

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>> {
        facts
            .expression_occurrences()
            .iter()
            .map(|occurrence| Occurrence {
                scope: expression_scope(occurrence.document, occurrence.owner),
                view: occurrence.clone(),
                inherited: NothingInherited,
                preceding: NothingPrecedes,
                callee: NotACallSite,
            })
            .collect()
    }
}

impl Subject for Condition {
    type View<'project> = ConditionOccurrence<'project>;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "Condition";
    const OCCURS_IN: &'static str = "if: of a job and of a step, the snapshot condition of a job, and pre-if: and post-if: of an action manifest";

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>> {
        facts
            .condition_occurrences()
            .iter()
            .map(|occurrence| Occurrence {
                scope: expression_scope(occurrence.document, occurrence.owner),
                view: *occurrence,
                inherited: NothingInherited,
                preceding: NothingPrecedes,
                callee: NotACallSite,
            })
            .collect()
    }
}
