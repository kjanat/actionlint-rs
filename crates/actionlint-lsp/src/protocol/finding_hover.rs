use actionlint_diagnostics::Blocking;
use actionlint_project_model::EvaluationPoint;
use lsp_types::DiagnosticSeverity;

use crate::protocol::published_diagnostics::FindingGithubVerdict;
use crate::protocol::published_diagnostics::FixPreference;
use crate::protocol::published_diagnostics::PublishedDiagnostic;
use crate::protocol::published_diagnostics::PublishedValidity;
use actionlint::editor_features::hover_content::HoverBlock;
use actionlint::editor_features::hover_content::HoverInline;
use actionlint::editor_features::hover_content::paragraph;
use actionlint::editor_features::hover_content::text;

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

fn github_verdict(verdict: FindingGithubVerdict) -> Option<HoverBlock> {
    let failure = what_fails_there(verdict.evaluation_point?);
    let sentence = match verdict.blocking {
        Blocking::BlocksTheCheck => {
            let mut sentence = failure.to_owned();
            sentence[..1].make_ascii_uppercase();
            sentence
        }
        Blocking::ReportedWithoutBlocking => format!("If a run gets here, {failure}"),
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
        .filter(|fix| fix.validity == PublishedValidity::MatchesTheCurrentText)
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
    use actionlint::editor_features::hover_content::rendered_hover;

    #[test]
    fn the_github_verdict_states_where_github_fails_on_the_finding() {
        let verdict = |evaluation_point, blocking| {
            rendered_hover(
                &Vec::from_iter(github_verdict(FindingGithubVerdict {
                    evaluation_point,
                    blocking,
                })),
                HoverTextFormat::PlainText,
            )
        };
        similar_asserts::assert_eq!(
            actual: [
                verdict(None, Blocking::BlocksTheCheck),
                verdict(Some(EvaluationPoint::WorkflowLoad), Blocking::BlocksTheCheck),
                verdict(
                    Some(EvaluationPoint::ActionLoadAtTheUsingStep),
                    Blocking::BlocksTheCheck
                ),
                verdict(Some(EvaluationPoint::JobSetUp), Blocking::BlocksTheCheck),
                verdict(
                    Some(EvaluationPoint::StepEnvironmentOrCondition),
                    Blocking::BlocksTheCheck
                ),
                verdict(Some(EvaluationPoint::StepRun), Blocking::BlocksTheCheck),
                verdict(
                    Some(EvaluationPoint::StepRun),
                    Blocking::ReportedWithoutBlocking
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
            ]
        );
    }
}
