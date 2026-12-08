use std::collections::BTreeMap;

use actionlint_project_model::{ProjectDocument, StepReference};
use actionlint_semantic_facts::{
    ConditionOccurrence, ExpressionOccurrence, ExpressionOwner, SemanticFacts,
};

use crate::context::{Scope, ScopeOwner};
use crate::subject::{NotACallSite, NothingInherited, NothingPrecedes, Occurrence, Subject};
use crate::subjects::step_context::{StepSettings, step_settings};

pub struct Expression;

#[derive(Debug, Clone, PartialEq)]
pub enum ExpressionSettings<'project> {
    InsideStep(StepSettings<'project>),
    OutsideSteps,
}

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
    type Inherited<'project> = ExpressionSettings<'project>;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "Expression";
    const OCCURS_IN: &'static str = "each ${{ }} expression in a workflow or an action manifest";

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>> {
        let mut settings_of_steps: BTreeMap<StepReference, StepSettings<'project>> =
            BTreeMap::new();
        facts
            .expression_occurrences()
            .iter()
            .map(|occurrence| Occurrence {
                scope: expression_scope(occurrence.document, occurrence.owner),
                view: occurrence.clone(),
                inherited: match occurrence.owner {
                    ExpressionOwner::Step(site) => ExpressionSettings::InsideStep(
                        settings_of_steps
                            .entry(site.reference())
                            .or_insert_with(|| step_settings(facts, &site))
                            .clone(),
                    ),
                    ExpressionOwner::Workflow { .. }
                    | ExpressionOwner::Job { .. }
                    | ExpressionOwner::ActionManifest { .. } => ExpressionSettings::OutsideSteps,
                },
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
