use actionlint_diagnostic::{Diagnostic, DiagnosticCode, Location, RuleId};
use actionlint_source_text::{SourceId, Span};

use crate::rule::RuleCode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleDefect {
    UndeclaredCode { rule: RuleId, code: &'static str },
}

pub struct Reporter {
    rule: RuleId,
    declared_codes: &'static [&'static RuleCode],
    source: SourceId,
    diagnostics: Vec<Diagnostic>,
    defects: Vec<RuleDefect>,
}

impl Reporter {
    pub(crate) fn new(
        rule: RuleId,
        declared_codes: &'static [&'static RuleCode],
        source: SourceId,
    ) -> Self {
        Self {
            rule,
            declared_codes,
            source,
            diagnostics: Vec::new(),
            defects: Vec::new(),
        }
    }

    pub fn report(&mut self, code: &'static RuleCode, span: Span, message: impl Into<String>) {
        let declared = self.declared_codes.contains(&code);
        let diagnostic_code = DiagnosticCode::new(code.name).ok().filter(|_| declared);
        let Some(diagnostic_code) = diagnostic_code else {
            self.defects.push(RuleDefect::UndeclaredCode {
                rule: self.rule.clone(),
                code: code.name,
            });
            return;
        };
        self.diagnostics.push(Diagnostic::new(
            self.rule.clone(),
            diagnostic_code,
            code.default_severity,
            Location {
                source: self.source,
                span,
            },
            message,
        ));
    }

    pub(crate) fn into_parts(self) -> (Vec<Diagnostic>, Vec<RuleDefect>) {
        (self.diagnostics, self.defects)
    }
}
