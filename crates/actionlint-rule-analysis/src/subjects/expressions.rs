use actionlint_project_model::ProjectDocument;
use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_project_model::typed_expressions::ConditionOccurrence;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_project_model::typed_expressions::ExpressionOwner;

use crate::rule_interface::NotACallSite;
use crate::rule_interface::NothingInherited;
use crate::rule_interface::NothingPrecedes;
use crate::rule_interface::Occurrence;
use crate::rule_interface::Scope;
use crate::rule_interface::ScopeOwner;
use crate::rule_interface::Subject;
use crate::subjects::earlier_step_environments::StepEnvironmentsOfJobs;
use crate::subjects::earlier_step_environments::StepsBeforeAnExpression;
use crate::subjects::step_context::StepSettings;
use crate::subjects::step_context::step_settings_per_invocation;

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
    type Preceding<'project> = StepsBeforeAnExpression<'project>;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "Expression";
    const OCCURS_IN: &'static str = "each ${{ }} expression in a workflow or an action manifest";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        let step_environments = StepEnvironmentsOfJobs::default();
        let mut occurrences = Vec::new();
        for occurrence in graph_and_expressions.expressions().expression_occurrences() {
            let settings = match occurrence.owner {
                ExpressionOwner::Step(site) => step_settings_per_invocation(call_graph, &site)
                    .into_iter()
                    .map(|(settings, called_through)| {
                        (ExpressionSettings::InsideStep(settings), called_through)
                    })
                    .collect(),
                ExpressionOwner::Workflow { .. }
                | ExpressionOwner::Job { .. }
                | ExpressionOwner::ActionManifest { .. } => {
                    vec![(ExpressionSettings::OutsideSteps, Vec::new())]
                }
            };
            let preceding = match &occurrence.owner {
                ExpressionOwner::Step(site) => step_environments.before(site),
                ExpressionOwner::Workflow { .. }
                | ExpressionOwner::Job { .. }
                | ExpressionOwner::ActionManifest { .. } => StepsBeforeAnExpression::NoStepsOfAJob,
            };
            for (inherited, called_through) in settings {
                occurrences.push(
                    Occurrence::new(
                        occurrence.clone(),
                        expression_scope(occurrence.document, occurrence.owner),
                        inherited,
                        preceding.clone(),
                        NotACallSite,
                    )
                    .with_called_through(called_through),
                );
            }
        }
        occurrences
    }
}

impl Subject for Condition {
    type View<'project> = ConditionOccurrence<'project>;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "Condition";
    const OCCURS_IN: &'static str = "if: of a job and of a step, the snapshot condition of a job, and pre-if: and post-if: of an action manifest";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        graph_and_expressions
            .expressions()
            .condition_occurrences()
            .iter()
            .map(|occurrence| {
                Occurrence::new(
                    *occurrence,
                    expression_scope(occurrence.document, occurrence.owner),
                    NothingInherited,
                    NothingPrecedes,
                    NotACallSite,
                )
            })
            .collect()
    }
}
