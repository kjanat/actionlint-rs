use actionlint_github_actions_expressions::syntax::Expression;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::UsesSpecification;

use crate::project::Project;
use crate::typed_expressions::expression_occurrences::ExpressionOccurrence;
use crate::unavailable_references::UnavailableReference;
use crate::uses_sites::UsesSiteId;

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
    let document = occurrence.document;
    let uses_behind_the_reads = occurrence
        .expression
        .expression
        .self_and_descendants_in_preorder()
        .filter_map(output_owner_read_by)
        .flat_map(|owner| -> Vec<&UsesSpecification> {
            match owner {
                OutputOwner::Step(name) => document
                    .steps_with_id(name)
                    .filter_map(|step| uses_of_step_named(step, name))
                    .collect(),
                OutputOwner::Job(name) => document
                    .jobs_with_id(name)
                    .filter_map(|job| uses_of_job_named(job, name))
                    .collect(),
            }
        });
    project.unavailable_references_of_sites(uses_behind_the_reads.flat_map(|uses| {
        [
            UsesSiteId::step(document.id(), uses),
            UsesSiteId::job(document.id(), uses),
        ]
    }))
}

fn uses_of_step_named<'project>(
    step: &'project Step,
    name: &str,
) -> Option<&'project UsesSpecification> {
    let StepExecution::UsesAction(uses_step) = &step.execution else {
        return None;
    };
    step.id
        .as_ref()
        .filter(|id| id.value.eq_ignore_ascii_case(name))?;
    uses_step.uses.as_ref()
}

fn uses_of_job_named<'project>(
    job: &'project Job,
    name: &str,
) -> Option<&'project UsesSpecification> {
    let JobKind::ReusableWorkflowCall(call) = &job.kind else {
        return None;
    };
    if !job.id.value.eq_ignore_ascii_case(name) {
        return None;
    }
    call.uses.as_ref()
}
