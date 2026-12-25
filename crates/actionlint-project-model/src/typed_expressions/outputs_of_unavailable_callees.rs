use actionlint_github_actions_expressions::syntax::{Expression, ExpressionKind};
use actionlint_workflow_documents::model::{
    JobKind, StepExecution, UsesOccurrenceIndex, UsesSpecification, step_sequences_of,
    steps_in_sequence,
};

use crate::project::Project;
use crate::typed_expressions::expression_occurrences::ExpressionOccurrence;
use crate::unavailable_references::UnavailableReference;

enum OutputOwner<'expression> {
    Step(&'expression str),
    Job(&'expression str),
}

fn output_owner_read_by(expression: &Expression) -> Option<OutputOwner<'_>> {
    let (receiver, name) = match &expression.kind {
        ExpressionKind::PropertyDereference { receiver, property } => {
            (receiver, property.spelling.as_str())
        }
        ExpressionKind::IndexAccess { operand, index } => {
            let ExpressionKind::StringLiteral(name) = &index.kind else {
                return None;
            };
            (operand, name.as_str())
        }
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ContextAccess(_)
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => return None,
    };
    let ExpressionKind::ContextAccess(context) = &receiver.kind else {
        return None;
    };
    match context.case_insensitive_name().as_str() {
        "steps" => Some(OutputOwner::Step(name)),
        "needs" | "jobs" => Some(OutputOwner::Job(name)),
        _ => None,
    }
}

pub fn unavailable_references_behind_output_reads<'project>(
    project: &'project Project,
    occurrence: &ExpressionOccurrence<'project>,
) -> Vec<&'project UnavailableReference> {
    let owners: Vec<OutputOwner<'_>> = occurrence
        .expression
        .expression
        .self_and_descendants_in_preorder()
        .filter_map(output_owner_read_by)
        .collect();
    let step_uses = occurrence
        .document
        .model()
        .into_iter()
        .flat_map(step_sequences_of)
        .flat_map(|sequence| steps_in_sequence(sequence.items))
        .filter_map(|step| {
            let StepExecution::UsesAction(uses_step) = &step.execution else {
                return None;
            };
            let id = step.id.as_ref()?;
            let reads = owners.iter().any(|owner| {
                matches!(owner, OutputOwner::Step(name) if name.eq_ignore_ascii_case(&id.value))
            });
            reads.then_some(uses_step.uses.as_ref()?)
        });
    let job_uses = occurrence
        .document
        .workflow()
        .into_iter()
        .flat_map(|workflow| &workflow.jobs)
        .flat_map(|jobs| &jobs.jobs)
        .filter_map(|job| {
            let JobKind::ReusableWorkflowCall(call) = &job.kind else {
                return None;
            };
            let reads = owners.iter().any(|owner| {
                matches!(owner, OutputOwner::Job(name) if name.eq_ignore_ascii_case(&job.id.value))
            });
            reads.then_some(call.uses.as_ref()?)
        });
    let occurrences: Vec<UsesOccurrenceIndex> = step_uses
        .chain(job_uses)
        .map(|uses: &UsesSpecification| uses.occurrence)
        .collect();
    project
        .unavailable_references()
        .iter()
        .filter(|unavailable| {
            unavailable.site.document == occurrence.document.id()
                && occurrences.contains(&unavailable.site.occurrence)
        })
        .collect()
}
