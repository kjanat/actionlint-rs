use actionlint_diagnostic::{
    Diagnostic, DiagnosticWording, Fix, FixApplicability, Location, TextEdit,
};
use actionlint_rule_api::RuleDeclaration;
use actionlint_source_text::{ByteOffset, SourceText, Span};
use actionlint_workflow_model::AliasUseSite;

use crate::bindings::actionlint::plugin::types::{self, Report};
use crate::failures::PluginContractViolation;

fn document_length(source: &SourceText) -> u32 {
    source.full_span().end().to_u32()
}

fn span_in(source: &SourceText, span: types::Span) -> Result<Span, PluginContractViolation> {
    Span::new(ByteOffset::new(span.start), ByteOffset::new(span.end))
        .filter(|candidate| source.slice(*candidate).is_some())
        .ok_or(PluginContractViolation::SpanOutsideDocument {
            start: span.start,
            end: span.end,
            document_length: document_length(source),
        })
}

fn fix_applicability(applicability: types::FixApplicability) -> FixApplicability {
    match applicability {
        types::FixApplicability::Safe => FixApplicability::Safe,
        types::FixApplicability::NeedsReview => FixApplicability::NeedsReview,
    }
}

fn fix_in(source: &SourceText, fix: types::Fix) -> Result<Fix, PluginContractViolation> {
    let edits = fix
        .edits
        .into_iter()
        .map(|edit| {
            span_in(source, edit.span).map(|span| TextEdit {
                location: Location {
                    source: source.id(),
                    span,
                },
                replacement: edit.replacement,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Fix::new(fix.title, fix_applicability(fix.applicability), edits)
        .map_err(PluginContractViolation::InvalidFix)
}

pub fn diagnostics_from_reports(
    rule: &RuleDeclaration,
    source: &SourceText,
    alias_uses: &[AliasUseSite],
    reports: Vec<Report>,
) -> Result<Vec<Diagnostic>, PluginContractViolation> {
    let location = |span| Location {
        source: source.id(),
        span,
    };
    reports
        .into_iter()
        .map(|report| {
            let declared = rule.declared_code(&report.code).ok_or_else(|| {
                PluginContractViolation::UndeclaredCode {
                    code: report.code.clone(),
                }
            })?;
            let origin = span_in(source, report.origin)?;
            let mut through = report
                .reported_through
                .into_iter()
                .map(|span| span_in(source, span))
                .collect::<Result<Vec<_>, _>>()?;
            through.extend(
                alias_uses
                    .iter()
                    .filter(|site| site.anchored_node.contains_span(origin))
                    .map(|site| site.alias),
            );
            through.sort_unstable();
            through.dedup();
            let fixes = report
                .fixes
                .into_iter()
                .map(|fix| fix_in(source, fix))
                .collect::<Result<Vec<_>, _>>()?;
            let wording = DiagnosticWording::stating(report.message);
            let diagnostic = Diagnostic::new(
                rule.id().clone(),
                declared.code.clone(),
                declared.default_severity,
                location(origin),
                match report.help {
                    Some(help) => wording.with_help(help),
                    None => wording,
                },
            );
            let diagnostic = through.into_iter().fold(diagnostic, |diagnostic, span| {
                diagnostic.with_reported_through(location(span))
            });
            Ok(fixes.into_iter().fold(diagnostic, Diagnostic::with_fix))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use actionlint_diagnostic::{DiagnosticCode, InvalidFix, RuleId, RuleNamespace, Severity};
    use actionlint_rule_api::{DeclaredCode, GithubRunEffect};
    use actionlint_source_text::SourceId;

    use super::*;

    fn source() -> SourceText {
        SourceText::new(SourceId::new(3), "ci.yml", "on: push # é\n").unwrap()
    }

    fn declaration() -> RuleDeclaration {
        RuleDeclaration::new(
            RuleId::in_namespace(
                &RuleNamespace::new("example").unwrap(),
                &RuleId::new("rule").unwrap(),
            ),
            "described",
            "DocumentFile",
            vec![DeclaredCode {
                code: DiagnosticCode::new("declared").unwrap(),
                default_severity: Severity::Warning,
                effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
            }],
        )
        .unwrap()
    }

    fn plugin_span(start: u32, end: u32) -> types::Span {
        types::Span { start, end }
    }

    fn span(start: u32, end: u32) -> Span {
        Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap()
    }

    fn report(code: &str, origin: types::Span) -> Report {
        Report {
            code: code.to_owned(),
            origin,
            reported_through: Vec::new(),
            message: "message".to_owned(),
            help: None,
            fixes: Vec::new(),
        }
    }

    #[test]
    fn a_report_becomes_a_namespaced_diagnostic_with_its_declared_severity_fixes_and_alias_sites() {
        let source = source();
        let alias_uses = [
            AliasUseSite {
                alias: span(9, 10),
                anchored_node: span(0, 8),
            },
            AliasUseSite {
                alias: span(10, 11),
                anchored_node: span(4, 5),
            },
        ];
        let mut with_everything = report("declared", plugin_span(0, 2));
        with_everything.help = Some("help".to_owned());
        with_everything.reported_through = vec![plugin_span(4, 8)];
        with_everything.fixes = vec![types::Fix {
            title: "Rename".to_owned(),
            applicability: types::FixApplicability::NeedsReview,
            edits: vec![types::TextEdit {
                span: plugin_span(0, 2),
                replacement: "name".to_owned(),
            }],
        }];
        let mut safe = report("declared", plugin_span(4, 8));
        safe.fixes = vec![types::Fix {
            title: "Insert".to_owned(),
            applicability: types::FixApplicability::Safe,
            edits: vec![types::TextEdit {
                span: plugin_span(8, 8),
                replacement: "!".to_owned(),
            }],
        }];
        let diagnostics = diagnostics_from_reports(
            &declaration(),
            &source,
            &alias_uses,
            vec![with_everything, safe],
        )
        .unwrap();
        let first = &diagnostics[0];
        assert_eq!(first.rule().as_str(), "example:rule");
        assert_eq!(first.code().as_str(), "declared");
        assert_eq!(first.severity(), Severity::Warning);
        assert_eq!(first.message(), "message");
        assert_eq!(first.help(), Some("help"));
        assert_eq!(diagnostics[1].message(), "message");
        assert_eq!(diagnostics[1].help(), None);
        assert_eq!(first.origin().source, source.id());
        assert_eq!(first.origin().span, span(0, 2));
        let through: Vec<Span> = first
            .reported_through()
            .iter()
            .map(|location| location.span)
            .collect();
        assert_eq!(through, [span(4, 8), span(9, 10)]);
        assert_eq!(first.fixes()[0].title(), "Rename");
        assert_eq!(
            first.fixes()[0].applicability(),
            FixApplicability::NeedsReview
        );
        assert_eq!(first.fixes()[0].edits()[0].replacement, "name");
        assert_eq!(
            diagnostics[1].fixes()[0].applicability(),
            FixApplicability::Safe
        );
    }

    #[test]
    fn a_report_that_breaks_the_contract_is_a_typed_violation() {
        let source = source();
        let convert = |report| diagnostics_from_reports(&declaration(), &source, &[], vec![report]);
        assert_eq!(
            convert(report("other", plugin_span(0, 1))),
            Err(PluginContractViolation::UndeclaredCode {
                code: "other".to_owned()
            })
        );
        let outside = PluginContractViolation::SpanOutsideDocument {
            start: 0,
            end: 99,
            document_length: 14,
        };
        assert_eq!(
            convert(report("declared", plugin_span(0, 99))),
            Err(outside.clone())
        );
        assert_eq!(
            convert(report("declared", plugin_span(5, 1))),
            Err(PluginContractViolation::SpanOutsideDocument {
                start: 5,
                end: 1,
                document_length: 14,
            })
        );
        assert_eq!(
            convert(report("declared", plugin_span(0, 12))),
            Err(PluginContractViolation::SpanOutsideDocument {
                start: 0,
                end: 12,
                document_length: 14,
            })
        );
        let mut through_outside = report("declared", plugin_span(0, 1));
        through_outside.reported_through = vec![plugin_span(0, 99)];
        assert_eq!(convert(through_outside), Err(outside.clone()));
        let mut edit_outside = report("declared", plugin_span(0, 1));
        edit_outside.fixes = vec![types::Fix {
            title: "Outside".to_owned(),
            applicability: types::FixApplicability::Safe,
            edits: vec![types::TextEdit {
                span: plugin_span(0, 99),
                replacement: String::new(),
            }],
        }];
        assert_eq!(convert(edit_outside), Err(outside));
        let mut no_edits = report("declared", plugin_span(0, 1));
        no_edits.fixes = vec![types::Fix {
            title: "Empty".to_owned(),
            applicability: types::FixApplicability::Safe,
            edits: Vec::new(),
        }];
        assert_eq!(
            convert(no_edits),
            Err(PluginContractViolation::InvalidFix(InvalidFix::NoEdits))
        );
    }
}
