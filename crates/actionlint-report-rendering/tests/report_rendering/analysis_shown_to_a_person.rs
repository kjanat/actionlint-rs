use actionlint_diagnostic::{Completeness, RuleId, Severity, UnevaluatedPlace};
use actionlint_report_rendering::{ReportDetail, analysis_shown_to_a_person};
use actionlint_rule_analysis::analysis_report::AnalysisReport;

use crate::{ProjectWithOneSourceFile, finding};

#[test]
fn the_default_shows_errors_warnings_and_whole_pieces_left_unchecked() {
    let workflow = ProjectWithOneSourceFile::named("ci.yml", "on: push\n");
    let place = workflow.location_of("on: ", "push");
    let rule = RuleId::new("sample-rule").unwrap();
    let analysis = AnalysisReport::new(
        Completeness::incomplete("the action could not be downloaded")
            .combined_with(Completeness::incomplete_for_rules_at(
                "no plugin reads this script",
                std::slice::from_ref(&rule),
                place,
            ))
            .with_unevaluated_place(UnevaluatedPlace {
                rule,
                explanation: "cannot check this value".to_owned(),
                document: "ci.yml".to_owned(),
                location: place,
            }),
    )
    .with_diagnostics(
        [Severity::Error, Severity::Warning, Severity::Information]
            .map(|severity| finding(severity, "sample-code", place, "a finding"))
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
