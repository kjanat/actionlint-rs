use lsp_types::DiagnosticSeverity;

use crate::hover_content::{HoverBlock, HoverInline, paragraph, text};
use crate::published_diagnostics::{FixPreference, PublishedDiagnostic, PublishedValidity};
use crate::rule_code_catalogue::{CataloguedRuleCode, RuleCodeCatalogue};

fn severity_word(severity: Option<DiagnosticSeverity>) -> &'static str {
    match severity {
        Some(DiagnosticSeverity::ERROR) => "error",
        Some(DiagnosticSeverity::WARNING) => "warning",
        Some(DiagnosticSeverity::HINT) => "hint",
        Some(_) | None => "information",
    }
}

fn effect_on_github(catalogued: &CataloguedRuleCode) -> HoverBlock {
    paragraph(vec![text(format!(
        "On GitHub: {}.",
        catalogued.effect_on_github_run
    ))])
}

pub fn finding_hover_blocks(
    published: &PublishedDiagnostic,
    catalogue: &RuleCodeCatalogue,
) -> Vec<HoverBlock> {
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
    blocks.extend(
        catalogue
            .code(&published.rule, &published.code)
            .as_ref()
            .map(effect_on_github),
    );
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
    use crate::hover_content::{HoverTextFormat, rendered_hover};

    #[test]
    fn the_effect_on_github_states_what_a_finding_does_to_the_run() {
        let catalogued = CataloguedRuleCode {
            effect_on_github_run: "the run fails at load or startup",
            reported_text: None,
        };
        similar_asserts::assert_eq!(
            actual: rendered_hover(&[effect_on_github(&catalogued)], HoverTextFormat::PlainText),
            expected: "On GitHub: the run fails at load or startup."
        );
    }
}
