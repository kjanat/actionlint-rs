use actionlint_semantic::CallChainOutcome;
use actionlint_semantic::EvaluationPoint;
use lsp_types::DiagnosticSeverity;

use crate::protocol::published::FixPreference;
use crate::protocol::published::PublishedDiagnostic;
use crate::protocol::published::PublishedValidity;
use actionlint::editor_features::hover_content::HoverBlock;
use actionlint::editor_features::hover_content::HoverInline;
use actionlint::editor_features::hover_content::paragraph;
use actionlint::editor_features::hover_content::text;
use actionlint_linter::report::GithubFailure;

fn severity_word(severity: Option<DiagnosticSeverity>) -> &'static str {
    match severity {
        Some(DiagnosticSeverity::ERROR) => "error",
        Some(DiagnosticSeverity::WARNING) => "warning",
        Some(DiagnosticSeverity::HINT) => "hint",
        Some(_) | None => "information",
    }
}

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

pub fn finding_hover_blocks(published: &PublishedDiagnostic) -> Vec<HoverBlock> {
    let mut blocks = vec![
        paragraph(vec![
            HoverInline::Strong(format!("{}/{}", published.rule, published.code)),
            text(format!(
                " ({})",
                severity_word(published.diagnostic.severity)
            )),
        ]),
        paragraph(vec![text(published.statement.as_str())]),
    ];
    if let Some(help) = &published.help {
        blocks.push(paragraph(vec![text(help.as_str())]));
    }
    blocks.extend(github_verdict(published.github_verdict));
    for fix in published
        .fixes
        .iter()
        .filter(|fix| fix.validity == PublishedValidity::MatchesCurrentText)
    {
        let label = match fix.preferred {
            FixPreference::PreferredSafeFix => "Quick fix: ",
            FixPreference::NeedsReview => "Quick fix that needs review: ",
        };
        blocks.push(paragraph(vec![text(label), text(fix.title.as_str())]));
    }
    blocks.push(paragraph(vec![
        HoverInline::Code(format!("actionlint rules explain {}", published.rule)),
        text(" explains the rule and lists its codes."),
    ]));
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
