use std::any::Any;
use std::collections::{BTreeSet, HashMap};
use std::hash::{BuildHasher, RandomState};
use std::mem;
use std::panic::{self, AssertUnwindSafe};
use std::ptr;
use std::rc::Rc;

use actionlint_diagnostic::{Diagnostic, IncompleteRuleAnalysis, Location, RuleId};
use actionlint_project_model::cancellation::{CancellationCheckpoint, UncancellableAnalysis};
use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::AliasUseSite;

use crate::rule_declarations::{InvalidRuleDeclaration, RuleDeclaration};
use crate::rule_defects::{PanicPayload, RuleDefect};
use crate::rule_interface::{
    LoadRejectionsReportedByRules, Reporter, Rule, RuleContext, Subject, UnevaluatedRulePlace,
};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RuleRun {
    pub diagnostics: Vec<Diagnostic>,
    pub defects: Vec<RuleDefect>,
    pub incomplete_rule_analyses: Vec<IncompleteRuleAnalysis>,
    pub unevaluated_places: Vec<UnevaluatedRulePlace>,
}

#[derive(Default)]
struct OutputOfTheRules<'project> {
    findings: MergedFindings<'project>,
    load_rejections: LoadRejectionsReportedByRules,
    defects: Vec<RuleDefect>,
    incomplete_rule_analyses: Vec<IncompleteRuleAnalysis>,
    unevaluated_places: Vec<UnevaluatedRulePlace>,
}

trait RegisteredRule {
    fn reads_the_load_rejections_that_other_rules_report(&self) -> bool;

    fn run<'project>(
        &self,
        rule: &RuleId,
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
        load_rejections_reported_by_rules: &Rc<LoadRejectionsReportedByRules>,
        output: &mut OutputOfTheRules<'project>,
        stop_requested: &dyn Fn() -> bool,
    );
}

impl<R: Rule> RegisteredRule for R {
    fn reads_the_load_rejections_that_other_rules_report(&self) -> bool {
        R::METADATA.reads_the_load_rejections_that_other_rules_report
    }

    fn run<'project>(
        &self,
        rule: &RuleId,
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
        load_rejections_reported_by_rules: &Rc<LoadRejectionsReportedByRules>,
        output: &mut OutputOfTheRules<'project>,
        stop_requested: &dyn Fn() -> bool,
    ) {
        for occurrence in R::Subject::occurrences(graph_and_expressions) {
            if stop_requested() {
                return;
            }
            let source = occurrence.scope.document.id().source();
            let alias_uses = occurrence.scope.alias_uses;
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
            for (diagnostic, use_sites) in reported.diagnostics {
                let finding = ReportedFinding {
                    diagnostic: calls
                        .iter()
                        .copied()
                        .fold(diagnostic, Diagnostic::with_reported_through),
                    use_sites,
                    alias_uses,
                };
                output.load_rejections.add(&finding);
                output.findings.add(finding);
            }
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
            .any(|registered| registered.declaration.id() == declaration.id())
        {
            return Err(InvalidRuleDeclaration::DuplicateRuleId(
                declaration.id().clone(),
            ));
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
        let mut output = OutputOfTheRules::default();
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
        let load_rejections = Rc::new(mem::take(&mut output.load_rejections));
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
        Ok(RuleRun {
            diagnostics: output.findings.into_diagnostics(),
            defects: output.defects,
            incomplete_rule_analyses: output.incomplete_rule_analyses,
            unevaluated_places: output.unevaluated_places,
        })
    }
}

/// `wasm32-unknown-unknown` builds with `panic = "abort"`. There a panic in a rule traps the
/// WebAssembly instance, and [`catch_unwind`] catches nothing.
///
/// [`catch_unwind`]: https://doc.rust-lang.org/std/panic/fn.catch_unwind.html
fn run_recording_a_panic_as_a_rule_defect<'project>(
    registered: &ValidatedRule,
    graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    load_rejections_reported_by_rules: &Rc<LoadRejectionsReportedByRules>,
    output: &mut OutputOfTheRules<'project>,
    stop_requested: &dyn Fn() -> bool,
) {
    let rule = registered.declaration.id();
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
pub(crate) fn is_the_same_finding(one: &Diagnostic, other: &Diagnostic) -> bool {
    one.rule() == other.rule()
        && one.code() == other.code()
        && one.severity() == other.severity()
        && one.github_rejection() == other.github_rejection()
        && one.reported_text() == other.reported_text()
        && one.origin() == other.origin()
        && one.wording() == other.wording()
}

/// One report of a rule or a plugin, without the aliases that lead to the reported value.
///
/// A value behind aliases is reported once for each alias. A list of those aliases in every
/// report takes memory in the square of their number.
#[derive(Debug, Clone, PartialEq)]
pub struct ReportedFinding<'scope> {
    /// Its reported-through locations are the calls that lead to the report.
    pub diagnostic: Diagnostic,
    /// The places in the document of the origin that the reporter named.
    pub use_sites: Vec<Span>,
    /// The alias uses in the scope that the reporter checked.
    pub alias_uses: &'scope [AliasUseSite],
}

fn aliases_to(origin: Span, alias_uses: &[AliasUseSite]) -> impl Iterator<Item = Span> {
    alias_uses
        .iter()
        .filter(move |site| site.anchored_node.contains_span(origin))
        .map(|site| site.alias)
}

impl ReportedFinding<'_> {
    pub(crate) fn is_reported_through_another_place(&self) -> bool {
        let origin = self.diagnostic.origin().span;
        !self.use_sites.is_empty()
            || !self.diagnostic.reported_through().is_empty()
            || aliases_to(origin, self.alias_uses).next().is_some()
    }
}

struct MergedFinding<'scope> {
    /// Its reported-through locations are the calls of every report.
    diagnostic: Diagnostic,
    is_reported_more_than_once: bool,
    sites_in_the_document: BTreeSet<Span>,
    scopes_read: Vec<&'scope [AliasUseSite]>,
}

impl<'scope> MergedFinding<'scope> {
    fn add_sites(&mut self, use_sites: Vec<Span>, alias_uses: &'scope [AliasUseSite]) {
        self.sites_in_the_document.extend(use_sites);
        let read_before = |read: &&[AliasUseSite]| ptr::eq(*read, alias_uses);
        if !alias_uses.is_empty() && !self.scopes_read.iter().rev().any(read_before) {
            self.scopes_read.push(alias_uses);
            let origin = self.diagnostic.origin().span;
            self.sites_in_the_document
                .extend(aliases_to(origin, alias_uses));
        }
    }
}

fn sorted_locations_of_both(one: &[Location], other: &[Location]) -> Vec<Location> {
    let mut locations = [one, other].concat();
    locations.sort_unstable();
    locations.dedup();
    locations
}

/// Holds each finding once while rules or plugins report, in the order of the first reports.
#[derive(Default)]
pub struct MergedFindings<'scope> {
    findings: Vec<MergedFinding<'scope>>,
    positions_by_hash: HashMap<u64, Vec<usize>>,
    hasher: RandomState,
}

impl<'scope> MergedFindings<'scope> {
    pub fn add(&mut self, finding: ReportedFinding<'scope>) {
        let ReportedFinding {
            diagnostic,
            use_sites,
            alias_uses,
        } = finding;
        let hash = self.hasher.hash_one((
            diagnostic.rule(),
            diagnostic.code(),
            diagnostic.origin(),
            diagnostic.wording(),
        ));
        let positions = self.positions_by_hash.entry(hash).or_default();
        let earlier = positions.iter().copied().find(|position| {
            is_the_same_finding(&self.findings[*position].diagnostic, &diagnostic)
        });
        let Some(earlier) = earlier.map(|position| &mut self.findings[position]) else {
            positions.push(self.findings.len());
            let mut first = MergedFinding {
                diagnostic,
                is_reported_more_than_once: false,
                sites_in_the_document: BTreeSet::new(),
                scopes_read: Vec::new(),
            };
            first.add_sites(use_sites, alias_uses);
            self.findings.push(first);
            return;
        };
        earlier.add_sites(use_sites, alias_uses);
        earlier.is_reported_more_than_once = true;
        let earlier = &mut earlier.diagnostic;
        let through =
            sorted_locations_of_both(earlier.reported_through(), diagnostic.reported_through());
        let related_locations =
            sorted_locations_of_both(earlier.related_locations(), diagnostic.related_locations());
        let mut combined = earlier
            .clone()
            .with_reported_through_replaced_by(through)
            .with_related_locations_replaced_by(related_locations);
        for fix in diagnostic.fixes() {
            if !combined.fixes().contains(fix) {
                combined = combined.with_fix(fix.clone());
            }
        }
        *earlier = combined;
    }

    pub fn into_diagnostics(self) -> Vec<Diagnostic> {
        self.findings
            .into_iter()
            .map(|finding| {
                let source = finding.diagnostic.origin().source;
                let sites = finding.sites_in_the_document.into_iter();
                let mut through: Vec<Location> =
                    sites.map(|span| Location { source, span }).collect();
                through.extend(finding.diagnostic.reported_through());
                if finding.is_reported_more_than_once {
                    through.sort_unstable();
                    through.dedup();
                }
                finding
                    .diagnostic
                    .with_reported_through_replaced_by(through)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actionlint_diagnostic::{
        Blocking, DiagnosticCode, Fix, FixApplicability, LifecyclePolicyEnforcement,
        LifecyclePolicyReport, LifecycleReport, Severity, TextEdit,
    };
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

    fn merged_by_origin(diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
        merged_with_alias_uses(&[], diagnostics)
    }

    fn merged_with_alias_uses(
        alias_uses: &[AliasUseSite],
        diagnostics: Vec<Diagnostic>,
    ) -> Vec<Diagnostic> {
        let mut merged = MergedFindings::default();
        for diagnostic in diagnostics {
            merged.add(ReportedFinding {
                diagnostic,
                use_sites: Vec::new(),
                alias_uses,
            });
        }
        merged.into_diagnostics()
    }

    #[test]
    fn a_finding_names_the_aliases_to_its_origin_before_its_calls_and_among_them_when_reported_again()
     {
        let alias_use = |alias: Location, anchored_node: Location| AliasUseSite {
            alias: alias.span,
            anchored_node: anchored_node.span,
        };
        let alias_uses = [
            alias_use(location(30, 32), location(0, 4)),
            alias_use(location(20, 22), location(0, 4)),
            alias_use(location(40, 42), location(6, 8)),
        ];
        let reported = || diagnostic_with_fix("a").with_reported_through(location(5, 6));
        let reported_through = |diagnostics| -> Vec<Vec<Location>> {
            merged_with_alias_uses(&alias_uses, diagnostics)
                .iter()
                .map(|diagnostic| diagnostic.reported_through().to_vec())
                .collect()
        };
        similar_asserts::assert_eq!(
            actual: [
                reported_through(vec![reported()]),
                reported_through(vec![reported(), reported()]),
            ],
            expected: [
                [vec![location(20, 22), location(30, 32), location(5, 6)]],
                [vec![location(5, 6), location(20, 22), location(30, 32)]],
            ]
        );
    }

    #[test]
    fn a_report_at_an_origin_behind_an_alias_is_reported_through_another_place() {
        let alias_of = |anchored_node: Location| AliasUseSite {
            alias: location(20, 22).span,
            anchored_node: anchored_node.span,
        };
        let alias_uses = [alias_of(location(6, 8)), alias_of(location(0, 4))];
        let through_another_place = [&alias_uses[..], &alias_uses[..1]].map(|alias_uses| {
            let diagnostic = diagnostic_with_fix("a");
            let use_sites = Vec::new();
            ReportedFinding {
                diagnostic,
                use_sites,
                alias_uses,
            }
            .is_reported_through_another_place()
        });
        similar_asserts::assert_eq!(actual: through_another_place, expected: [true, false]);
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
    fn a_finding_reported_through_two_calls_keeps_its_lifecycle_report_and_its_blocking() {
        let reported_through = |calls: &[Location]| {
            let finding = Diagnostic::new(
                RuleId::new("runtime-lifecycle").unwrap(),
                DiagnosticCode::new("support-ends").unwrap(),
                Severity::Error,
                location(0, 1),
                "support for Node.js 16 ended on 2023-09-11",
            )
            .with_lifecycle(LifecycleReport {
                subject: "language-runtimes".to_owned(),
                name: "node16".to_owned(),
                event: "support-ends".to_owned(),
                source: "https://example.com".to_owned(),
                announced_on: None,
                effective_on: Some("2023-09-11".to_owned()),
                as_of: "2026-12-08".to_owned(),
                policies: vec![LifecyclePolicyReport {
                    id: "enforced".to_owned(),
                    description: String::new(),
                    origin: "policy.yaml".to_owned(),
                    severity: Severity::Error,
                    starts_on: "2023-09-11".to_owned(),
                    enforcement: LifecyclePolicyEnforcement::Required,
                }],
            })
            .with_blocking(Blocking::ReportedWithoutBlocking);
            calls
                .iter()
                .copied()
                .fold(finding, Diagnostic::with_reported_through)
        };
        let (first_call, second_call) = (location(5, 6), location(7, 8));
        similar_asserts::assert_eq!(
            actual: merged_by_origin(vec![
                reported_through(&[first_call]),
                reported_through(&[second_call]),
            ]),
            expected: [reported_through(&[first_call, second_call])]
        );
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
