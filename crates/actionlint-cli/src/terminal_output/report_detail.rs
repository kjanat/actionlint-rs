use actionlint_analysis::analysis_report::AnalysisReport;
use actionlint_diagnostics::Severity;

/// How much a report for a person shows. A structured report always holds everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReportDetail {
    #[default]
    ErrorsAndWarnings,
    InformationToo,
    InformationAndEveryNote,
}

pub fn analysis_shown_to_a_person(
    analysis: &AnalysisReport,
    detail: ReportDetail,
) -> AnalysisReport {
    let mut shown = analysis.clone();
    match detail {
        ReportDetail::InformationAndEveryNote => return shown,
        ReportDetail::InformationToo => {}
        ReportDetail::ErrorsAndWarnings => shown
            .diagnostics
            .retain(|diagnostic| diagnostic.severity() != Severity::Information),
    }
    shown.completeness = shown.completeness.without_notes_on_single_places();
    shown
}

#[cfg(test)]
mod tests {
    use actionlint_diagnostics::Completeness;
    use actionlint_diagnostics::Diagnostic;
    use actionlint_diagnostics::DiagnosticCode;
    use actionlint_diagnostics::Location;
    use actionlint_diagnostics::RuleId;
    use actionlint_diagnostics::UnevaluatedPlace;
    use actionlint_diagnostics::source_text::ByteOffset;
    use actionlint_diagnostics::source_text::SourceId;
    use actionlint_diagnostics::source_text::Span;

    use super::*;

    #[test]
    fn the_default_shows_errors_warnings_and_whole_pieces_left_unchecked() {
        let place = Location {
            source: SourceId::new(0),
            span: Span::new(ByteOffset::new(0), ByteOffset::new(2)).unwrap(),
        };
        let rule_id = || RuleId::new("sample-rule").unwrap();
        let analysis = AnalysisReport::new(
            Completeness::incomplete("the action could not be downloaded")
                .combined_with(Completeness::incomplete_for_rules_at(
                    "no plugin reads this script",
                    &[rule_id()],
                    place,
                ))
                .with_unevaluated_place(UnevaluatedPlace {
                    rule: rule_id(),
                    explanation: "cannot check this value".to_owned(),
                    document: "ci.yml".to_owned(),
                    location: place,
                }),
        )
        .with_diagnostics(
            [Severity::Error, Severity::Warning, Severity::Information]
                .map(|severity| {
                    Diagnostic::new(
                        rule_id(),
                        DiagnosticCode::new("sample-code").unwrap(),
                        severity,
                        place,
                        "a finding",
                    )
                })
                .to_vec(),
        );
        let shown = |detail| {
            let shown = analysis_shown_to_a_person(&analysis, detail);
            (
                shown
                    .diagnostics
                    .iter()
                    .map(|diagnostic| diagnostic.severity())
                    .collect::<Vec<_>>(),
                shown.completeness.reasons_for_incompleteness(),
            )
        };
        let whole_piece = "the action could not be downloaded".to_owned();
        let every_severity = vec![Severity::Error, Severity::Warning, Severity::Information];
        similar_asserts::assert_eq!(
            actual: shown(ReportDetail::default()),
            expected: (vec![Severity::Error, Severity::Warning], vec![whole_piece.clone()]),
        );
        similar_asserts::assert_eq!(
            actual: shown(ReportDetail::InformationToo),
            expected: (every_severity.clone(), vec![whole_piece.clone()]),
        );
        similar_asserts::assert_eq!(
            actual: shown(ReportDetail::InformationAndEveryNote),
            expected: (
                every_severity,
                vec![
                    whole_piece,
                    "no plugin reads this script".to_owned(),
                    "rule sample-rule cannot check this value in ci.yml".to_owned(),
                ],
            ),
        );
    }
}
