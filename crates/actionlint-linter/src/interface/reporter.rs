use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::DiagnosticCode;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::DistinctValues;
use actionlint_diagnostics::Fix;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::LifecycleReport;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::ReportedText;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::TextEdit;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::Span;
use actionlint_semantic::UsesLocation;

use crate::defects::RuleDefect;
use crate::interface::rule::GithubReading;
use crate::interface::rule::RuleCode;
use crate::interface::rule::RuleCodeFamily;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedEdit {
    pub span: Span,
    pub replacement: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedFix {
    pub title: String,
    pub applicability: FixApplicability,
    pub edits: Vec<ProposedEdit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UnevaluatedRulePlace {
    pub rule: RuleId,
    pub location: Location,
    pub explanation: String,
}

pub(crate) struct ReporterOutput {
    /// Each diagnostic with the places in its document that the rule named.
    pub(crate) diagnostics: Vec<(Diagnostic, Vec<Span>)>,
    pub(crate) defects: Vec<RuleDefect>,
    pub(crate) unevaluated_places: Vec<UnevaluatedRulePlace>,
}

pub struct Reporter {
    rule: RuleId,
    declared_codes: &'static [&'static RuleCode],
    declared_code_families: &'static [&'static RuleCodeFamily],
    source: SourceId,
    diagnostics: Vec<Diagnostic>,
    /// The use sites of each diagnostic, in the order of the diagnostics.
    use_sites: Vec<Vec<Span>>,
    defects: Vec<RuleDefect>,
    unevaluated_places: DistinctValues<UnevaluatedRulePlace>,
}

impl Reporter {
    pub(crate) fn new(
        rule: RuleId,
        declared_codes: &'static [&'static RuleCode],
        declared_code_families: &'static [&'static RuleCodeFamily],
        source: SourceId,
    ) -> Self {
        Self {
            rule,
            declared_codes,
            declared_code_families,
            source,
            diagnostics: Vec::new(),
            use_sites: Vec::new(),
            defects: Vec::new(),
            unevaluated_places: DistinctValues::default(),
        }
    }

    pub fn report_unevaluated_place(&mut self, span: Span, explanation: impl Into<String>) {
        let skipped = UnevaluatedRulePlace {
            rule: self.rule.clone(),
            location: Location {
                source: self.source,
                span,
            },
            explanation: explanation.into(),
        };
        self.unevaluated_places.add(skipped);
    }

    pub fn report(
        &mut self,
        code: &'static RuleCode,
        span: Span,
        wording: impl Into<DiagnosticWording>,
    ) {
        self.report_through(code, span, Vec::new(), wording);
    }

    pub fn report_with_fix(
        &mut self,
        code: &'static RuleCode,
        span: Span,
        wording: impl Into<DiagnosticWording>,
        fix: ProposedFix,
    ) {
        self.report_with_fixes(code, span, wording, [fix]);
    }

    pub fn report_with_fixes(
        &mut self,
        code: &'static RuleCode,
        span: Span,
        wording: impl Into<DiagnosticWording>,
        fixes: impl IntoIterator<Item = ProposedFix>,
    ) {
        let Some(fixes) = fixes
            .into_iter()
            .map(|fix| self.fix_in_source(fix))
            .collect::<Option<Vec<_>>>()
        else {
            return;
        };
        let reported_before = self.diagnostics.len();
        self.report_through(code, span, Vec::new(), wording);
        for fix in fixes {
            self.add_fix_to_new_diagnostic(reported_before, fix);
        }
    }

    /// Sets the severity and editor highlighting according to whether GitHub rejects or ignores
    /// this field.
    pub fn report_github_reading(
        &mut self,
        code: &'static RuleCode,
        span: Span,
        reading: GithubReading,
        wording: impl Into<DiagnosticWording>,
    ) {
        let reported_before = self.diagnostics.len();
        self.report_through(code, span, Vec::new(), wording);
        self.apply_reading_to_new_diagnostic(reported_before, reading);
    }

    pub fn report_github_reading_with_fix(
        &mut self,
        code: &'static RuleCode,
        span: Span,
        reading: GithubReading,
        wording: impl Into<DiagnosticWording>,
        fix: ProposedFix,
    ) {
        let reported_before = self.diagnostics.len();
        self.report_with_fix(code, span, wording, fix);
        self.apply_reading_to_new_diagnostic(reported_before, reading);
    }

    /// Reports a finding with its own severity in place of the default severity of its code. The
    /// configured level of the rule or the code still takes precedence.
    pub fn report_with_severity(
        &mut self,
        code: &'static RuleCode,
        span: Span,
        severity: Severity,
        wording: impl Into<DiagnosticWording>,
        fix: Option<ProposedFix>,
    ) {
        let reported_before = self.diagnostics.len();
        match fix {
            Some(fix) => self.report_with_fix(code, span, wording, fix),
            None => self.report(code, span, wording),
        }
        if self.diagnostics.len() > reported_before
            && let Some(diagnostic) = self.diagnostics.pop()
        {
            self.diagnostics.push(diagnostic.with_severity(severity));
        }
    }

    /// Reports one finding that stands for a finding at each of several places. The suppression
    /// policy reports the places on their own when a suppression covers one of them.
    pub fn report_as_one_finding(
        &mut self,
        report_each_place: impl FnOnce(&mut Self),
        report_all_places: impl FnOnce(&mut Self),
    ) {
        let reported_before = self.diagnostics.len();
        report_each_place(self);
        let finding_of_each_place = self.diagnostics.split_off(reported_before);
        let use_sites_of_each_place = self.use_sites.split_off(reported_before);
        report_all_places(self);
        if self.diagnostics.len() > reported_before
            && let Some(diagnostic) = self.diagnostics.pop()
        {
            let source = self.source;
            let each_place_through_its_use_sites = finding_of_each_place
                .into_iter()
                .zip(use_sites_of_each_place)
                .map(|(finding, use_sites)| {
                    use_sites
                        .into_iter()
                        .map(|span| Location { source, span })
                        .fold(finding, Diagnostic::with_reported_through)
                })
                .collect();
            self.diagnostics
                .push(diagnostic.standing_for(each_place_through_its_use_sites));
        } else {
            self.diagnostics.extend(finding_of_each_place);
            self.use_sites.extend(use_sites_of_each_place);
        }
    }

    fn apply_reading_to_new_diagnostic(&mut self, reported_before: usize, reading: GithubReading) {
        if self.diagnostics.len() <= reported_before {
            return;
        }
        let Some(diagnostic) = self.diagnostics.pop() else {
            return;
        };
        self.diagnostics.push(match reading {
            GithubReading::Rejected(rejection) => diagnostic
                .with_severity(Severity::Error)
                .with_github_rejection(Some(rejection))
                .with_reported_text(None),
            GithubReading::AcceptedAndIgnored => diagnostic
                .with_severity(Severity::Warning)
                .with_github_rejection(None)
                .with_reported_text(Some(ReportedText::WithoutEffect)),
        });
    }

    pub fn report_family_code(
        &mut self,
        family: &'static RuleCodeFamily,
        code: &str,
        severity: Severity,
        span: Span,
        wording: impl Into<DiagnosticWording>,
    ) {
        self.report_family_code_through(family, code, severity, span, Vec::new(), wording);
    }

    pub fn report_family_code_with_fix(
        &mut self,
        family: &'static RuleCodeFamily,
        code: &str,
        severity: Severity,
        span: Span,
        wording: impl Into<DiagnosticWording>,
        fix: ProposedFix,
    ) {
        let Some(fix) = self.fix_in_source(fix) else {
            return;
        };
        let reported_before = self.diagnostics.len();
        self.report_family_code_through(family, code, severity, span, Vec::new(), wording);
        self.add_fix_to_new_diagnostic(reported_before, fix);
    }

    pub fn report_family_code_through(
        &mut self,
        family: &'static RuleCodeFamily,
        code: &str,
        severity: Severity,
        origin: Span,
        use_sites: Vec<Span>,
        wording: impl Into<DiagnosticWording>,
    ) {
        let declared = self.declared_code_families.contains(&family) && family.contains(code);
        let diagnostic_code = DiagnosticCode::new(code).ok().filter(|_| declared);
        let Some(diagnostic_code) = diagnostic_code else {
            self.defects.push(RuleDefect::UndeclaredCode {
                rule: self.rule.clone(),
                code: code.to_owned(),
            });
            return;
        };
        let diagnostic = self.diagnostic(diagnostic_code, severity, origin, wording);
        self.diagnostics.push(diagnostic);
        self.use_sites.push(use_sites);
    }

    fn fix_in_source(&mut self, fix: ProposedFix) -> Option<Fix> {
        let edits = fix
            .edits
            .into_iter()
            .map(|edit| TextEdit {
                location: Location {
                    source: self.source,
                    span: edit.span,
                },
                replacement: edit.replacement,
            })
            .collect();
        match Fix::new(fix.title, fix.applicability, edits) {
            Ok(fix) => Some(fix),
            Err(defect) => {
                self.defects.push(RuleDefect::InvalidFix {
                    rule: self.rule.clone(),
                    defect,
                });
                None
            }
        }
    }

    fn add_fix_to_new_diagnostic(&mut self, reported_before: usize, fix: Fix) {
        if self.diagnostics.len() > reported_before
            && let Some(diagnostic) = self.diagnostics.pop()
        {
            self.diagnostics.push(diagnostic.with_fix(fix));
        }
    }

    pub fn report_with_related_locations(
        &mut self,
        code: &'static RuleCode,
        origin: Span,
        related_locations: &[Location],
        wording: impl Into<DiagnosticWording>,
    ) {
        let reported_before = self.diagnostics.len();
        self.report_through(code, origin, Vec::new(), wording);
        if self.diagnostics.len() > reported_before
            && let Some(diagnostic) = self.diagnostics.pop()
        {
            self.diagnostics.push(
                related_locations
                    .iter()
                    .copied()
                    .fold(diagnostic, Diagnostic::with_related_location),
            );
        }
    }

    /// Reports a problem of a called file at the call. The wording is about the first place.
    pub fn report_called_file_problem(
        &mut self,
        code: &'static RuleCode,
        call: Span,
        places: &[Location],
        wording: impl Into<DiagnosticWording>,
    ) {
        let reported_before = self.diagnostics.len();
        self.report_through(code, call, Vec::new(), wording);
        if self.diagnostics.len() > reported_before
            && let Some(diagnostic) = self.diagnostics.pop()
        {
            self.diagnostics.push(
                places
                    .iter()
                    .copied()
                    .fold(diagnostic, Diagnostic::with_place_found_inside),
            );
        }
    }

    /// Reports a call of a file that GitHub rejects at `rejection`. The policy drops the finding
    /// when a finding at `rejection` stands in the report.
    pub fn report_for_a_rejected_called_file(
        &mut self,
        code: &'static RuleCode,
        call: Span,
        rejection: Location,
        wording: impl Into<DiagnosticWording>,
    ) {
        let reported_before = self.diagnostics.len();
        self.report_called_file_problem(code, call, &[rejection], wording);
        if self.diagnostics.len() > reported_before
            && let Some(diagnostic) = self.diagnostics.pop()
        {
            self.diagnostics
                .push(diagnostic.with_related_location(rejection));
        }
    }

    pub fn report_through_calls(
        &mut self,
        code: &'static RuleCode,
        origin: Span,
        calls: &[UsesLocation],
        wording: impl Into<DiagnosticWording>,
    ) {
        let reported_before = self.diagnostics.len();
        self.report_through(code, origin, Vec::new(), wording);
        if self.diagnostics.len() > reported_before
            && let Some(diagnostic) = self.diagnostics.pop()
        {
            let diagnostic = calls.iter().fold(diagnostic, |diagnostic, call| {
                diagnostic.with_reported_through(Location {
                    source: call.document.source(),
                    span: call.span,
                })
            });
            self.diagnostics.push(diagnostic);
        }
    }

    pub fn report_with_lifecycle(
        &mut self,
        code: &'static RuleCode,
        origin: Span,
        lifecycle: LifecycleReport,
        severity: Severity,
        wording: impl Into<DiagnosticWording>,
    ) {
        let reported_before = self.diagnostics.len();
        self.report_with_severity(code, origin, severity, wording, None);
        if self.diagnostics.len() > reported_before
            && let Some(diagnostic) = self.diagnostics.pop()
        {
            self.diagnostics.push(diagnostic.with_lifecycle(lifecycle));
        }
    }

    pub fn report_through(
        &mut self,
        code: &'static RuleCode,
        origin: Span,
        use_sites: Vec<Span>,
        wording: impl Into<DiagnosticWording>,
    ) {
        let declared = self.declared_codes.contains(&code);
        let diagnostic_code = DiagnosticCode::new(code.name).ok().filter(|_| declared);
        let Some(diagnostic_code) = diagnostic_code else {
            self.defects.push(RuleDefect::UndeclaredCode {
                rule: self.rule.clone(),
                code: code.name.to_owned(),
            });
            return;
        };
        let diagnostic = self
            .diagnostic(diagnostic_code, code.default_severity, origin, wording)
            .with_github_rejection(code.github_rejection)
            .with_reported_text(code.reported_text);
        self.diagnostics.push(diagnostic);
        self.use_sites.push(use_sites);
    }

    fn diagnostic(
        &self,
        code: DiagnosticCode,
        severity: Severity,
        origin: Span,
        wording: impl Into<DiagnosticWording>,
    ) -> Diagnostic {
        Diagnostic::new(
            self.rule.clone(),
            code,
            severity,
            Location {
                source: self.source,
                span: origin,
            },
            wording,
        )
    }

    pub(crate) fn into_output(self) -> ReporterOutput {
        ReporterOutput {
            diagnostics: self.diagnostics.into_iter().zip(self.use_sites).collect(),
            defects: self.defects,
            unevaluated_places: self.unevaluated_places.into_vec(),
        }
    }
}
