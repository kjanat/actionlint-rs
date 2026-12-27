use actionlint_diagnostics::Completeness;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::Severity;
use actionlint_semantic::CallChainOutcome;
use actionlint_semantic::EvaluationPoint;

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

/// Where GitHub rejects the finding. Direct project failures have no calling chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GithubFailure {
    pub point: EvaluationPoint,
    pub outcome: Option<CallChainOutcome>,
}

/// A finding in a dependency can have several surviving paths, or no resolved caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Evidence {
    Project(Option<GithubFailure>),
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

    pub fn project(diagnostic: Diagnostic) -> Self {
        Self::new(diagnostic, Evidence::Project(None))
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

    /// Expand a combined finding without losing the configured severity or its callers.
    pub fn into_places(self) -> Vec<Self> {
        match self.diagnostic.finding_of_each_place() {
            [] => vec![self],
            places => places
                .iter()
                .map(|place| {
                    Self::new(
                        place.clone().with_severity(self.severity()),
                        self.evidence.clone(),
                    )
                })
                .collect(),
        }
    }

    pub fn caller_outcomes(&self) -> impl Iterator<Item = (Location, CallChainOutcome)> + '_ {
        let (single, calls): (_, &[_]) = match &self.evidence {
            Evidence::CallingLine { outcome, .. } => (Some((self.origin(), *outcome)), &[]),
            Evidence::Dependency { calls, .. } => (None, calls),
            Evidence::Project(_) | Evidence::AdvisoryOnCallingLine => (None, &[]),
        };
        single.into_iter().chain(calls.iter().copied())
    }

    /// An unresolved dependency provides no evidence that GitHub reaches its failure.
    pub fn github_failure(&self) -> Option<GithubFailure> {
        let point = match self.evidence {
            Evidence::Project(failure) => return failure,
            Evidence::AdvisoryOnCallingLine => return None,
            Evidence::CallingLine { point, .. } => point,
            Evidence::Dependency { point, .. } => point?,
        };
        let outcome =
            self.caller_outcomes()
                .map(|(_, outcome)| outcome)
                .reduce(|first, second| {
                    if second.is_worse_than(first) {
                        second
                    } else {
                        first
                    }
                })?;
        Some(GithubFailure {
            point,
            outcome: Some(outcome),
        })
    }

    /// Would this finding fail the check at error severity? Project diagnostics and
    /// advisories declared on the calling line use the configured severity directly.
    pub fn can_fail_check(&self) -> bool {
        match self.evidence {
            Evidence::Project(_) | Evidence::AdvisoryOnCallingLine => true,
            Evidence::CallingLine { .. } | Evidence::Dependency { .. } => self
                .caller_outcomes()
                .any(|(_, outcome)| outcome == CallChainOutcome::EveryCallInTheChainRuns),
        }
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

    pub fn with_diagnostics(self, diagnostics: Vec<Finding>) -> Self {
        Self {
            diagnostics,
            ..self
        }
    }

    pub fn with_project_diagnostics(self, diagnostics: Vec<Diagnostic>) -> Self {
        self.with_diagnostics(diagnostics.into_iter().map(Finding::project).collect())
    }

    pub fn with_rule_defects(self, rule_defects: Vec<RuleDefect>) -> Self {
        Self {
            rule_defects,
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use actionlint_diagnostics::DiagnosticCode;
    use actionlint_diagnostics::RuleId;
    use actionlint_diagnostics::source_text::ByteOffset;
    use actionlint_diagnostics::source_text::SourceId;
    use actionlint_diagnostics::source_text::Span;

    use super::*;

    #[test]
    fn expanding_places_preserves_the_caller_and_configured_severity() {
        let location = |source, start| Location {
            source: SourceId::new(source),
            span: Span::new(ByteOffset::new(start), ByteOffset::new(start + 1)).unwrap(),
        };
        let diagnostic = |start| {
            Diagnostic::new(
                RuleId::new("sample-rule").unwrap(),
                DiagnosticCode::new("sample-failure").unwrap(),
                Severity::Warning,
                location(1, start),
                "sample problem",
            )
        };
        let call = (
            location(0, 3),
            CallChainOutcome::CallDependsOnConditionDecidedAtRuntime,
        );
        let combined = Finding::new(
            diagnostic(0).standing_for(vec![diagnostic(5), diagnostic(9)]),
            Evidence::Dependency {
                point: Some(EvaluationPoint::StepRun),
                calls: vec![call],
            },
        )
        .with_severity(Severity::Error);
        let places = combined.into_places();
        similar_asserts::assert_eq!(
            actual: places.iter().map(|finding| finding.origin()).collect::<Vec<_>>(),
            expected: [location(1, 5), location(1, 9)]
        );
        for finding in places {
            similar_asserts::assert_eq!(actual: finding.severity(), expected: Severity::Error);
            similar_asserts::assert_eq!(actual: finding.caller_outcomes().collect::<Vec<_>>(), expected: [call]);
            assert!(!finding.fails_check());
            similar_asserts::assert_eq!(actual: finding.clone().into_places(), expected: [finding]);
        }
    }
}
