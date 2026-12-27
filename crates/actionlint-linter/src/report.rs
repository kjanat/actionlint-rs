use actionlint_diagnostics::Completeness;
use actionlint_diagnostics::Diagnostic;

use crate::defects::RuleDefect;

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

use actionlint_diagnostics::Location;
use actionlint_diagnostics::Severity;
use actionlint_semantic::CallChainOutcome;
use actionlint_semantic::EvaluationPoint;
use actionlint_semantic::caller_establishes_the_failure;

/// A finding in a dependency can have several surviving paths, or no resolved caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Evidence {
    Project(Option<CallChainOutcome>),
    CallingLine {
        point: EvaluationPoint,
        outcome: CallChainOutcome,
    },
    AdvisoryOnCallingLine,
    Dependency {
        point: Option<EvaluationPoint>,
        calls: Vec<(Location, CallChainOutcome)>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    diagnostic: Diagnostic,
    evidence: Evidence,
}

impl From<Diagnostic> for Finding {
    fn from(diagnostic: Diagnostic) -> Self {
        Self::new(diagnostic, Evidence::Project(None))
    }
}

impl std::ops::Deref for Finding {
    type Target = Diagnostic;

    fn deref(&self) -> &Diagnostic {
        &self.diagnostic
    }
}

impl Finding {
    pub(crate) fn new(diagnostic: Diagnostic, evidence: Evidence) -> Self {
        Self {
            diagnostic,
            evidence,
        }
    }

    pub fn unresolved_dependency(diagnostic: Diagnostic) -> Self {
        Self::new(
            diagnostic,
            Evidence::Dependency {
                point: None,
                calls: Vec::new(),
            },
        )
    }

    pub(crate) fn with_severity(mut self, severity: Severity) -> Self {
        self.diagnostic = self.diagnostic.with_severity(severity);
        self
    }

    pub fn diagnostic(&self) -> &Diagnostic {
        &self.diagnostic
    }

    pub fn outcome(&self) -> Option<CallChainOutcome> {
        match &self.evidence {
            Evidence::Project(outcome) => *outcome,
            Evidence::CallingLine { outcome, .. } => Some(*outcome),
            Evidence::AdvisoryOnCallingLine => None,
            Evidence::Dependency { calls, .. } => {
                calls
                    .iter()
                    .map(|(_, outcome)| *outcome)
                    .reduce(|first, second| {
                        if first.is_worse_than(second) {
                            first
                        } else {
                            second
                        }
                    })
            }
        }
    }

    /// Would this finding fail the check at error severity? Project diagnostics and
    /// advisories declared on the calling line use the configured severity directly.
    pub fn can_fail_check(&self) -> bool {
        let point = match self.evidence {
            Evidence::Project(_) | Evidence::AdvisoryOnCallingLine => return true,
            Evidence::CallingLine { point, .. }
            | Evidence::Dependency {
                point: Some(point), ..
            } => point,
            Evidence::Dependency { point: None, .. } => return false,
        };
        self.outcome()
            .is_some_and(|outcome| caller_establishes_the_failure(point, outcome))
    }

    pub fn fails_check(&self) -> bool {
        self.severity() == Severity::Error && self.can_fail_check()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReport {
    pub diagnostics: Vec<Finding>,
    pub completeness: Completeness,
    pub rule_defects: Vec<RuleDefect>,
}

impl CheckReport {
    pub fn new(completeness: Completeness) -> Self {
        Self {
            diagnostics: Vec::new(),
            completeness,
            rule_defects: Vec::new(),
        }
    }

    pub fn with_diagnostics(mut self, diagnostics: Vec<impl Into<Finding>>) -> Self {
        self.diagnostics = diagnostics.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_rule_defects(self, rule_defects: Vec<RuleDefect>) -> Self {
        Self {
            rule_defects,
            ..self
        }
    }
}
