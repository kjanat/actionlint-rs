use std::any::Any;
use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::rc::Rc;

use actionlint_diagnostic::{
    Diagnostic, DiagnosticCode, Fix, GithubRejection, IncompleteRuleAnalysis, InvalidIdentifier,
    Location, ReportedText, RuleId, Severity,
};
use actionlint_project_model::cancellation::{CancellationCheckpoint, UncancellableAnalysis};
use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;

use crate::context::{LoadRejectionsReportedByRules, RuleContext};
use crate::reporter::{PanicPayload, Reporter, RuleDefect, UnevaluatedRulePlace};
use crate::rule::{
    Rule, RuleCode, RuleDefaultState, RuleMetadata, code_belongs_to_family, code_family_pattern,
    code_family_prefix_is_valid,
};
use crate::subject::Subject;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidRuleDeclaration {
    InvalidRuleId(InvalidIdentifier),
    InvalidCode(InvalidIdentifier),
    DuplicateRuleId(RuleId),
    DuplicateCode {
        rule: RuleId,
        code: DiagnosticCode,
    },
    InvalidCodeFamilyPrefix {
        rule: RuleId,
        prefix: String,
    },
    OverlappingCodeFamilies {
        rule: RuleId,
        shorter_prefix: String,
        longer_prefix: String,
    },
    FixedCodeInCodeFamily {
        rule: RuleId,
        code: DiagnosticCode,
        prefix: String,
    },
}

impl fmt::Display for InvalidRuleDeclaration {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRuleId(error) | Self::InvalidCode(error) => error.fmt(formatter),
            Self::DuplicateRuleId(rule) => write!(formatter, "rule {rule} is declared twice"),
            Self::DuplicateCode { rule, code } => {
                write!(formatter, "rule {rule} declares code {code} twice")
            }
            Self::InvalidCodeFamilyPrefix { rule, prefix } => write!(
                formatter,
                "rule {rule} declares the code family prefix \"{prefix}\", which holds a character other than A to Z"
            ),
            Self::OverlappingCodeFamilies {
                rule,
                shorter_prefix,
                longer_prefix,
            } => write!(
                formatter,
                "rule {rule} declares the code families {} and {}, and a code can belong to both",
                code_family_pattern(shorter_prefix),
                code_family_pattern(longer_prefix)
            ),
            Self::FixedCodeInCodeFamily { rule, code, prefix } => write!(
                formatter,
                "rule {rule} declares code {code}, which also belongs to its code family {}",
                code_family_pattern(prefix)
            ),
        }
    }
}

impl Error for InvalidRuleDeclaration {}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DeclaredCode {
    pub code: DiagnosticCode,
    pub default_severity: Severity,
    pub reported_text: Option<ReportedText>,
    pub github_rejection: Option<GithubRejection>,
    pub default_state: RuleDefaultState,
}

impl DeclaredCode {
    pub fn new(code: DiagnosticCode, default_severity: Severity) -> Self {
        Self {
            code,
            default_severity,
            reported_text: None,
            github_rejection: None,
            default_state: RuleDefaultState::EnabledByDefault,
        }
    }

    pub fn declaring(code: &RuleCode) -> Result<Self, InvalidIdentifier> {
        Ok(Self {
            code: DiagnosticCode::new(code.name)?,
            default_severity: code.default_severity,
            reported_text: code.reported_text,
            github_rejection: code.github_rejection,
            default_state: code.default_state,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredCodeFamily {
    pub prefix: String,
}

impl DeclaredCodeFamily {
    pub fn contains(&self, code: &str) -> bool {
        code_belongs_to_family(&self.prefix, code)
    }

    pub fn pattern(&self) -> String {
        code_family_pattern(&self.prefix)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeDeclaration<'declaration> {
    Fixed(&'declaration DeclaredCode),
    InFamily {
        family: &'declaration DeclaredCodeFamily,
        code: DiagnosticCode,
    },
}

impl CodeDeclaration<'_> {
    pub fn code(&self) -> &DiagnosticCode {
        match self {
            Self::Fixed(declared) => &declared.code,
            Self::InFamily { code, .. } => code,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleDeclaration {
    id: RuleId,
    description: String,
    subject: &'static str,
    codes: Vec<DeclaredCode>,
    code_families: Vec<DeclaredCodeFamily>,
    script_languages: Vec<String>,
    default_state: RuleDefaultState,
}

impl RuleDeclaration {
    pub fn new(
        id: RuleId,
        description: impl Into<String>,
        subject: &'static str,
        codes: Vec<DeclaredCode>,
        code_families: Vec<DeclaredCodeFamily>,
    ) -> Result<Self, InvalidRuleDeclaration> {
        let mut seen_codes = BTreeSet::new();
        for declared in &codes {
            if !seen_codes.insert(&declared.code) {
                return Err(InvalidRuleDeclaration::DuplicateCode {
                    rule: id,
                    code: declared.code.clone(),
                });
            }
        }
        for (index, family) in code_families.iter().enumerate() {
            if !code_family_prefix_is_valid(&family.prefix) {
                return Err(InvalidRuleDeclaration::InvalidCodeFamilyPrefix {
                    rule: id,
                    prefix: family.prefix.clone(),
                });
            }
            for earlier in code_families.iter().take(index) {
                let (shorter, longer) = if earlier.prefix.len() <= family.prefix.len() {
                    (earlier, family)
                } else {
                    (family, earlier)
                };
                if longer.prefix.starts_with(&shorter.prefix) {
                    return Err(InvalidRuleDeclaration::OverlappingCodeFamilies {
                        rule: id,
                        shorter_prefix: shorter.prefix.clone(),
                        longer_prefix: longer.prefix.clone(),
                    });
                }
            }
            if let Some(declared) = codes
                .iter()
                .find(|declared| family.contains(declared.code.as_str()))
            {
                return Err(InvalidRuleDeclaration::FixedCodeInCodeFamily {
                    rule: id,
                    code: declared.code.clone(),
                    prefix: family.prefix.clone(),
                });
            }
        }
        Ok(Self {
            id,
            description: description.into(),
            subject,
            codes,
            code_families,
            script_languages: Vec::new(),
            default_state: RuleDefaultState::EnabledByDefault,
        })
    }

    pub fn reading_script_languages(self, script_languages: Vec<String>) -> Self {
        Self {
            script_languages,
            ..self
        }
    }

    pub fn disabled_until_the_configuration_enables_it(self) -> Self {
        Self {
            default_state: RuleDefaultState::DisabledUntilTheConfigurationEnablesIt,
            ..self
        }
    }

    fn from_metadata(
        metadata: &RuleMetadata,
        subject: &'static str,
    ) -> Result<Self, InvalidRuleDeclaration> {
        let id = RuleId::new(metadata.id).map_err(InvalidRuleDeclaration::InvalidRuleId)?;
        let codes = metadata
            .codes
            .iter()
            .map(|code| DeclaredCode::declaring(code).map_err(InvalidRuleDeclaration::InvalidCode))
            .collect::<Result<Vec<_>, _>>()?;
        let code_families = metadata
            .code_families
            .iter()
            .map(|family| DeclaredCodeFamily {
                prefix: family.prefix.to_owned(),
            })
            .collect();
        let declaration = Self::new(id, metadata.description, subject, codes, code_families)?;
        Ok(match metadata.default_state {
            RuleDefaultState::EnabledByDefault => declaration,
            RuleDefaultState::DisabledUntilTheConfigurationEnablesIt => {
                declaration.disabled_until_the_configuration_enables_it()
            }
        })
    }

    pub fn id(&self) -> &RuleId {
        &self.id
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn subject(&self) -> &'static str {
        self.subject
    }

    pub fn codes(&self) -> &[DeclaredCode] {
        &self.codes
    }

    pub fn code_families(&self) -> &[DeclaredCodeFamily] {
        &self.code_families
    }

    pub fn script_languages(&self) -> &[String] {
        &self.script_languages
    }

    pub fn default_state(&self) -> RuleDefaultState {
        self.default_state
    }

    pub fn code_declaration(&self, name: &str) -> Option<CodeDeclaration<'_>> {
        if let Some(declared) = self
            .codes
            .iter()
            .find(|declared| declared.code.as_str() == name)
        {
            return Some(CodeDeclaration::Fixed(declared));
        }
        let family = self
            .code_families
            .iter()
            .find(|family| family.contains(name))?;
        let code = DiagnosticCode::new(name).ok()?;
        Some(CodeDeclaration::InFamily { family, code })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RuleRun {
    pub diagnostics: Vec<Diagnostic>,
    pub defects: Vec<RuleDefect>,
    pub incomplete_rule_analyses: Vec<IncompleteRuleAnalysis>,
    pub unevaluated_places: Vec<UnevaluatedRulePlace>,
}

trait RegisteredRule {
    fn reads_the_load_rejections_that_other_rules_report(&self) -> bool;

    fn run(
        &self,
        rule: &RuleId,
        graph_and_expressions: &CallGraphAndTypedExpressions<'_>,
        load_rejections_reported_by_rules: &Rc<LoadRejectionsReportedByRules>,
        output: &mut RuleRun,
        stop_requested: &dyn Fn() -> bool,
    );
}

impl<R: Rule> RegisteredRule for R {
    fn reads_the_load_rejections_that_other_rules_report(&self) -> bool {
        R::METADATA.reads_the_load_rejections_that_other_rules_report
    }

    fn run(
        &self,
        rule: &RuleId,
        graph_and_expressions: &CallGraphAndTypedExpressions<'_>,
        load_rejections_reported_by_rules: &Rc<LoadRejectionsReportedByRules>,
        output: &mut RuleRun,
        stop_requested: &dyn Fn() -> bool,
    ) {
        for occurrence in R::Subject::occurrences(graph_and_expressions) {
            if stop_requested() {
                return;
            }
            let source = occurrence.scope.document.id().source();
            let alias_uses = occurrence.scope.alias_uses.to_vec();
            let (view, context) = RuleContext::new(
                graph_and_expressions.call_graph().project(),
                occurrence,
                Rc::clone(load_rejections_reported_by_rules),
            );
            let mut reporter = Reporter::new(
                rule.clone(),
                R::METADATA.codes,
                R::METADATA.code_families,
                source,
                alias_uses,
            );
            self.check(&view, &context, &mut reporter);
            if let Some(site) = context
                .unavailable_callee_that_was_read()
                .and_then(|unavailable| {
                    graph_and_expressions
                        .call_graph()
                        .project()
                        .uses_site(unavailable.site)
                })
            {
                output
                    .incomplete_rule_analyses
                    .push(IncompleteRuleAnalysis {
                        rule: rule.clone(),
                        unchecked_location: Location {
                            source: site.location.document.source(),
                            span: site.location.span,
                        },
                    });
            }
            let calls: Vec<Location> = context
                .calls_behind_caller_dependent_values_that_were_read()
                .iter()
                .map(|call| Location {
                    source: call.document.source(),
                    span: call.span,
                })
                .collect();
            let reported = reporter.into_output();
            output
                .diagnostics
                .extend(reported.diagnostics.into_iter().map(|diagnostic| {
                    calls
                        .iter()
                        .copied()
                        .fold(diagnostic, Diagnostic::with_reported_through)
                }));
            output.defects.extend(reported.defects);
            for skipped in reported.unevaluated_places {
                let left_unchecked = IncompleteRuleAnalysis {
                    rule: skipped.rule.clone(),
                    unchecked_location: skipped.location,
                };
                if !output.incomplete_rule_analyses.contains(&left_unchecked) {
                    output.incomplete_rule_analyses.push(left_unchecked);
                }
                if !output.unevaluated_places.contains(&skipped) {
                    output.unevaluated_places.push(skipped);
                }
            }
        }
    }
}

struct ValidatedRule {
    declaration: RuleDeclaration,
    rule: Box<dyn RegisteredRule>,
}

#[derive(Default)]
pub struct RuleSet {
    rules: Vec<ValidatedRule>,
}

impl RuleSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_rule<R: Rule + 'static>(mut self, rule: R) -> Result<Self, InvalidRuleDeclaration> {
        let declaration = RuleDeclaration::from_metadata(&R::METADATA, R::Subject::NAME)?;
        if self
            .rules
            .iter()
            .any(|registered| registered.declaration.id == declaration.id)
        {
            return Err(InvalidRuleDeclaration::DuplicateRuleId(declaration.id));
        }
        self.rules.push(ValidatedRule {
            declaration,
            rule: Box::new(rule),
        });
        Ok(self)
    }

    pub fn declarations(&self) -> Vec<RuleDeclaration> {
        self.rules
            .iter()
            .map(|registered| registered.declaration.clone())
            .collect()
    }

    pub fn run(&self, graph_and_expressions: &CallGraphAndTypedExpressions<'_>) -> RuleRun {
        match self.run_until_cancelled(graph_and_expressions, &UncancellableAnalysis) {
            Ok(run) => run,
            Err(never) => match never {},
        }
    }

    pub fn run_until_cancelled<C: CancellationCheckpoint>(
        &self,
        graph_and_expressions: &CallGraphAndTypedExpressions<'_>,
        cancellation: &C,
    ) -> Result<RuleRun, C::Cancelled> {
        let mut output = RuleRun::default();
        let stop_requested = || cancellation.stop_when_requested().is_err();
        let (reading_load_rejections, reporting_first): (Vec<&ValidatedRule>, Vec<&ValidatedRule>) =
            self.rules.iter().partition(|registered| {
                registered
                    .rule
                    .reads_the_load_rejections_that_other_rules_report()
            });
        let no_load_rejections = Rc::new(LoadRejectionsReportedByRules::default());
        for registered in reporting_first {
            run_recording_a_panic_as_a_rule_defect(
                registered,
                graph_and_expressions,
                &no_load_rejections,
                &mut output,
                &stop_requested,
            );
            cancellation.stop_when_requested()?;
        }
        let load_rejections = Rc::new(LoadRejectionsReportedByRules::of_findings(
            &output.diagnostics,
        ));
        for registered in reading_load_rejections {
            run_recording_a_panic_as_a_rule_defect(
                registered,
                graph_and_expressions,
                &load_rejections,
                &mut output,
                &stop_requested,
            );
            cancellation.stop_when_requested()?;
        }
        output.diagnostics = merged_by_origin(output.diagnostics);
        Ok(output)
    }
}

/// `wasm32-unknown-unknown` builds with `panic = "abort"`. There a panic in a rule traps the
/// WebAssembly instance, and [`catch_unwind`] catches nothing.
///
/// [`catch_unwind`]: https://doc.rust-lang.org/std/panic/fn.catch_unwind.html
fn run_recording_a_panic_as_a_rule_defect(
    registered: &ValidatedRule,
    graph_and_expressions: &CallGraphAndTypedExpressions<'_>,
    load_rejections_reported_by_rules: &Rc<LoadRejectionsReportedByRules>,
    output: &mut RuleRun,
    stop_requested: &dyn Fn() -> bool,
) {
    let rule = &registered.declaration.id;
    let ran = panic::catch_unwind(AssertUnwindSafe(|| {
        registered.rule.run(
            rule,
            graph_and_expressions,
            load_rejections_reported_by_rules,
            output,
            stop_requested,
        );
    }));
    if let Err(payload) = ran {
        output.defects.push(RuleDefect::Panicked {
            rule: rule.clone(),
            payload: text_of_panic_payload(payload.as_ref()),
        });
    }
}

fn text_of_panic_payload(payload: &(dyn Any + Send)) -> PanicPayload {
    payload
        .downcast_ref::<&'static str>()
        .map(|text| (*text).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .map_or(PanicPayload::NotText, PanicPayload::Text)
}

/// Two diagnostics are one finding when a reader sees the same report at the same place.
pub fn is_the_same_finding(one: &Diagnostic, other: &Diagnostic) -> bool {
    one.rule() == other.rule()
        && one.code() == other.code()
        && one.severity() == other.severity()
        && one.github_rejection() == other.github_rejection()
        && one.reported_text() == other.reported_text()
        && one.origin() == other.origin()
        && one.wording() == other.wording()
}

pub fn merged_by_origin(diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
    let mut merged: Vec<Diagnostic> = Vec::with_capacity(diagnostics.len());
    for diagnostic in diagnostics {
        let earlier = merged
            .iter_mut()
            .find(|earlier| is_the_same_finding(earlier, &diagnostic));
        let Some(earlier) = earlier else {
            merged.push(diagnostic);
            continue;
        };
        let mut through: Vec<Location> = earlier
            .reported_through()
            .iter()
            .chain(diagnostic.reported_through())
            .copied()
            .collect();
        through.sort_unstable();
        through.dedup();
        let combined = Diagnostic::new(
            earlier.rule().clone(),
            earlier.code().clone(),
            earlier.severity(),
            earlier.origin(),
            earlier.wording().clone(),
        )
        .with_github_rejection(earlier.github_rejection())
        .with_reported_text(earlier.reported_text());
        let mut fixes: Vec<Fix> = earlier.fixes().to_vec();
        for fix in diagnostic.fixes() {
            if !fixes.contains(fix) {
                fixes.push(fix.clone());
            }
        }
        let combined = fixes.into_iter().fold(combined, Diagnostic::with_fix);
        let mut related_locations: Vec<Location> = earlier
            .related_locations()
            .iter()
            .chain(diagnostic.related_locations())
            .copied()
            .collect();
        related_locations.sort_unstable();
        related_locations.dedup();
        let combined = related_locations
            .into_iter()
            .fold(combined, Diagnostic::with_related_location);
        *earlier = through
            .into_iter()
            .fold(combined, Diagnostic::with_reported_through);
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use actionlint_diagnostic::{FixApplicability, TextEdit};
    use actionlint_source_text::{ByteOffset, SourceId, Span};

    fn location(start: u32, end: u32) -> Location {
        Location {
            source: SourceId::new(0),
            span: Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap(),
        }
    }

    fn diagnostic_with_fix(replacement: &str) -> Diagnostic {
        let fix = Fix::new(
            format!("Write {replacement}"),
            FixApplicability::Safe,
            vec![TextEdit {
                location: location(0, 1),
                replacement: replacement.to_owned(),
            }],
        )
        .unwrap();
        Diagnostic::new(
            RuleId::new("sample-rule").unwrap(),
            DiagnosticCode::new("sample-code").unwrap(),
            Severity::Error,
            location(0, 1),
            "statement",
        )
        .with_fix(fix)
    }

    #[test]
    fn equal_diagnostics_at_one_origin_keep_the_fixes_of_both() {
        let merged = merged_by_origin(vec![
            diagnostic_with_fix("a"),
            diagnostic_with_fix("b"),
            diagnostic_with_fix("a"),
        ]);
        let titles: Vec<Vec<&str>> = merged
            .iter()
            .map(|diagnostic| diagnostic.fixes().iter().map(Fix::title).collect())
            .collect();
        similar_asserts::assert_eq!(actual: titles, expected: [["Write a", "Write b"]]);
    }

    #[test]
    fn equal_diagnostics_at_one_origin_merge_their_related_locations() {
        let in_second_source = |start: u32, end: u32| Location {
            source: SourceId::new(1),
            span: Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap(),
        };
        let with_related = |related: Location| {
            Diagnostic::new(
                RuleId::new("sample-rule").unwrap(),
                DiagnosticCode::new("sample-code").unwrap(),
                Severity::Warning,
                location(0, 1),
                "shared name",
            )
            .with_related_location(related)
        };
        let merged = merged_by_origin(vec![
            with_related(in_second_source(3, 5)),
            with_related(in_second_source(0, 2)),
            with_related(in_second_source(3, 5)),
        ]);
        similar_asserts::assert_eq!(
            actual: merged,
            expected: [with_related(in_second_source(0, 2))
                .with_related_location(in_second_source(3, 5))]
        );
    }
}
