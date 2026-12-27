use std::any::Any;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::hash::BuildHasher;
use std::hash::RandomState;
use std::mem;
use std::panic::AssertUnwindSafe;
use std::panic::{self};
use std::ptr;
use std::rc::Rc;

use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::DiagnosticCode;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::DistinctValues;
use actionlint_diagnostics::GithubRejection;
use actionlint_diagnostics::IncompleteRuleAnalysis;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::MergedDiagnostic;
use actionlint_diagnostics::ReportedText;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::source_text::Span;
use actionlint_project_model::cancellation::CancellationCheckpoint;
use actionlint_project_model::cancellation::UncancellableAnalysis;
use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_workflow_documents::model::AliasUseSite;

use crate::rule_declarations::InvalidRuleDeclaration;
use crate::rule_declarations::RuleDeclaration;
use crate::rule_defects::PanicPayload;
use crate::rule_defects::RuleDefect;
use crate::rule_interface::LoadRejectionsReportedByRules;
use crate::rule_interface::Reporter;
use crate::rule_interface::Rule;
use crate::rule_interface::RuleContext;
use crate::rule_interface::SharedReadings;
use crate::rule_interface::Subject;
use crate::rule_interface::UnevaluatedRulePlace;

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
    incomplete_rule_analyses: DistinctValues<IncompleteRuleAnalysis>,
    unevaluated_places: DistinctValues<UnevaluatedRulePlace>,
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
        let call_graph = graph_and_expressions.call_graph();
        let project = call_graph.project();
        let mut readings_of_the_occurrences = None;
        for occurrence in R::Subject::occurrences(graph_and_expressions) {
            if stop_requested() {
                return;
            }
            let shared_readings = readings_of_the_occurrences.get_or_insert_with(|| {
                Rc::new(SharedReadings::new(
                    project,
                    Rc::clone(call_graph.matrices_of_jobs()),
                ))
            });
            let source = occurrence.scope.document.id().source();
            let alias_uses = occurrence.scope.alias_uses;
            let (view, context) = RuleContext::new(
                project,
                occurrence,
                Rc::clone(load_rejections_reported_by_rules),
                Rc::clone(shared_readings),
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
                .and_then(|unavailable| project.uses_site(unavailable.site))
            {
                output.incomplete_rule_analyses.add(IncompleteRuleAnalysis {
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
                output.incomplete_rule_analyses.add(IncompleteRuleAnalysis {
                    rule: skipped.rule.clone(),
                    unchecked_location: skipped.location,
                });
                output.unevaluated_places.add(skipped);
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
            incomplete_rule_analyses: output.incomplete_rule_analyses.into_vec(),
            unevaluated_places: output.unevaluated_places.into_vec(),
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

/// What a reader sees of a report. Two diagnostics with an equal view are one finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ReaderViewOfAFinding<'diagnostic> {
    rule: &'diagnostic RuleId,
    code: &'diagnostic DiagnosticCode,
    severity: Severity,
    github_rejection: Option<GithubRejection>,
    reported_text: Option<ReportedText>,
    origin: Location,
    wording: &'diagnostic DiagnosticWording,
}

impl<'diagnostic> ReaderViewOfAFinding<'diagnostic> {
    pub(crate) fn of(diagnostic: &'diagnostic Diagnostic) -> Self {
        Self {
            rule: diagnostic.rule(),
            code: diagnostic.code(),
            severity: diagnostic.severity(),
            github_rejection: diagnostic.github_rejection(),
            reported_text: diagnostic.reported_text(),
            origin: diagnostic.origin(),
            wording: diagnostic.wording(),
        }
    }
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
    diagnostic: MergedDiagnostic,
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
            let origin = self.diagnostic.first_report().origin().span;
            self.sites_in_the_document
                .extend(aliases_to(origin, alias_uses));
        }
    }
}

fn place_reported_through_its_aliases(
    place: Diagnostic,
    scopes_read: &[&[AliasUseSite]],
) -> Diagnostic {
    let Location { source, span } = place.origin();
    let aliases: BTreeSet<Span> = scopes_read
        .iter()
        .flat_map(|alias_uses| aliases_to(span, alias_uses))
        .collect();
    aliases
        .into_iter()
        .map(|span| Location { source, span })
        .fold(place, Diagnostic::with_reported_through)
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
        let view = ReaderViewOfAFinding::of(&diagnostic);
        let hash = self.hasher.hash_one(view);
        let positions = self.positions_by_hash.entry(hash).or_default();
        let earlier = positions.iter().copied().find(|position| {
            ReaderViewOfAFinding::of(self.findings[*position].diagnostic.first_report()) == view
        });
        let Some(earlier) = earlier.map(|position| &mut self.findings[position]) else {
            positions.push(self.findings.len());
            let mut first = MergedFinding {
                diagnostic: MergedDiagnostic::new(diagnostic),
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
        earlier.diagnostic.add(&diagnostic);
    }

    pub fn into_diagnostics(self) -> Vec<Diagnostic> {
        self.findings
            .into_iter()
            .map(|finding| {
                let diagnostic = finding.diagnostic.into_diagnostic();
                let source = diagnostic.origin().source;
                let sites = finding.sites_in_the_document.into_iter();
                let mut through: Vec<Location> =
                    sites.map(|span| Location { source, span }).collect();
                through.extend(diagnostic.reported_through());
                if finding.is_reported_more_than_once {
                    through.sort_unstable();
                    through.dedup();
                }
                diagnostic
                    .with_reported_through_replaced_by(through)
                    .with_each_place_changed(|place| {
                        place_reported_through_its_aliases(place, &finding.scopes_read)
                    })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actionlint_diagnostics::Blocking;
    use actionlint_diagnostics::DiagnosticCode;
    use actionlint_diagnostics::Fix;
    use actionlint_diagnostics::FixApplicability;
    use actionlint_diagnostics::LifecyclePolicyEnforcement;
    use actionlint_diagnostics::LifecyclePolicyReport;
    use actionlint_diagnostics::LifecycleReport;
    use actionlint_diagnostics::Severity;
    use actionlint_diagnostics::TextEdit;
    use actionlint_diagnostics::source_text::ByteOffset;
    use actionlint_diagnostics::source_text::SourceId;
    use actionlint_diagnostics::source_text::Span;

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
    fn the_finding_of_each_place_names_the_aliases_to_that_place() {
        let at = |origin: Location| {
            Diagnostic::new(
                RuleId::new("sample-rule").unwrap(),
                DiagnosticCode::new("sample-code").unwrap(),
                Severity::Error,
                origin,
                "sample",
            )
        };
        let (first, second, alias) = (location(5, 6), location(7, 8), location(20, 22));
        let alias_uses = [AliasUseSite {
            alias: alias.span,
            anchored_node: second.span,
        }];
        let merged = merged_with_alias_uses(
            &alias_uses,
            vec![at(location(0, 1)).standing_for(vec![at(first), at(second)])],
        );
        similar_asserts::assert_eq!(
            actual: merged,
            expected: [at(location(0, 1))
                .standing_for(vec![at(first), at(second).with_reported_through(alias)])]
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
}
