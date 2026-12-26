use std::collections::HashMap;
use std::collections::HashSet;
use std::hash::Hash;
use std::hash::Hasher;

use actionlint_source_text::SourceId;
use actionlint_source_text::Span;

use crate::DiagnosticCode;
use crate::DistinctValues;
use crate::Fix;
use crate::LifecyclePolicyEnforcement;
use crate::LifecycleReport;
use crate::RuleId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Severity {
    Information,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Blocking {
    #[default]
    BlocksTheCheck,
    ReportedWithoutBlocking,
}

/// When GitHub rejects the text under a finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GithubRejection {
    /// GitHub rejects the text when it loads the file that holds it: the workflow service for a
    /// workflow file, and the runner for an action manifest.
    WhenGithubLoadsTheFile,
    /// GitHub rejects the value when it evaluates the place that holds it.
    WhereGithubEvaluatesThePlace,
}

/// What the text under a finding is to its reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ReportedText {
    /// GitHub or the linter ignores the text, or nothing uses it. An editor fades it.
    WithoutEffect,
    /// The text uses a deprecated feature. An editor strikes it through.
    Deprecated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Location {
    pub source: SourceId,
    pub span: Span,
}

/// The words of a finding: a statement of what is wrong, and an optional help text that says
/// what to do about it or what is valid instead.
///
/// The statement of a finding on a `uses:` line can say what the called file does to the run. The
/// cause then says what is wrong at the first place in that file.
///
/// A report shows the parts apart, so a rule writes each part as its own text.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct DiagnosticWording {
    statement: String,
    cause: Option<String>,
    help: Option<String>,
}

const HASHED_BYTES_AT_EACH_END_OF_A_HELP_TEXT: usize = 256;

/// Reads the length and both ends of the help text. A help text can list every name of a large
/// file, and each finding of that file has its own list.
impl Hash for DiagnosticWording {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.statement.hash(state);
        self.cause.hash(state);
        let help = self.help.as_ref().map(|help| {
            let bytes = help.as_bytes();
            let end_length = bytes.len().min(HASHED_BYTES_AT_EACH_END_OF_A_HELP_TEXT);
            (
                bytes.len(),
                &bytes[..end_length],
                &bytes[bytes.len() - end_length..],
            )
        });
        help.hash(state);
    }
}

impl DiagnosticWording {
    pub fn stating(statement: impl Into<String>) -> Self {
        Self {
            statement: statement.into(),
            cause: None,
            help: None,
        }
    }

    #[must_use]
    pub fn with_cause(mut self, cause: impl Into<String>) -> Self {
        self.cause = Some(cause.into());
        self
    }

    #[must_use]
    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    pub fn statement(&self) -> &str {
        &self.statement
    }

    pub fn cause(&self) -> Option<&str> {
        self.cause.as_deref()
    }

    pub fn help(&self) -> Option<&str> {
        self.help.as_deref()
    }
}

impl From<String> for DiagnosticWording {
    fn from(statement: String) -> Self {
        Self::stating(statement)
    }
}

impl From<&str> for DiagnosticWording {
    fn from(statement: &str) -> Self {
        Self::stating(statement)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    rule: RuleId,
    code: DiagnosticCode,
    severity: Severity,
    wording: DiagnosticWording,
    origin: Location,
    found_inside: Vec<Location>,
    reported_through: Vec<Location>,
    related_locations: Vec<Location>,
    fixes: Vec<Fix>,
    blocking: Blocking,
    github_rejection: Option<GithubRejection>,
    reported_text: Option<ReportedText>,
    lifecycle: Option<Box<LifecycleReport>>,
    finding_of_each_place: Vec<Diagnostic>,
}

impl Diagnostic {
    pub fn new(
        rule: RuleId,
        code: DiagnosticCode,
        severity: Severity,
        origin: Location,
        wording: impl Into<DiagnosticWording>,
    ) -> Self {
        Self {
            rule,
            code,
            severity,
            wording: wording.into(),
            origin,
            found_inside: Vec::new(),
            reported_through: Vec::new(),
            related_locations: Vec::new(),
            fixes: Vec::new(),
            blocking: Blocking::BlocksTheCheck,
            github_rejection: None,
            reported_text: None,
            lifecycle: None,
            finding_of_each_place: Vec::new(),
        }
    }

    /// Makes this finding stand for one finding at each of several places. A suppression of one of
    /// those splits this finding.
    pub fn standing_for(mut self, finding_of_each_place: Vec<Self>) -> Self {
        self.finding_of_each_place = finding_of_each_place;
        self
    }

    pub fn finding_of_each_place(&self) -> &[Self] {
        &self.finding_of_each_place
    }

    pub fn with_each_place_changed(mut self, change: impl Fn(Self) -> Self) -> Self {
        self.finding_of_each_place = self.finding_of_each_place.into_iter().map(change).collect();
        self
    }

    pub fn with_github_rejection(mut self, github_rejection: Option<GithubRejection>) -> Self {
        self.github_rejection = github_rejection;
        self
    }

    /// When GitHub rejects the text under this finding. `None` means GitHub accepts it.
    pub fn github_rejection(&self) -> Option<GithubRejection> {
        self.github_rejection
    }

    pub fn with_reported_text(mut self, reported_text: Option<ReportedText>) -> Self {
        self.reported_text = reported_text;
        self
    }

    pub fn reported_text(&self) -> Option<ReportedText> {
        self.reported_text
    }

    pub fn with_lifecycle(mut self, lifecycle: LifecycleReport) -> Self {
        self.lifecycle = Some(Box::new(lifecycle));
        self
    }

    pub fn lifecycle(&self) -> Option<&LifecycleReport> {
        self.lifecycle.as_deref()
    }

    pub fn is_decided_by_an_enforced_policy(&self) -> bool {
        self.lifecycle().is_some_and(|lifecycle| {
            lifecycle
                .policies
                .iter()
                .any(|policy| policy.enforcement == LifecyclePolicyEnforcement::Required)
        })
    }

    /// Adds a place of a problem that stands in a file which the origin calls.
    pub fn with_place_found_inside(mut self, location: Location) -> Self {
        self.found_inside.push(location);
        self
    }

    /// The places of the problem in a called file, when the origin is the `uses:` line that calls
    /// it. The wording is about the first one.
    pub fn found_inside(&self) -> &[Location] {
        &self.found_inside
    }

    pub fn with_reported_through(mut self, location: Location) -> Self {
        self.reported_through.push(location);
        self.with_each_place_changed(|place| place.with_reported_through(location))
    }

    pub fn with_reported_through_replaced_by(mut self, locations: Vec<Location>) -> Self {
        self.reported_through = locations;
        self
    }

    pub fn without_reported_through(mut self, removed: &[Location]) -> Self {
        let removed: HashSet<&Location> = removed.iter().collect();
        self.reported_through
            .retain(|location| !removed.contains(location));
        self
    }

    pub fn with_related_location(mut self, location: Location) -> Self {
        self.related_locations.push(location);
        self
    }

    pub fn with_fix(mut self, fix: Fix) -> Self {
        self.fixes.push(fix);
        self
    }

    pub fn with_severity(mut self, severity: Severity) -> Self {
        self.severity = severity;
        self
    }

    pub fn with_blocking(mut self, blocking: Blocking) -> Self {
        self.blocking = blocking;
        self
    }

    pub fn blocking(&self) -> Blocking {
        self.blocking
    }

    pub fn fails_the_check(&self) -> bool {
        self.severity == Severity::Error && self.blocking == Blocking::BlocksTheCheck
    }

    pub fn rule(&self) -> &RuleId {
        &self.rule
    }

    pub fn code(&self) -> &DiagnosticCode {
        &self.code
    }

    pub fn severity(&self) -> Severity {
        self.severity
    }

    pub fn wording(&self) -> &DiagnosticWording {
        &self.wording
    }

    pub fn message(&self) -> &str {
        self.wording.statement()
    }

    /// What is wrong at the first place of `found_inside`.
    pub fn cause(&self) -> Option<&str> {
        self.wording.cause()
    }

    pub fn help(&self) -> Option<&str> {
        self.wording.help()
    }

    pub fn origin(&self) -> Location {
        self.origin
    }

    pub fn reported_through(&self) -> &[Location] {
        &self.reported_through
    }

    pub fn related_locations(&self) -> &[Location] {
        &self.related_locations
    }

    pub fn fixes(&self) -> &[Fix] {
        &self.fixes
    }
}

/// One finding that many reports name, each with locations and fixes of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedDiagnostic {
    first_report: Diagnostic,
    locations_of_every_report: Option<LocationsOfEveryReport>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LocationsOfEveryReport {
    found_inside: DistinctValues<Location>,
    reported_through: DistinctValues<Location>,
    related_locations: DistinctValues<Location>,
    finding_of_each_place: Vec<MergedDiagnostic>,
}

impl MergedDiagnostic {
    pub fn new(first_report: Diagnostic) -> Self {
        Self {
            first_report,
            locations_of_every_report: None,
        }
    }

    pub fn first_report(&self) -> &Diagnostic {
        &self.first_report
    }

    pub fn add(&mut self, report: &Diagnostic) {
        let first = &mut self.first_report;
        let locations =
            self.locations_of_every_report
                .get_or_insert_with(|| LocationsOfEveryReport {
                    found_inside: first.found_inside.iter().copied().collect(),
                    reported_through: first.reported_through.iter().copied().collect(),
                    related_locations: first.related_locations.iter().copied().collect(),
                    finding_of_each_place: std::mem::take(&mut first.finding_of_each_place)
                        .into_iter()
                        .map(Self::new)
                        .collect(),
                });
        for (known, reported) in [
            (&mut locations.found_inside, &report.found_inside),
            (&mut locations.reported_through, &report.reported_through),
            (&mut locations.related_locations, &report.related_locations),
        ] {
            known.extend(reported.iter().copied());
        }
        let places_of_the_report: HashMap<(Location, &DiagnosticWording), &Diagnostic> = report
            .finding_of_each_place
            .iter()
            .rev()
            .map(|place| ((place.origin, &place.wording), place))
            .collect();
        for place in &mut locations.finding_of_each_place {
            let known = place.first_report();
            let same_place = places_of_the_report.get(&(known.origin, &known.wording));
            if let Some(same_place) = same_place.copied() {
                place.add(same_place);
            }
        }
        for fix in &report.fixes {
            if !first.fixes.contains(fix) {
                first.fixes.push(fix.clone());
            }
        }
    }

    /// The first report with the locations and the fixes of every report. A finding with more than
    /// one report holds the calls and the related locations in ascending order.
    pub fn into_diagnostic(self) -> Diagnostic {
        let mut merged = self.first_report;
        if let Some(locations) = self.locations_of_every_report {
            merged.found_inside = locations.found_inside.into_vec();
            merged.reported_through = locations.reported_through.into_vec();
            merged.reported_through.sort_unstable();
            merged.related_locations = locations.related_locations.into_vec();
            merged.related_locations.sort_unstable();
            merged.finding_of_each_place = locations
                .finding_of_each_place
                .into_iter()
                .map(Self::into_diagnostic)
                .collect();
        }
        merged
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FixApplicability;
    use crate::locations_and_edits_for_tests::edit;
    use crate::locations_and_edits_for_tests::location;

    #[derive(Default)]
    struct CountedBytes(usize);

    impl Hasher for CountedBytes {
        fn finish(&self) -> u64 {
            0
        }

        fn write(&mut self, bytes: &[u8]) {
            self.0 += bytes.len();
        }
    }

    #[test]
    fn the_hash_of_a_wording_reads_no_more_of_a_help_text_that_is_a_hundred_times_as_long() {
        let hashed_bytes = [1000, 100_000].map(|length| {
            let mut counted = CountedBytes::default();
            DiagnosticWording::stating("statement")
                .with_help("a".repeat(length))
                .hash(&mut counted);
            counted.0
        });
        similar_asserts::assert_eq!(actual: hashed_bytes[1], expected: hashed_bytes[0]);
    }

    #[test]
    fn severity_orders_from_information_to_error() {
        assert!(Severity::Information < Severity::Warning);
        assert!(Severity::Warning < Severity::Error);
    }

    #[test]
    fn a_diagnostic_keeps_its_origin_and_the_locations_it_was_reported_through() {
        let fix = Fix::new("Pin it", FixApplicability::NeedsReview, vec![edit(1, 0, 2)]).unwrap();
        let diagnostic = Diagnostic::new(
            RuleId::new("invalid-input-id").unwrap(),
            DiagnosticCode::new("invalid-input-id").unwrap(),
            Severity::Error,
            location(2, 10, 14),
            "input id starts with a digit",
        )
        .with_reported_through(location(1, 40, 46))
        .with_fix(fix.clone());
        similar_asserts::assert_eq!(actual: diagnostic.rule().as_str(), expected: "invalid-input-id");
        similar_asserts::assert_eq!(actual: diagnostic.code().to_string(), expected: "invalid-input-id");
        similar_asserts::assert_eq!(actual: diagnostic.severity(), expected: Severity::Error);
        similar_asserts::assert_eq!(actual: diagnostic.message(), expected: "input id starts with a digit");
        similar_asserts::assert_eq!(actual: diagnostic.origin(), expected: location(2, 10, 14));
        similar_asserts::assert_eq!(actual: diagnostic.reported_through(), expected: [location(1, 40, 46)]);
        similar_asserts::assert_eq!(
            actual: diagnostic
                .clone()
                .with_reported_through(location(3, 5, 9))
                .without_reported_through(&[location(1, 40, 46)])
                .reported_through(),
            expected: [location(3, 5, 9)]
        );
        similar_asserts::assert_eq!(actual: diagnostic.related_locations(), expected: []);
        similar_asserts::assert_eq!(
            actual: diagnostic
                .clone()
                .with_related_location(location(2, 0, 4))
                .related_locations(),
            expected: [location(2, 0, 4)]
        );
        similar_asserts::assert_eq!(actual: diagnostic.fixes(), expected: [fix]);
        similar_asserts::assert_eq!(actual: diagnostic.blocking(), expected: Blocking::BlocksTheCheck);
        let lowered = diagnostic.with_severity(Severity::Information);
        similar_asserts::assert_eq!(actual: lowered.severity(), expected: Severity::Information);
        similar_asserts::assert_eq!(actual: lowered.message(), expected: "input id starts with a digit");
        let reported = lowered.with_blocking(Blocking::ReportedWithoutBlocking);
        similar_asserts::assert_eq!(actual: reported.blocking(), expected: Blocking::ReportedWithoutBlocking);
        similar_asserts::assert_eq!(actual: reported.severity(), expected: Severity::Information);
    }

    #[test]
    fn a_diagnostic_keeps_the_github_rejection_and_the_reported_text_of_its_finding() {
        let accepted = Diagnostic::new(
            RuleId::new("syntax-check").unwrap(),
            DiagnosticCode::new("unknown-key").unwrap(),
            Severity::Warning,
            location(0, 3, 9),
            "unknown key",
        );
        similar_asserts::assert_eq!(
            actual: (accepted.github_rejection(), accepted.reported_text()),
            expected: (None, None)
        );
        let rejected = accepted
            .clone()
            .with_github_rejection(Some(GithubRejection::WhenGithubLoadsTheFile));
        let ignored = accepted.with_reported_text(Some(ReportedText::WithoutEffect));
        similar_asserts::assert_eq!(
            actual: (
                rejected.github_rejection(),
                rejected.reported_text(),
                ignored.github_rejection(),
                ignored.reported_text(),
            ),
            expected: (
                Some(GithubRejection::WhenGithubLoadsTheFile),
                None,
                None,
                Some(ReportedText::WithoutEffect),
            )
        );
    }

    #[test]
    fn a_finding_merged_with_another_report_of_it_holds_each_location_and_each_fix_once() {
        let titled = |title: &str| {
            Fix::new(title, FixApplicability::NeedsReview, vec![edit(1, 0, 2)]).unwrap()
        };
        let finding = Diagnostic::new(
            RuleId::new("sample-rule").unwrap(),
            DiagnosticCode::new("sample-code").unwrap(),
            Severity::Error,
            location(1, 0, 1),
            "sample",
        );
        let first_report = finding
            .clone()
            .with_place_found_inside(location(3, 8, 9))
            .with_reported_through(location(1, 7, 8))
            .with_related_location(location(2, 3, 5))
            .with_fix(titled("Pin it"));
        let second_report = finding
            .clone()
            .with_place_found_inside(location(3, 0, 1))
            .with_place_found_inside(location(3, 8, 9))
            .with_reported_through(location(1, 5, 6))
            .with_reported_through(location(1, 7, 8))
            .with_related_location(location(2, 3, 5))
            .with_related_location(location(2, 0, 2))
            .with_fix(titled("Remove it"))
            .with_fix(titled("Pin it"));
        let mut merged = MergedDiagnostic::new(first_report);
        merged.add(&second_report);
        similar_asserts::assert_eq!(
            actual: merged.into_diagnostic(),
            expected: finding
                .with_place_found_inside(location(3, 8, 9))
                .with_place_found_inside(location(3, 0, 1))
                .with_reported_through(location(1, 5, 6))
                .with_reported_through(location(1, 7, 8))
                .with_related_location(location(2, 0, 2))
                .with_related_location(location(2, 3, 5))
                .with_fix(titled("Pin it"))
                .with_fix(titled("Remove it"))
        );
    }

    #[test]
    fn the_finding_of_each_place_is_merged_with_the_other_report_of_that_place() {
        let at = |start: u32| {
            Diagnostic::new(
                RuleId::new("sample-rule").unwrap(),
                DiagnosticCode::new("sample-code").unwrap(),
                Severity::Error,
                location(1, start, start + 1),
                "sample",
            )
        };
        let report_through = |call: Location, places: &[u32]| {
            at(0)
                .standing_for(places.iter().copied().map(at).collect())
                .with_reported_through(call)
        };
        let (first_call, second_call) = (location(2, 5, 6), location(2, 7, 8));
        let mut merged = MergedDiagnostic::new(report_through(first_call, &[10, 20]));
        merged.add(&report_through(second_call, &[20]));
        similar_asserts::assert_eq!(
            actual: merged.into_diagnostic().finding_of_each_place(),
            expected: [
                at(10).with_reported_through(first_call),
                at(20)
                    .with_reported_through(first_call)
                    .with_reported_through(second_call),
            ]
        );
    }

    #[test]
    fn only_an_error_that_blocks_the_check_fails_it() {
        let error = Diagnostic::new(
            RuleId::new("sample-rule").unwrap(),
            DiagnosticCode::new("sample-code").unwrap(),
            Severity::Error,
            location(1, 0, 1),
            "sample",
        );
        assert!(error.fails_the_check());
        assert!(
            !error
                .clone()
                .with_blocking(Blocking::ReportedWithoutBlocking)
                .fails_the_check()
        );
        assert!(
            !error
                .clone()
                .with_severity(Severity::Warning)
                .fails_the_check()
        );
        assert!(!error.with_severity(Severity::Information).fails_the_check());
    }
}
