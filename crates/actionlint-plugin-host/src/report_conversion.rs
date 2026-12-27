use actionlint_analysis::external_rule_providers::PluginProtocolViolation;
use actionlint_analysis::rule_declarations::CodeDeclaration;
use actionlint_analysis::rule_declarations::RuleDeclaration;
use actionlint_analysis::rule_runner::ReportedFinding;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::Fix;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::TextEdit;
use actionlint_diagnostics::UnevaluatedPlace;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use actionlint_workflow_documents::model::AliasUseSite;

use crate::bindings::actionlint::plugin::types::Report;
use crate::bindings::actionlint::plugin::types::UnevaluatedSpan;
use crate::bindings::actionlint::plugin::types::{self};
use crate::host::severity_of;

fn document_length(source: &SourceText) -> u32 {
    source.full_span().end().to_u32()
}

fn span_in(source: &SourceText, span: types::Span) -> Result<Span, PluginProtocolViolation> {
    Span::new(ByteOffset::new(span.start), ByteOffset::new(span.end))
        .filter(|candidate| source.slice(*candidate).is_some())
        .ok_or(PluginProtocolViolation::SpanOutsideDocument {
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

fn fix_in(source: &SourceText, fix: types::Fix) -> Result<Fix, PluginProtocolViolation> {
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
        .map_err(PluginProtocolViolation::InvalidFix)
}

pub(crate) fn unevaluated_places_from(
    rule: &RuleDeclaration,
    source: &SourceText,
    skipped: Vec<UnevaluatedSpan>,
) -> Result<Vec<UnevaluatedPlace>, PluginProtocolViolation> {
    skipped
        .into_iter()
        .map(|skipped| {
            span_in(source, skipped.span).map(|span| UnevaluatedPlace {
                rule: rule.id().clone(),
                explanation: skipped.explanation,
                document: source.name().to_owned(),
                location: Location {
                    source: source.id(),
                    span,
                },
            })
        })
        .collect()
}

pub(crate) fn findings_from_reports<'scope>(
    rule: &RuleDeclaration,
    source: &SourceText,
    alias_uses: &'scope [AliasUseSite],
    reports: Vec<Report>,
) -> Result<Vec<ReportedFinding<'scope>>, PluginProtocolViolation> {
    let location = |span| Location {
        source: source.id(),
        span,
    };
    reports
        .into_iter()
        .map(|report| {
            let declared = rule.code_declaration(&report.code).ok_or_else(|| {
                PluginProtocolViolation::UndeclaredCode {
                    code: report.code.clone(),
                }
            })?;
            let severity = match (&declared, report.severity) {
                (CodeDeclaration::Fixed(fixed), None) => fixed.default_severity,
                (CodeDeclaration::InFamily { .. }, Some(severity)) => severity_of(severity),
                (CodeDeclaration::Fixed(_), Some(_)) => {
                    return Err(PluginProtocolViolation::SeverityForFixedCode {
                        code: report.code.clone(),
                    });
                }
                (CodeDeclaration::InFamily { .. }, None) => {
                    return Err(PluginProtocolViolation::FamilyCodeWithoutSeverity {
                        code: report.code.clone(),
                    });
                }
            };
            let origin = span_in(source, report.origin)?;
            let use_sites = report
                .reported_through
                .into_iter()
                .map(|span| span_in(source, span))
                .collect::<Result<Vec<_>, _>>()?;
            let fixes = report
                .fixes
                .into_iter()
                .map(|fix| fix_in(source, fix))
                .collect::<Result<Vec<_>, _>>()?;
            let wording = DiagnosticWording::stating(report.message);
            let diagnostic = Diagnostic::new(
                rule.id().clone(),
                declared.code().clone(),
                severity,
                location(origin),
                match report.help {
                    Some(help) => wording.with_help(help),
                    None => wording,
                },
            );
            Ok(ReportedFinding {
                diagnostic: fixes.into_iter().fold(diagnostic, Diagnostic::with_fix),
                use_sites,
                alias_uses,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use actionlint_analysis::rule_declarations::DeclaredCode;
    use actionlint_analysis::rule_declarations::DeclaredCodeFamily;
    use actionlint_analysis::rule_runner::MergedFindings;
    use actionlint_diagnostics::DiagnosticCode;
    use actionlint_diagnostics::InvalidFix;
    use actionlint_diagnostics::RuleId;
    use actionlint_diagnostics::RuleNamespace;
    use actionlint_diagnostics::Severity;
    use actionlint_diagnostics::source_text::SourceId;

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
            vec![DeclaredCode::new(
                DiagnosticCode::new("declared").unwrap(),
                Severity::Warning,
            )],
            vec![DeclaredCodeFamily {
                prefix: "PYI".to_owned(),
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
            severity: None,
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
        let mut merged = MergedFindings::default();
        findings_from_reports(
            &declaration(),
            &source,
            &alias_uses,
            vec![with_everything, safe],
        )
        .unwrap()
        .into_iter()
        .for_each(|finding| merged.add(finding));
        let diagnostics = merged.into_diagnostics();
        let first = &diagnostics[0];
        similar_asserts::assert_eq!(actual: first.rule().as_str(), expected: "example:rule");
        similar_asserts::assert_eq!(actual: first.code().as_str(), expected: "declared");
        similar_asserts::assert_eq!(actual: first.severity(), expected: Severity::Warning);
        similar_asserts::assert_eq!(actual: first.message(), expected: "message");
        similar_asserts::assert_eq!(actual: first.help(), expected: Some("help"));
        similar_asserts::assert_eq!(actual: diagnostics[1].message(), expected: "message");
        similar_asserts::assert_eq!(actual: diagnostics[1].help(), expected: None);
        similar_asserts::assert_eq!(actual: first.origin().source, expected: source.id());
        similar_asserts::assert_eq!(actual: first.origin().span, expected: span(0, 2));
        let through: Vec<Span> = first
            .reported_through()
            .iter()
            .map(|location| location.span)
            .collect();
        similar_asserts::assert_eq!(actual: through, expected: [span(4, 8), span(9, 10)]);
        similar_asserts::assert_eq!(actual: first.fixes()[0].title(), expected: "Rename");
        similar_asserts::assert_eq!(
            actual: first.fixes()[0].applicability(),
            expected: FixApplicability::NeedsReview
        );
        similar_asserts::assert_eq!(actual: first.fixes()[0].edits()[0].replacement, expected: "name");
        similar_asserts::assert_eq!(
            actual: diagnostics[1].fixes()[0].applicability(),
            expected: FixApplicability::Safe
        );
    }

    #[test]
    fn a_report_of_a_family_code_becomes_a_diagnostic_with_the_severity_of_the_report() {
        let source = source();
        let mut family_code = report("PYI044", plugin_span(0, 2));
        family_code.severity = Some(types::Severity::Error);
        let diagnostics =
            findings_from_reports(&declaration(), &source, &[], vec![family_code]).unwrap();
        let codes_and_severities: Vec<(&str, Severity)> = diagnostics
            .iter()
            .map(|finding| &finding.diagnostic)
            .map(|diagnostic| (diagnostic.code().as_str(), diagnostic.severity()))
            .collect();
        similar_asserts::assert_eq!(
            actual: codes_and_severities,
            expected: [("PYI044", Severity::Error)]
        );
    }

    #[test]
    fn an_unevaluated_span_becomes_an_unevaluated_place_of_the_rule_in_the_document() {
        let source = source();
        let notes = unevaluated_places_from(
            &declaration(),
            &source,
            vec![UnevaluatedSpan {
                span: plugin_span(0, 8),
                explanation: "cannot check this".to_owned(),
            }],
        )
        .unwrap();
        let summary: Vec<(&str, &str, &str, Option<&str>)> = notes
            .iter()
            .map(|note| {
                (
                    note.rule.as_str(),
                    note.explanation.as_str(),
                    note.document.as_str(),
                    source.slice(note.location.span),
                )
            })
            .collect();
        similar_asserts::assert_eq!(
            actual: summary,
            expected: [("example:rule", "cannot check this", "ci.yml", Some("on: push"))]
        );
        similar_asserts::assert_eq!(
            actual: unevaluated_places_from(
                &declaration(),
                &source,
                vec![UnevaluatedSpan {
                    span: plugin_span(0, 99),
                    explanation: "outside".to_owned(),
                }],
            ),
            expected: Err(PluginProtocolViolation::SpanOutsideDocument {
                start: 0,
                end: 99,
                document_length: 14,
            })
        );
    }

    #[test]
    fn a_report_that_breaks_the_plugin_protocol_is_a_typed_violation() {
        let source = source();
        let convert = |report| findings_from_reports(&declaration(), &source, &[], vec![report]);
        similar_asserts::assert_eq!(
            actual: convert(report("other", plugin_span(0, 1))),
            expected: Err(PluginProtocolViolation::UndeclaredCode {
                code: "other".to_owned()
            })
        );
        similar_asserts::assert_eq!(
            actual: convert(report("PYI", plugin_span(0, 1))),
            expected: Err(PluginProtocolViolation::UndeclaredCode {
                code: "PYI".to_owned()
            })
        );
        let mut fixed_code_with_severity = report("declared", plugin_span(0, 1));
        fixed_code_with_severity.severity = Some(types::Severity::Error);
        similar_asserts::assert_eq!(
            actual: convert(fixed_code_with_severity),
            expected: Err(PluginProtocolViolation::SeverityForFixedCode {
                code: "declared".to_owned()
            })
        );
        similar_asserts::assert_eq!(
            actual: convert(report("PYI044", plugin_span(0, 1))),
            expected: Err(PluginProtocolViolation::FamilyCodeWithoutSeverity {
                code: "PYI044".to_owned()
            })
        );
        let outside = PluginProtocolViolation::SpanOutsideDocument {
            start: 0,
            end: 99,
            document_length: 14,
        };
        similar_asserts::assert_eq!(
            actual: convert(report("declared", plugin_span(0, 99))),
            expected: Err(outside.clone())
        );
        similar_asserts::assert_eq!(
            actual: convert(report("declared", plugin_span(5, 1))),
            expected: Err(PluginProtocolViolation::SpanOutsideDocument {
                start: 5,
                end: 1,
                document_length: 14,
            })
        );
        similar_asserts::assert_eq!(
            actual: convert(report("declared", plugin_span(0, 12))),
            expected: Err(PluginProtocolViolation::SpanOutsideDocument {
                start: 0,
                end: 12,
                document_length: 14,
            })
        );
        let mut through_outside = report("declared", plugin_span(0, 1));
        through_outside.reported_through = vec![plugin_span(0, 99)];
        similar_asserts::assert_eq!(actual: convert(through_outside), expected: Err(outside.clone()));
        let mut edit_outside = report("declared", plugin_span(0, 1));
        edit_outside.fixes = vec![types::Fix {
            title: "Outside".to_owned(),
            applicability: types::FixApplicability::Safe,
            edits: vec![types::TextEdit {
                span: plugin_span(0, 99),
                replacement: String::new(),
            }],
        }];
        similar_asserts::assert_eq!(actual: convert(edit_outside), expected: Err(outside));
        let mut no_edits = report("declared", plugin_span(0, 1));
        no_edits.fixes = vec![types::Fix {
            title: "Empty".to_owned(),
            applicability: types::FixApplicability::Safe,
            edits: Vec::new(),
        }];
        similar_asserts::assert_eq!(
            actual: convert(no_edits),
            expected: Err(PluginProtocolViolation::InvalidFix(InvalidFix::NoEdits))
        );
    }
}
