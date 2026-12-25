use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::analysis_report::AnalysisReport;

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
