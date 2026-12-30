use actionlint_semantic::CallChainOutcome;
use actionlint_semantic::EvaluationPoint;
use lsp_types::DiagnosticRelatedInformation;

use crate::protocol::published::PublishedDiagnostic;
use crate::protocol::published::PublishedValidity;
use actionlint::editor_features::hover_content::HoverBlock;
use actionlint::editor_features::hover_content::HoverInline;
use actionlint::editor_features::hover_content::paragraph;
use actionlint::editor_features::hover_content::text;
use actionlint_diagnostics::FixApplicability;
use actionlint_linter::report::GithubFailure;

fn what_fails_there(point: EvaluationPoint) -> &'static str {
    match point {
        EvaluationPoint::WorkflowLoad => "the run fails before any job starts",
        EvaluationPoint::ActionLoadAtTheUsingStep => {
            "the step fails when the runner loads this action"
        }
        EvaluationPoint::JobSetUp => "the job fails before its first step",
        EvaluationPoint::StepEnvironmentOrCondition => {
            "the step fails while the runner evaluates its env or if"
        }
        EvaluationPoint::StepRun => "the step fails",
    }
}

fn github_verdict(verdict: Option<GithubFailure>) -> Option<HoverBlock> {
    let verdict = verdict?;
    let failure = what_fails_there(verdict.point);
    let sentence = match verdict.outcome {
        None | Some(CallChainOutcome::EveryCallInTheChainRuns) => {
            let mut sentence = failure.to_owned();
            sentence[..1].make_ascii_uppercase();
            sentence
        }
        Some(CallChainOutcome::CallDependsOnConditionDecidedAtRuntime) => {
            format!("If a run gets here, {failure}")
        }
        Some(
            CallChainOutcome::FailureToleratedByContinueOnErrorOfStep
            | CallChainOutcome::FailureToleratedByContinueOnErrorOfJob,
        ) => format!("If a run gets here, {failure}, but continue-on-error keeps the run going"),
        Some(CallChainOutcome::CallSkippedByConstantCondition) => return None,
    };
    Some(paragraph(vec![text(format!("{sentence}."))]))
}

pub fn finding_hover_blocks(
    published: &PublishedDiagnostic,
    related: Option<&DiagnosticRelatedInformation>,
) -> Vec<HoverBlock> {
    let mut blocks = Vec::new();
    if let Some(info) = related {
        let location = &info.location;
        blocks.push(paragraph(vec![
            text("Related location: "),
            HoverInline::Code(format!(
                "{}:{}",
                location.uri.path().as_str(),
                location.range.start.line + 1
            )),
        ]));
    }
    blocks.extend(github_verdict(published.github_verdict));
    for fix in published
        .fixes
        .iter()
        .filter(|fix| fix.validity == PublishedValidity::MatchesCurrentText)
    {
        let label = match fix.applicability {
            FixApplicability::Safe => "Quick fix: ",
            FixApplicability::NeedsReview => "Suggested fix: ",
            FixApplicability::RequiresChoice => continue,
        };
        blocks.push(paragraph(vec![text(label), text(fix.title.as_str())]));
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;
    use actionlint::editor_features::hover_content::HoverTextFormat;
    use actionlint::editor_features::hover_content::render_hover;

    #[test]
    fn github_verdict_states_where_github_fails_on_finding() {
        let verdict = |evaluation_point: Option<EvaluationPoint>, outcome| {
            render_hover(
                &Vec::from_iter(github_verdict(
                    evaluation_point.map(|point| GithubFailure { point, outcome }),
                )),
                HoverTextFormat::PlainText,
            )
        };
        similar_asserts::assert_eq!(
            actual: [
                verdict(None, None),
                verdict(Some(EvaluationPoint::WorkflowLoad), None),
                verdict(
                    Some(EvaluationPoint::ActionLoadAtTheUsingStep),
                    None
                ),
                verdict(Some(EvaluationPoint::JobSetUp), None),
                verdict(
                    Some(EvaluationPoint::StepEnvironmentOrCondition),
                    None
                ),
                verdict(Some(EvaluationPoint::StepRun), None),
                verdict(
                    Some(EvaluationPoint::StepRun),
                    Some(CallChainOutcome::CallDependsOnConditionDecidedAtRuntime)
                ),
                verdict(
                    Some(EvaluationPoint::StepRun),
                    Some(CallChainOutcome::FailureToleratedByContinueOnErrorOfStep)
                ),
                verdict(
                    Some(EvaluationPoint::JobSetUp),
                    Some(CallChainOutcome::FailureToleratedByContinueOnErrorOfJob)
                ),
                verdict(
                    Some(EvaluationPoint::StepRun),
                    Some(CallChainOutcome::CallSkippedByConstantCondition)
                ),
            ],
            expected: [
                "",
                "The run fails before any job starts.",
                "The step fails when the runner loads this action.",
                "The job fails before its first step.",
                "The step fails while the runner evaluates its env or if.",
                "The step fails.",
                "If a run gets here, the step fails.",
                "If a run gets here, the step fails, but continue-on-error keeps the run going.",
                "If a run gets here, the job fails before its first step, but continue-on-error keeps the run going.",
                "",
            ]
        );
    }
}
