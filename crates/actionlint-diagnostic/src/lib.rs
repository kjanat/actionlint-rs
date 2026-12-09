use std::error::Error;
use std::fmt;

use actionlint_source_text::{SourceId, Span};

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidIdentifier {
    pub kind: &'static str,
    pub text: String,
}

impl fmt::Display for InvalidIdentifier {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?} is an invalid {}", self.text, self.kind)
    }
}

impl Error for InvalidIdentifier {}

fn is_lowercase_words_joined_by_hyphens(text: &str) -> bool {
    let mut characters = text.chars();
    let starts_with_lowercase_letter = characters
        .next()
        .is_some_and(|first| first.is_ascii_lowercase());
    let rest_is_valid = characters.all(|character| {
        character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
    });
    starts_with_lowercase_letter && rest_is_valid && !text.ends_with('-')
}

const NAMESPACE_SEPARATOR: char = ':';

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RuleNamespace(Box<str>);

impl RuleNamespace {
    pub fn new(text: &str) -> Result<Self, InvalidIdentifier> {
        if is_lowercase_words_joined_by_hyphens(text) {
            Ok(Self(text.into()))
        } else {
            Err(InvalidIdentifier {
                kind: "rule namespace",
                text: text.to_owned(),
            })
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RuleNamespace {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RuleId(Box<str>);

impl RuleId {
    pub fn new(text: &str) -> Result<Self, InvalidIdentifier> {
        if is_lowercase_words_joined_by_hyphens(text) {
            Ok(Self(text.into()))
        } else {
            Err(InvalidIdentifier {
                kind: "rule id",
                text: text.to_owned(),
            })
        }
    }

    pub fn in_namespace(namespace: &RuleNamespace, local: &Self) -> Self {
        Self(format!("{namespace}{NAMESPACE_SEPARATOR}{local}").into())
    }

    pub fn namespace(&self) -> Option<&str> {
        self.0
            .split_once(NAMESPACE_SEPARATOR)
            .map(|(namespace, _)| namespace)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RuleId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DiagnosticCode(Box<str>);

impl DiagnosticCode {
    pub fn new(text: &str) -> Result<Self, InvalidIdentifier> {
        let mut characters = text.chars();
        let starts_with_letter_or_digit = characters
            .next()
            .is_some_and(|first| first.is_ascii_alphanumeric());
        let rest_is_valid = characters
            .all(|character| character.is_ascii_alphanumeric() || "-_.".contains(character));
        if starts_with_letter_or_digit && rest_is_valid {
            Ok(Self(text.into()))
        } else {
            Err(InvalidIdentifier {
                kind: "diagnostic code",
                text: text.to_owned(),
            })
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DiagnosticCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Location {
    pub source: SourceId,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FixApplicability {
    Safe,
    NeedsReview,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    pub location: Location,
    pub replacement: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidFix {
    NoEdits,
    OverlappingEdits { first: Location, second: Location },
}

impl fmt::Display for InvalidFix {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoEdits => formatter.write_str("a fix needs at least one edit"),
            Self::OverlappingEdits { first, second } => write!(
                formatter,
                "edits at bytes {}..{} and {}..{} of source {} overlap",
                first.span.start().to_u32(),
                first.span.end().to_u32(),
                second.span.start().to_u32(),
                second.span.end().to_u32(),
                first.source.index()
            ),
        }
    }
}

impl Error for InvalidFix {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    title: String,
    applicability: FixApplicability,
    edits: Vec<TextEdit>,
}

impl Fix {
    pub fn new(
        title: impl Into<String>,
        applicability: FixApplicability,
        mut edits: Vec<TextEdit>,
    ) -> Result<Self, InvalidFix> {
        if edits.is_empty() {
            return Err(InvalidFix::NoEdits);
        }
        edits.sort_by_key(|edit| edit.location);
        for pair in edits.windows(2) {
            let (first, second) = (pair[0].location, pair[1].location);
            let insertions_at_one_offset = first.span.is_empty() && first.span == second.span;
            if first.source == second.source
                && (first.span.overlaps(second.span) || insertions_at_one_offset)
            {
                return Err(InvalidFix::OverlappingEdits { first, second });
            }
        }
        Ok(Self {
            title: title.into(),
            applicability,
            edits,
        })
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn applicability(&self) -> FixApplicability {
        self.applicability
    }

    pub fn edits(&self) -> &[TextEdit] {
        &self.edits
    }
}

/// The words of a finding: a statement of what is wrong, and an optional help text that says
/// what to do about it or what is valid instead.
///
/// A report shows the two parts apart, so a rule writes each part as its own text.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DiagnosticWording {
    statement: String,
    help: Option<String>,
}

impl DiagnosticWording {
    pub fn stating(statement: impl Into<String>) -> Self {
        Self {
            statement: statement.into(),
            help: None,
        }
    }

    #[must_use]
    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    pub fn statement(&self) -> &str {
        &self.statement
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
    reported_through: Vec<Location>,
    related_locations: Vec<Location>,
    fixes: Vec<Fix>,
    blocking: Blocking,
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
            reported_through: Vec::new(),
            related_locations: Vec::new(),
            fixes: Vec::new(),
            blocking: Blocking::BlocksTheCheck,
        }
    }

    pub fn with_reported_through(mut self, location: Location) -> Self {
        self.reported_through.push(location);
        self
    }

    pub fn without_reported_through(mut self, removed: &[Location]) -> Self {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncompleteRuleAnalysis {
    pub rule: RuleId,
    pub location_lacking_facts: Location,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Completeness {
    reasons_for_incompleteness: Vec<String>,
    incomplete_rule_analyses: Vec<IncompleteRuleAnalysis>,
}

impl Completeness {
    pub fn complete() -> Self {
        Self::default()
    }

    pub fn incomplete(reason: impl Into<String>) -> Self {
        Self {
            reasons_for_incompleteness: vec![reason.into()],
            incomplete_rule_analyses: Vec::new(),
        }
    }

    pub fn with_incomplete_rule_analysis(mut self, analysis: IncompleteRuleAnalysis) -> Self {
        if !self.incomplete_rule_analyses.contains(&analysis) {
            self.incomplete_rule_analyses.push(analysis);
        }
        self
    }

    pub fn is_complete(&self) -> bool {
        self.reasons_for_incompleteness.is_empty() && self.incomplete_rule_analyses.is_empty()
    }

    pub fn reasons_for_incompleteness(&self) -> &[String] {
        &self.reasons_for_incompleteness
    }

    pub fn incomplete_rule_analyses(&self) -> &[IncompleteRuleAnalysis] {
        &self.incomplete_rule_analyses
    }

    pub fn combined_with(mut self, other: Self) -> Self {
        self.reasons_for_incompleteness
            .extend(other.reasons_for_incompleteness);
        other
            .incomplete_rule_analyses
            .into_iter()
            .fold(self, Self::with_incomplete_rule_analysis)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed<T> {
    pub value: Option<T>,
    pub diagnostics: Vec<Diagnostic>,
    pub completeness: Completeness,
}

impl<T> Parsed<T> {
    pub fn complete(value: T) -> Self {
        Self {
            value: Some(value),
            diagnostics: Vec::new(),
            completeness: Completeness::complete(),
        }
    }

    pub fn map<U>(self, transform: impl FnOnce(T) -> U) -> Parsed<U> {
        Parsed {
            value: self.value.map(transform),
            diagnostics: self.diagnostics,
            completeness: self.completeness,
        }
    }
}

#[cfg(test)]
mod tests {
    use actionlint_source_text::ByteOffset;

    use super::*;

    fn location(source: u32, start: u32, end: u32) -> Location {
        Location {
            source: SourceId::new(source),
            span: Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap(),
        }
    }

    fn edit(source: u32, start: u32, end: u32) -> TextEdit {
        TextEdit {
            location: location(source, start, end),
            replacement: "x".to_owned(),
        }
    }

    #[test]
    fn rule_ids_are_lowercase_words_joined_by_hyphens() {
        assert_eq!(
            RuleId::new("unpinned-reference").unwrap().as_str(),
            "unpinned-reference"
        );
        assert_eq!(RuleId::new("sha256").unwrap().to_string(), "sha256");
        for invalid in ["", "Unpinned", "9lives", "-lead", "trail-", "a_b", "a/b"] {
            let error = RuleId::new(invalid).unwrap_err();
            assert_eq!(error.kind, "rule id");
            assert_eq!(error.text, invalid);
        }
    }

    #[test]
    fn a_namespaced_rule_id_cannot_equal_a_rule_id_without_a_namespace() {
        let namespace = RuleNamespace::new("example").unwrap();
        let local = RuleId::new("step-name-required").unwrap();
        let namespaced = RuleId::in_namespace(&namespace, &local);
        assert_eq!(namespaced.as_str(), "example:step-name-required");
        assert_eq!(namespaced.namespace(), Some("example"));
        assert_eq!(local.namespace(), None);
        assert_eq!(namespace.to_string(), "example");
        assert_eq!(namespace.as_str(), "example");
        assert!(RuleId::new(namespaced.as_str()).is_err());
        for invalid in ["", "Example", "a:b", "trail-", "a_b"] {
            let error = RuleNamespace::new(invalid).unwrap_err();
            assert_eq!(error.kind, "rule namespace");
            assert_eq!(error.text, invalid);
        }
    }

    #[test]
    fn diagnostic_codes_accept_tool_codes_and_reject_separators_first() {
        for valid in ["SC2086", "unknown-key", "E501", "a.b_c", "2xx"] {
            assert_eq!(DiagnosticCode::new(valid).unwrap().as_str(), valid);
        }
        for invalid in ["", "-lead", "a b", "a/b", ".dot"] {
            assert_eq!(
                DiagnosticCode::new(invalid).unwrap_err().kind,
                "diagnostic code"
            );
        }
        assert_eq!(
            DiagnosticCode::new("a b").unwrap_err().to_string(),
            "\"a b\" is an invalid diagnostic code"
        );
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
        assert_eq!(diagnostic.rule().as_str(), "invalid-input-id");
        assert_eq!(diagnostic.code().to_string(), "invalid-input-id");
        assert_eq!(diagnostic.severity(), Severity::Error);
        assert_eq!(diagnostic.message(), "input id starts with a digit");
        assert_eq!(diagnostic.origin(), location(2, 10, 14));
        assert_eq!(diagnostic.reported_through(), [location(1, 40, 46)]);
        assert_eq!(
            diagnostic
                .clone()
                .with_reported_through(location(3, 5, 9))
                .without_reported_through(&[location(1, 40, 46)])
                .reported_through(),
            [location(3, 5, 9)]
        );
        assert_eq!(diagnostic.related_locations(), []);
        assert_eq!(
            diagnostic
                .clone()
                .with_related_location(location(2, 0, 4))
                .related_locations(),
            [location(2, 0, 4)]
        );
        assert_eq!(diagnostic.fixes(), [fix]);
        assert_eq!(diagnostic.blocking(), Blocking::BlocksTheCheck);
        let lowered = diagnostic.with_severity(Severity::Information);
        assert_eq!(lowered.severity(), Severity::Information);
        assert_eq!(lowered.message(), "input id starts with a digit");
        let reported = lowered.with_blocking(Blocking::ReportedWithoutBlocking);
        assert_eq!(reported.blocking(), Blocking::ReportedWithoutBlocking);
        assert_eq!(reported.severity(), Severity::Information);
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

    #[test]
    fn a_fix_sorts_its_edits_and_exposes_its_parts() {
        let fix = Fix::new(
            "Rename",
            FixApplicability::Safe,
            vec![edit(1, 8, 9), edit(1, 0, 2), edit(0, 5, 6)],
        )
        .unwrap();
        assert_eq!(fix.title(), "Rename");
        assert_eq!(fix.applicability(), FixApplicability::Safe);
        assert_eq!(fix.edits(), [edit(0, 5, 6), edit(1, 0, 2), edit(1, 8, 9)]);
    }

    #[test]
    fn a_fix_rejects_no_edits_and_overlapping_edits() {
        assert_eq!(
            Fix::new("Empty", FixApplicability::Safe, Vec::new()),
            Err(InvalidFix::NoEdits)
        );
        assert_eq!(
            Fix::new(
                "Overlap",
                FixApplicability::Safe,
                vec![edit(1, 2, 6), edit(1, 5, 7)]
            ),
            Err(InvalidFix::OverlappingEdits {
                first: location(1, 2, 6),
                second: location(1, 5, 7)
            })
        );
        assert!(
            Fix::new(
                "Two insertions at one offset",
                FixApplicability::Safe,
                vec![edit(1, 4, 4), edit(1, 4, 4)]
            )
            .is_err()
        );
    }

    #[test]
    fn a_fix_accepts_adjacent_edits_and_equal_spans_in_different_sources() {
        assert!(
            Fix::new(
                "Adjacent",
                FixApplicability::Safe,
                vec![edit(1, 2, 5), edit(1, 5, 7)]
            )
            .is_ok()
        );
        assert!(
            Fix::new(
                "Two files",
                FixApplicability::Safe,
                vec![edit(1, 2, 5), edit(2, 2, 5)]
            )
            .is_ok()
        );
    }

    #[test]
    fn invalid_fix_messages_name_the_cause() {
        assert_eq!(
            InvalidFix::NoEdits.to_string(),
            "a fix needs at least one edit"
        );
        let overlap = InvalidFix::OverlappingEdits {
            first: location(3, 2, 6),
            second: location(3, 5, 7),
        };
        assert_eq!(
            overlap.to_string(),
            "edits at bytes 2..6 and 5..7 of source 3 overlap"
        );
    }

    #[test]
    fn completeness_collects_reasons_when_combined() {
        assert!(Completeness::complete().is_complete());
        let combined = Completeness::incomplete("remote action unavailable")
            .combined_with(Completeness::complete())
            .combined_with(Completeness::incomplete("plugin timed out"));
        assert!(!combined.is_complete());
        assert_eq!(
            combined.reasons_for_incompleteness(),
            ["remote action unavailable", "plugin timed out"]
        );
    }

    #[test]
    fn completeness_keeps_each_incomplete_rule_analysis_once() {
        let unknown_input = IncompleteRuleAnalysis {
            rule: RuleId::new("unknown-input").unwrap(),
            location_lacking_facts: location(0, 3, 22),
        };
        let required_input = IncompleteRuleAnalysis {
            rule: RuleId::new("required-input").unwrap(),
            location_lacking_facts: location(0, 3, 22),
        };
        let first = Completeness::complete().with_incomplete_rule_analysis(unknown_input.clone());
        assert!(!first.is_complete());
        assert_eq!(first.reasons_for_incompleteness(), [] as [String; 0]);
        let combined = first.combined_with(
            Completeness::complete()
                .with_incomplete_rule_analysis(unknown_input.clone())
                .with_incomplete_rule_analysis(required_input.clone()),
        );
        assert_eq!(
            combined.incomplete_rule_analyses(),
            [unknown_input, required_input]
        );
    }

    #[test]
    fn a_syntax_diagnostic_leaves_a_parse_complete() {
        let diagnostic = Diagnostic::new(
            RuleId::new("syntax-check").unwrap(),
            DiagnosticCode::new("unused-anchor").unwrap(),
            Severity::Error,
            location(0, 3, 5),
            "anchor \"a\" is defined and unused",
        );
        let parsed = Parsed {
            value: Some(41),
            diagnostics: vec![diagnostic],
            completeness: Completeness::complete(),
        };
        let mapped = parsed.map(|value| value + 1);
        assert_eq!(mapped.value, Some(42));
        assert_eq!(mapped.diagnostics.len(), 1);
        assert!(mapped.completeness.is_complete());
        assert_eq!(Parsed::complete("tree").value, Some("tree"));
    }
}
