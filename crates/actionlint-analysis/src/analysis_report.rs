use actionlint_diagnostics::Completeness;
use actionlint_diagnostics::Diagnostic;

use crate::rule_defects::RuleDefect;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AnalysisReport {
    pub diagnostics: Vec<Diagnostic>,
    pub findings_withheld_until_the_called_workflow_is_checked: Vec<Diagnostic>,
    pub completeness: Completeness,
    pub rule_defects: Vec<RuleDefect>,
}

impl AnalysisReport {
    pub fn new(completeness: Completeness) -> Self {
        Self {
            diagnostics: Vec::new(),
            findings_withheld_until_the_called_workflow_is_checked: Vec::new(),
            completeness,
            rule_defects: Vec::new(),
        }
    }

    pub fn with_diagnostics(self, diagnostics: Vec<Diagnostic>) -> Self {
        Self {
            diagnostics,
            ..self
        }
    }

    pub fn with_rule_defects(self, rule_defects: Vec<RuleDefect>) -> Self {
        Self {
            rule_defects,
            ..self
        }
    }
}
