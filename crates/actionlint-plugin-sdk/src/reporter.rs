use actionlint_diagnostic::DiagnosticWording;

use crate::bindings::actionlint::plugin::types::{Fix, Report, Span};
use crate::rule::RuleCode;

#[derive(Debug, Default)]
pub struct Reporter {
    reports: Vec<Report>,
}

impl Reporter {
    pub fn report(
        &mut self,
        code: &'static RuleCode,
        span: Span,
        wording: impl Into<DiagnosticWording>,
    ) {
        self.report_with_fixes(code, span, wording, Vec::new());
    }

    pub fn report_with_fixes(
        &mut self,
        code: &'static RuleCode,
        span: Span,
        wording: impl Into<DiagnosticWording>,
        fixes: Vec<Fix>,
    ) {
        let wording = wording.into();
        self.reports.push(Report {
            code: code.name.to_owned(),
            origin: span,
            reported_through: Vec::new(),
            message: wording.statement().to_owned(),
            help: wording.help().map(str::to_owned),
            fixes,
        });
    }

    pub(crate) fn into_reports(self) -> Vec<Report> {
        self.reports
    }
}
