use crate::bindings::actionlint::plugin::types::{Fix, Report, Span};
use crate::rule::RuleCode;

#[derive(Debug, Default)]
pub struct Reporter {
    reports: Vec<Report>,
}

impl Reporter {
    pub fn report(&mut self, code: &'static RuleCode, span: Span, message: impl Into<String>) {
        self.report_with_fixes(code, span, message, Vec::new());
    }

    pub fn report_with_fixes(
        &mut self,
        code: &'static RuleCode,
        span: Span,
        message: impl Into<String>,
        fixes: Vec<Fix>,
    ) {
        self.reports.push(Report {
            code: code.name.to_owned(),
            origin: span,
            reported_through: Vec::new(),
            message: message.into(),
            fixes,
        });
    }

    pub(crate) fn into_reports(self) -> Vec<Report> {
        self.reports
    }
}
