use lsp_types::DiagnosticSeverity;

use crate::hover_content::{HoverBlock, HoverInline, paragraph, text};
use crate::published_diagnostics::{FixPreference, PublishedDiagnostic, PublishedValidity};
use crate::rule_code_catalogue::{CataloguedRuleCode, RuleCodeCatalogue};
use crate::rule_explanation::RuleCodeEvidence;

fn severity_word(severity: Option<DiagnosticSeverity>) -> &'static str {
    match severity {
        Some(DiagnosticSeverity::ERROR) => "error",
        Some(DiagnosticSeverity::WARNING) => "warning",
        Some(DiagnosticSeverity::HINT) => "hint",
        Some(_) | None => "information",
    }
}

fn evidence_inlines(evidence: &RuleCodeEvidence) -> Vec<HoverInline> {
    match evidence {
        RuleCodeEvidence::MeasuredOnGithub {
            file,
            run,
            outcome,
            github_message,
        } => {
            let mut inlines = vec![
                HoverInline::Link {
                    text: (*outcome).to_owned(),
                    target: run.clone(),
                },
                text(" ("),
                HoverInline::Link {
                    text: "probe file".to_owned(),
                    target: file.clone(),
                },
                text(")"),
            ];
            if let Some(message) = github_message {
                inlines.push(text(format!(": GitHub said \"{message}\"")));
            }
            inlines
        }
        RuleCodeEvidence::SourceLine { source, permalink } => vec![HoverInline::Link {
            text: (*source).to_owned(),
            target: permalink.clone(),
        }],
        RuleCodeEvidence::DeclaredByPlugin => vec![text("declared by its plugin")],
    }
}

fn effect_on_github(catalogued: &CataloguedRuleCode) -> HoverBlock {
    let mut inlines = vec![text(format!(
        "On GitHub: {}.",
        catalogued.effect_on_github_run
    ))];
    for (index, evidence) in catalogued.evidence.iter().enumerate() {
        inlines.push(text(if index == 0 { " Evidence: " } else { "; " }));
        inlines.extend(evidence_inlines(evidence));
    }
    paragraph(inlines)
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
    fn a_measurement_links_its_run_and_probe_file_and_quotes_github() {
        let evidence = [
            RuleCodeEvidence::MeasuredOnGithub {
                file: "https://github.com/o/lab/blob/0/probe.yml".to_owned(),
                run: "https://github.com/o/lab/actions/runs/7".to_owned(),
                outcome: "GitHub rejected the workflow file at load",
                github_message: Some("Unexpected value 'x'"),
            },
            RuleCodeEvidence::DeclaredByPlugin,
        ];
        let blocks: Vec<HoverBlock> = evidence
            .iter()
            .map(|evidence| paragraph(evidence_inlines(evidence)))
            .collect();
        similar_asserts::assert_eq!(
            actual: rendered_hover(&blocks, HoverTextFormat::Markdown),
            expected: concat!(
                "[GitHub rejected the workflow file at load](https://github.com/o/lab/actions/runs/7)",
                " \\([probe file](https://github.com/o/lab/blob/0/probe.yml)\\)",
                "\\: GitHub said \\\"Unexpected value \\'x\\'\\\"\n",
                "\n",
                "declared by its plugin",
            )
        );
    }

    #[test]
    fn the_effect_on_github_lists_each_piece_of_evidence() {
        let catalogued = CataloguedRuleCode {
            effect_on_github_run: "the run fails at load or startup",
            evidence: vec![
                RuleCodeEvidence::SourceLine {
                    source: "the runner source",
                    permalink: "https://github.com/actions/runner/blob/0/a.cs#L1".to_owned(),
                },
                RuleCodeEvidence::SourceLine {
                    source: "the workflow schema",
                    permalink: "https://github.com/actions/languageservices/blob/0/b.json#L2"
                        .to_owned(),
                },
            ],
            reported_text_tags: &[],
        };
        similar_asserts::assert_eq!(
            actual: rendered_hover(&[effect_on_github(&catalogued)], HoverTextFormat::PlainText),
            expected: concat!(
                "On GitHub: the run fails at load or startup.",
                " Evidence: the runner source (https://github.com/actions/runner/blob/0/a.cs#L1);",
                " the workflow schema (https://github.com/actions/languageservices/blob/0/b.json#L2)",
            )
        );
    }
}
