use actionlint::diagnostic::Blocking;
use actionlint::project_model::EvaluationPoint;
use lsp_types::DiagnosticSeverity;

use crate::editor_features::hover_content::{HoverBlock, HoverInline, paragraph, text};
use crate::protocol::published_diagnostics::{
    FindingGithubVerdict, FixPreference, PublishedDiagnostic, PublishedValidity,
};

fn severity_word(severity: Option<DiagnosticSeverity>) -> &'static str {
    match severity {
        Some(DiagnosticSeverity::ERROR) => "error",
        Some(DiagnosticSeverity::WARNING) => "warning",
        Some(DiagnosticSeverity::HINT) => "hint",
        Some(_) | None => "information",
    }
}

fn evaluation_point_words(point: Option<EvaluationPoint>) -> &'static str {
    match point {
        None => "GitHub accepts this text",
        Some(EvaluationPoint::WorkflowLoad) => {
            "GitHub rejects the workflow file, or fails the run at startup"
        }
        Some(EvaluationPoint::ActionLoadAtTheUsingStep) => {
            "the runner fails the step that uses the action when it loads the action"
        }
        Some(EvaluationPoint::JobSetUp) => "the runner fails the job while it sets it up",
        Some(EvaluationPoint::StepEnvironmentOrCondition) => {
            "the runner fails the step while it evaluates its env or if"
        }
        Some(EvaluationPoint::StepRun) => "the runner fails the step",
    }
}

fn github_verdict(verdict: FindingGithubVerdict) -> HoverBlock {
    let condition = match (verdict.evaluation_point, verdict.blocking) {
        (Some(_), Blocking::ReportedWithoutBlocking) => {
            ", when every call that reaches it runs and fails"
        }
        (Some(_), Blocking::BlocksTheCheck) | (None, _) => "",
    };
    paragraph(vec![text(format!(
        "On GitHub: {}{condition}.",
        evaluation_point_words(verdict.evaluation_point)
    ))])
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
    blocks.push(github_verdict(published.github_verdict));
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
    use crate::editor_features::hover_content::{HoverTextFormat, rendered_hover};

    #[test]
    fn the_github_verdict_states_where_github_fails_on_the_finding() {
        let verdict = |evaluation_point, blocking| {
            rendered_hover(
                &[github_verdict(FindingGithubVerdict {
                    evaluation_point,
                    blocking,
                })],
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
                "On GitHub: GitHub accepts this text.",
                "On GitHub: GitHub rejects the workflow file, or fails the run at startup.",
                "On GitHub: the runner fails the step that uses the action when it loads the action.",
                "On GitHub: the runner fails the job while it sets it up.",
                "On GitHub: the runner fails the step while it evaluates its env or if.",
                "On GitHub: the runner fails the step.",
                "On GitHub: the runner fails the step, when every call that reaches it runs and fails.",
            ]
        );
    }
}
