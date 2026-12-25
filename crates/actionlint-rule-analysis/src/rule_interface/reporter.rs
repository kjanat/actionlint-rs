use actionlint_diagnostic::{
    Diagnostic, DiagnosticCode, DiagnosticWording, Fix, FixApplicability, LifecycleReport,
    Location, ReportedText, RuleId, Severity, TextEdit,
};
use actionlint_project_model::UsesLocation;
use actionlint_source_text::{SourceId, Span};
use actionlint_workflow_documents::model::AliasUseSite;

use crate::rule_defects::RuleDefect;
use crate::rule_interface::rule::{GithubReading, RuleCode, RuleCodeFamily};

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnevaluatedRulePlace {
    pub rule: RuleId,
    pub location: Location,
    pub explanation: String,
}

pub(crate) struct ReporterOutput {
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) defects: Vec<RuleDefect>,
    pub(crate) unevaluated_places: Vec<UnevaluatedRulePlace>,
}

pub struct Reporter {
    rule: RuleId,
    declared_codes: &'static [&'static RuleCode],
    declared_code_families: &'static [&'static RuleCodeFamily],
    source: SourceId,
    alias_uses: Vec<AliasUseSite>,
    diagnostics: Vec<Diagnostic>,
    defects: Vec<RuleDefect>,
    unevaluated_places: Vec<UnevaluatedRulePlace>,
}

impl Reporter {
    pub(crate) fn new(
        rule: RuleId,
        declared_codes: &'static [&'static RuleCode],
        declared_code_families: &'static [&'static RuleCodeFamily],
        source: SourceId,
        alias_uses: Vec<AliasUseSite>,
    ) -> Self {
        Self {
            rule,
            declared_codes,
            declared_code_families,
            source,
            alias_uses,
            diagnostics: Vec::new(),
            defects: Vec::new(),
            unevaluated_places: Vec::new(),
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
        if !self.unevaluated_places.contains(&skipped) {
            self.unevaluated_places.push(skipped);
        }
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
        let Some(fix) = self.fix_in_source(fix) else {
            return;
        };
        let reported_before = self.diagnostics.len();
        self.report_through(code, span, Vec::new(), wording);
        self.add_fix_to_new_diagnostic(reported_before, fix);
    }

    /// Reports a finding of a code that GitHub rejects in one place and ignores in another. The
    /// reading decides the severity, the GitHub rejection and the reported text of the finding.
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
        report_all_places(self);
        if self.diagnostics.len() > reported_before
            && let Some(diagnostic) = self.diagnostics.pop()
        {
            self.diagnostics
                .push(diagnostic.standing_for(finding_of_each_place));
        } else {
            self.diagnostics.extend(finding_of_each_place);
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
        let diagnostic = self.diagnostic(diagnostic_code, severity, origin, use_sites, wording);
        self.diagnostics.push(diagnostic);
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
            .diagnostic(
                diagnostic_code,
                code.default_severity,
                origin,
                use_sites,
                wording,
            )
            .with_github_rejection(code.github_rejection)
            .with_reported_text(code.reported_text);
        self.diagnostics.push(diagnostic);
    }

    fn diagnostic(
        &self,
        code: DiagnosticCode,
        severity: Severity,
        origin: Span,
        use_sites: Vec<Span>,
        wording: impl Into<DiagnosticWording>,
    ) -> Diagnostic {
        let alias_sites = self
            .alias_uses
            .iter()
            .filter(|site| site.anchored_node.contains_span(origin))
            .map(|site| site.alias);
        let mut through: Vec<Span> = use_sites.into_iter().chain(alias_sites).collect();
        through.sort_unstable();
        through.dedup();
        let diagnostic = Diagnostic::new(
            self.rule.clone(),
            code,
            severity,
            Location {
                source: self.source,
                span: origin,
            },
            wording,
        );
        through.into_iter().fold(diagnostic, |diagnostic, span| {
            diagnostic.with_reported_through(Location {
                source: self.source,
                span,
            })
        })
    }

    pub(crate) fn into_output(self) -> ReporterOutput {
        ReporterOutput {
            diagnostics: self.diagnostics,
            defects: self.defects,
            unevaluated_places: self.unevaluated_places,
        }
    }
}
