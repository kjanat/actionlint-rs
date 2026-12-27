use crate::bindings::actionlint::plugin::types::CheckResult;
use crate::bindings::actionlint::plugin::types::Fix;
use crate::bindings::actionlint::plugin::types::Report;
use crate::bindings::actionlint::plugin::types::Severity;
use crate::bindings::actionlint::plugin::types::Span;
use crate::bindings::actionlint::plugin::types::UnevaluatedSpan;
use crate::diagnostic_wording::DiagnosticWording;
use crate::rule::RuleCode;

#[derive(Debug, Default)]
pub struct Reporter {
    reports: Vec<Report>,
    unevaluated: Vec<UnevaluatedSpan>,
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
        self.push_report(code.name, None, span, wording.into(), fixes);
    }

    pub fn report_family_code(
        &mut self,
        code: &str,
        severity: Severity,
        span: Span,
        wording: impl Into<DiagnosticWording>,
    ) {
        self.report_family_code_with_fixes(code, severity, span, wording, Vec::new());
    }

    pub fn report_family_code_with_fixes(
        &mut self,
        code: &str,
        severity: Severity,
        span: Span,
        wording: impl Into<DiagnosticWording>,
        fixes: Vec<Fix>,
    ) {
        self.push_report(code, Some(severity), span, wording.into(), fixes);
    }

    pub fn unevaluated(&mut self, span: Span, explanation: impl Into<String>) {
        let unevaluated = UnevaluatedSpan {
            span,
            explanation: explanation.into(),
        };
        if !self.unevaluated.contains(&unevaluated) {
            self.unevaluated.push(unevaluated);
        }
    }

    fn push_report(
        &mut self,
        code: &str,
        severity: Option<Severity>,
        span: Span,
        wording: DiagnosticWording,
        fixes: Vec<Fix>,
    ) {
        self.reports.push(Report {
            code: code.to_owned(),
            severity,
            origin: span,
            reported_through: Vec::new(),
            message: wording.statement().to_owned(),
            help: wording.help().map(str::to_owned),
            fixes,
        });
    }

    pub fn into_result(self, failure: Option<String>) -> CheckResult {
        CheckResult {
            reports: self.reports,
            unevaluated: self.unevaluated,
            failure,
        }
    }
}
