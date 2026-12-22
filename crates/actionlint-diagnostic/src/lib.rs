use std::error::Error;
use std::fmt;

use actionlint_source_text::{SourceId, Span};

mod close_spelling;

pub use crate::close_spelling::{
    CloseSpelling, MOST_EDITS_TO_A_CLOSE_SPELLING, SpellingDifference, single_close_spelling,
    spelling_difference,
};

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

/// Where GitHub reads the place of a finding that it rejects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EvaluationPoint {
    /// GitHub rejects the workflow file, or fails the run at startup before any job.
    WorkflowLoad,
    /// The runner loads the action manifest and fails the step that uses the action.
    ActionLoadAtTheUsingStep,
    /// The runner sets up the job and fails it before its first step.
    JobSetUp,
    /// The runner evaluates the `env` or `if` of a step and fails the step.
    StepEnvironmentOrCondition,
    /// The runner runs the step and fails it.
    StepRun,
}

/// What the text under a finding is to its reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ReportedText {
    /// GitHub or the linter ignores the text, or nothing uses it. An editor fades it.
    WithoutEffect,
    /// The text uses a deprecated feature. An editor strikes it through.
    Deprecated,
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

/// The lifecycle event of a finding and the policies whose notifications have started, as the
/// `lifecycle` object of a Go report carries them.
///
/// - [`diagnostic.go`, lines 40 to 58][go-report]
///
/// [go-report]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/results/diagnostic.go#L40-L58
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LifecycleReport {
    pub subject: String,
    pub name: String,
    pub event: String,
    pub source: String,
    pub announced_on: Option<String>,
    pub effective_on: Option<String>,
    pub as_of: String,
    pub policies: Vec<LifecyclePolicyReport>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LifecyclePolicyReport {
    pub id: String,
    pub description: String,
    pub origin: String,
    pub severity: Severity,
    pub starts_on: String,
    pub enforcement: LifecyclePolicyEnforcement,
}

/// A project policy is optional: the project can lower or suppress the finding. An enforced
/// policy is required.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifecyclePolicyEnforcement {
    Optional,
    Required,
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
    github_rejection: Option<GithubRejection>,
    reported_text: Option<ReportedText>,
    lifecycle: Option<Box<LifecycleReport>>,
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
            github_rejection: None,
            reported_text: None,
            lifecycle: None,
        }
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
    pub unchecked_location: Location,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnevaluatedPlace {
    pub rule: RuleId,
    pub explanation: String,
    pub document: String,
    pub location: Location,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnevaluatedReason<'completeness> {
    pub explanation: &'completeness str,
    pub document: &'completeness str,
}

impl fmt::Display for UnevaluatedReason<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} in {}", self.explanation, self.document)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct UnevaluatedPlacesOfOneReason {
    rules: Vec<RuleId>,
    explanation: String,
    document: String,
    locations: Vec<Location>,
}

fn unevaluated_places_by_reason(notes: &[UnevaluatedPlace]) -> Vec<UnevaluatedPlacesOfOneReason> {
    let mut merged: Vec<UnevaluatedPlacesOfOneReason> = Vec::new();
    for note in notes {
        let index = match merged.iter().position(|skipped| {
            skipped.explanation == note.explanation && skipped.document == note.document
        }) {
            Some(index) => index,
            None => {
                merged.push(UnevaluatedPlacesOfOneReason {
                    rules: Vec::new(),
                    explanation: note.explanation.clone(),
                    document: note.document.clone(),
                    locations: Vec::new(),
                });
                merged.len() - 1
            }
        };
        let skipped = &mut merged[index];
        if let Err(position) = skipped.rules.binary_search(&note.rule) {
            skipped.rules.insert(position, note.rule.clone());
        }
        if let Err(position) = skipped.locations.binary_search(&note.location) {
            skipped.locations.insert(position, note.location);
        }
    }
    merged
}

/// The rules whose findings a reason for incompleteness leaves out.
#[derive(Debug, Clone, PartialEq, Eq)]
enum AffectedRules {
    Every,
    Listed(Vec<RuleId>),
}

impl AffectedRules {
    fn joined_with(self, other: Self) -> Self {
        match (self, other) {
            (Self::Listed(mut rules), Self::Listed(others)) => {
                for rule in others {
                    if let Err(position) = rules.binary_search(&rule) {
                        rules.insert(position, rule);
                    }
                }
                Self::Listed(rules)
            }
            (Self::Every, _) | (_, Self::Every) => Self::Every,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LocatedReason {
    reason: String,
    locations: Vec<Location>,
    affected_rules: AffectedRules,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IncompletenessNote<'completeness> {
    Reason {
        reason: &'completeness str,
        locations: &'completeness [Location],
    },
    Unevaluated {
        rules: &'completeness [RuleId],
        reason: UnevaluatedReason<'completeness>,
        locations: &'completeness [Location],
    },
}

impl fmt::Display for IncompletenessNote<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reason { reason, .. } => formatter.write_str(reason),
            Self::Unevaluated { rules, reason, .. } => match rules {
                [] => write!(formatter, "{reason}"),
                [rule] => write!(formatter, "rule {rule} {reason}"),
                [earlier @ .., last] => {
                    formatter.write_str("rules ")?;
                    for (index, rule) in earlier.iter().enumerate() {
                        if index > 0 {
                            formatter.write_str(", ")?;
                        }
                        write!(formatter, "{rule}")?;
                    }
                    write!(formatter, " and {last} {reason}")
                }
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Completeness {
    reasons_for_incompleteness: Vec<LocatedReason>,
    unevaluated_places: Vec<UnevaluatedPlace>,
    unevaluated_places_by_reason: Vec<UnevaluatedPlacesOfOneReason>,
    incomplete_rule_analyses: Vec<IncompleteRuleAnalysis>,
}

impl Completeness {
    pub fn complete() -> Self {
        Self::default()
    }

    pub fn incomplete(reason: impl Into<String>) -> Self {
        Self::complete().with_reason(reason.into(), &[], AffectedRules::Every)
    }

    pub fn incomplete_at(reason: impl Into<String>, location: Location) -> Self {
        Self::complete().with_reason(reason.into(), &[location], AffectedRules::Every)
    }

    /// A reason that leaves out only the findings of `rules`. It goes away when
    /// [`Completeness::retaining_rules`] keeps none of them.
    pub fn incomplete_for_rules_at(
        reason: impl Into<String>,
        rules: &[RuleId],
        location: Location,
    ) -> Self {
        let mut listed = rules.to_vec();
        listed.sort();
        listed.dedup();
        Self::complete().with_reason(reason.into(), &[location], AffectedRules::Listed(listed))
    }

    fn with_reason(
        mut self,
        reason: String,
        locations: &[Location],
        affected_rules: AffectedRules,
    ) -> Self {
        let index = match self
            .reasons_for_incompleteness
            .iter()
            .position(|located| located.reason == reason)
        {
            Some(index) => index,
            None => {
                self.reasons_for_incompleteness.push(LocatedReason {
                    reason,
                    locations: Vec::new(),
                    affected_rules: AffectedRules::Listed(Vec::new()),
                });
                self.reasons_for_incompleteness.len() - 1
            }
        };
        let located = &mut self.reasons_for_incompleteness[index];
        located.affected_rules =
            std::mem::replace(&mut located.affected_rules, AffectedRules::Every)
                .joined_with(affected_rules);
        for location in locations {
            if let Err(position) = located.locations.binary_search(location) {
                located.locations.insert(position, *location);
            }
        }
        self
    }

    pub fn with_unevaluated_place(mut self, note: UnevaluatedPlace) -> Self {
        if !self.unevaluated_places.contains(&note) {
            self.unevaluated_places.push(note);
            self.unevaluated_places_by_reason =
                unevaluated_places_by_reason(&self.unevaluated_places);
        }
        self
    }

    pub fn retaining_rules(mut self, keeps: impl Fn(&RuleId) -> bool) -> Self {
        self.reasons_for_incompleteness
            .retain_mut(|located| match &mut located.affected_rules {
                AffectedRules::Every => true,
                AffectedRules::Listed(rules) => {
                    rules.retain(|rule| keeps(rule));
                    !rules.is_empty()
                }
            });
        self.unevaluated_places.retain(|note| keeps(&note.rule));
        self.unevaluated_places_by_reason = unevaluated_places_by_reason(&self.unevaluated_places);
        self.incomplete_rule_analyses
            .retain(|analysis| keeps(&analysis.rule));
        self
    }

    /// Keeps the reasons that leave out a whole piece of the check, such as an action that could
    /// not be downloaded. A note on one value or one script goes away.
    pub fn without_notes_on_single_places(mut self) -> Self {
        self.reasons_for_incompleteness
            .retain(|located| located.affected_rules == AffectedRules::Every);
        self.unevaluated_places.clear();
        self.unevaluated_places_by_reason.clear();
        self
    }

    pub fn with_incomplete_rule_analysis(mut self, analysis: IncompleteRuleAnalysis) -> Self {
        if !self.incomplete_rule_analyses.contains(&analysis) {
            self.incomplete_rule_analyses.push(analysis);
        }
        self
    }

    pub fn is_complete(&self) -> bool {
        self.reasons_for_incompleteness.is_empty()
            && self.unevaluated_places_by_reason.is_empty()
            && self.incomplete_rule_analyses.is_empty()
    }

    pub fn notes(&self) -> Vec<IncompletenessNote<'_>> {
        self.reasons_for_incompleteness
            .iter()
            .map(|located| IncompletenessNote::Reason {
                reason: &located.reason,
                locations: &located.locations,
            })
            .chain(self.unevaluated_places_by_reason.iter().map(|skipped| {
                IncompletenessNote::Unevaluated {
                    rules: &skipped.rules,
                    reason: UnevaluatedReason {
                        explanation: &skipped.explanation,
                        document: &skipped.document,
                    },
                    locations: &skipped.locations,
                }
            }))
            .collect()
    }

    pub fn reasons_for_incompleteness(&self) -> Vec<String> {
        self.notes().iter().map(ToString::to_string).collect()
    }

    pub fn incomplete_rule_analyses(&self) -> &[IncompleteRuleAnalysis] {
        &self.incomplete_rule_analyses
    }

    pub fn combined_with(self, other: Self) -> Self {
        let with_reasons =
            other
                .reasons_for_incompleteness
                .into_iter()
                .fold(self, |completeness, located| {
                    completeness.with_reason(
                        located.reason,
                        &located.locations,
                        located.affected_rules,
                    )
                });
        let combined = other
            .unevaluated_places
            .into_iter()
            .fold(with_reasons, Self::with_unevaluated_place);
        other
            .incomplete_rule_analyses
            .into_iter()
            .fold(combined, Self::with_incomplete_rule_analysis)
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
        similar_asserts::assert_eq!(
            actual: RuleId::new("unpinned-reference").unwrap().as_str(),
            expected: "unpinned-reference"
        );
        similar_asserts::assert_eq!(
            actual: RuleId::new("sha256").unwrap().to_string(),
            expected: "sha256"
        );
        let invalid = ["", "Unpinned", "9lives", "-lead", "trail-", "a_b", "a/b"];
        let errors: Vec<(&str, Option<InvalidIdentifier>)> = invalid
            .iter()
            .map(|text| (*text, RuleId::new(text).err()))
            .collect();
        let expected: Vec<(&str, Option<InvalidIdentifier>)> = invalid
            .iter()
            .map(|text| {
                (
                    *text,
                    Some(InvalidIdentifier {
                        kind: "rule id",
                        text: (*text).to_owned(),
                    }),
                )
            })
            .collect();
        similar_asserts::assert_eq!(actual: errors, expected: expected);
        similar_asserts::assert_eq!(
            actual: RuleId::new("Invalid").unwrap_err().to_string(),
            expected: "\"Invalid\" is an invalid rule id"
        );
    }

    #[test]
    fn a_namespaced_rule_id_cannot_equal_a_rule_id_without_a_namespace() {
        let namespace = RuleNamespace::new("example").unwrap();
        let local = RuleId::new("step-name-required").unwrap();
        let namespaced = RuleId::in_namespace(&namespace, &local);
        similar_asserts::assert_eq!(actual: namespaced.as_str(), expected: "example:step-name-required");
        similar_asserts::assert_eq!(actual: namespaced.namespace(), expected: Some("example"));
        similar_asserts::assert_eq!(actual: local.namespace(), expected: None);
        similar_asserts::assert_eq!(actual: namespace.to_string(), expected: "example");
        similar_asserts::assert_eq!(actual: namespace.as_str(), expected: "example");
        assert!(RuleId::new(namespaced.as_str()).is_err());
        for invalid in ["", "Example", "a:b", "trail-", "a_b"] {
            let error = RuleNamespace::new(invalid).unwrap_err();
            similar_asserts::assert_eq!(actual: error.kind, expected: "rule namespace");
            similar_asserts::assert_eq!(actual: error.text, expected: invalid);
        }
    }

    #[test]
    fn diagnostic_codes_accept_tool_codes_and_reject_separators_first() {
        for valid in ["SC2086", "unknown-key", "E501", "a.b_c", "2xx"] {
            similar_asserts::assert_eq!(actual: DiagnosticCode::new(valid).unwrap().as_str(), expected: valid);
        }
        for invalid in ["", "-lead", "a b", "a/b", ".dot"] {
            similar_asserts::assert_eq!(
                actual: DiagnosticCode::new(invalid).unwrap_err().kind,
                expected: "diagnostic code"
            );
        }
        similar_asserts::assert_eq!(
            actual: DiagnosticCode::new("a b").unwrap_err().to_string(),
            expected: "\"a b\" is an invalid diagnostic code"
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
        similar_asserts::assert_eq!(actual: fix.title(), expected: "Rename");
        similar_asserts::assert_eq!(actual: fix.applicability(), expected: FixApplicability::Safe);
        similar_asserts::assert_eq!(actual: fix.edits(), expected: [edit(0, 5, 6), edit(1, 0, 2), edit(1, 8, 9)]);
    }

    #[test]
    fn a_fix_rejects_no_edits_and_overlapping_edits() {
        similar_asserts::assert_eq!(
            actual: Fix::new("Empty", FixApplicability::Safe, Vec::new()),
            expected: Err(InvalidFix::NoEdits)
        );
        similar_asserts::assert_eq!(
            actual: Fix::new(
                "Overlap",
                FixApplicability::Safe,
                vec![edit(1, 2, 6), edit(1, 5, 7)]
            ),
            expected: Err(InvalidFix::OverlappingEdits {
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
        similar_asserts::assert_eq!(
            actual: InvalidFix::NoEdits.to_string(),
            expected: "a fix needs at least one edit"
        );
        let overlap = InvalidFix::OverlappingEdits {
            first: location(3, 2, 6),
            second: location(3, 5, 7),
        };
        similar_asserts::assert_eq!(
            actual: overlap.to_string(),
            expected: "edits at bytes 2..6 and 5..7 of source 3 overlap"
        );
    }

    #[test]
    fn completeness_collects_reasons_when_combined() {
        assert!(Completeness::complete().is_complete());
        let combined = Completeness::incomplete("remote action unavailable")
            .combined_with(Completeness::complete())
            .combined_with(Completeness::incomplete("plugin timed out"));
        assert!(!combined.is_complete());
        similar_asserts::assert_eq!(
            actual: combined.reasons_for_incompleteness(),
            expected: ["remote action unavailable", "plugin timed out"]
        );
    }

    #[test]
    fn reasons_with_one_text_become_one_note_with_every_place_in_source_order() {
        let checkout = "\"actions/checkout@v4\" names no action or workflow file at its ref";
        let later_use = location(0, 40, 59);
        let earlier_use = location(0, 10, 29);
        let other_file = location(1, 5, 24);
        let completeness = Completeness::incomplete_at(checkout, later_use)
            .combined_with(Completeness::incomplete("plugin timed out"))
            .combined_with(Completeness::incomplete_at(checkout, other_file))
            .combined_with(Completeness::incomplete_at(checkout, earlier_use))
            .combined_with(Completeness::incomplete_at(checkout, later_use));
        similar_asserts::assert_eq!(
            actual: completeness.notes(),
            expected: [
                IncompletenessNote::Reason {
                    reason: checkout,
                    locations: &[earlier_use, later_use, other_file],
                },
                IncompletenessNote::Reason {
                    reason: "plugin timed out",
                    locations: &[],
                },
            ]
        );
        similar_asserts::assert_eq!(
            actual: completeness.reasons_for_incompleteness(),
            expected: [checkout, "plugin timed out"]
        );
    }

    #[test]
    fn unevaluated_places_with_one_reason_become_one_note_with_the_rules_and_every_place() {
        let note = |rule: &str, reason: UnevaluatedReason<'_>, place: Location| UnevaluatedPlace {
            rule: RuleId::new(rule).unwrap(),
            explanation: reason.explanation.to_owned(),
            document: reason.document.to_owned(),
            location: place,
        };
        let pwsh = UnevaluatedReason {
            explanation: "cannot check the run scripts under shell \"pwsh\"",
            document: "ci.yml",
        };
        let main_file = UnevaluatedReason {
            explanation: "cannot check runs.main",
            document: "a.yml",
        };
        let first_step = location(0, 10, 20);
        let second_step = location(0, 30, 40);
        let manifest = location(1, 5, 9);
        let completeness = Completeness::incomplete("plugin timed out")
            .with_unevaluated_place(note("shellcheck", pwsh, first_step))
            .combined_with(
                Completeness::complete()
                    .with_unevaluated_place(note("invalid-output-file", pwsh, first_step))
                    .with_unevaluated_place(note("shellcheck", pwsh, second_step))
                    .with_unevaluated_place(note("missing-file", main_file, manifest))
                    .with_unevaluated_place(note("errexit-status", pwsh, second_step)),
            );
        assert!(!completeness.is_complete());
        let rules = |names: &[&str]| -> Vec<RuleId> {
            names
                .iter()
                .map(|name| RuleId::new(name).unwrap())
                .collect()
        };
        let pwsh_rules = rules(&["errexit-status", "invalid-output-file", "shellcheck"]);
        let missing_file_rules = rules(&["missing-file"]);
        similar_asserts::assert_eq!(
            actual: completeness.notes(),
            expected: [
                IncompletenessNote::Reason {
                    reason: "plugin timed out",
                    locations: &[],
                },
                IncompletenessNote::Unevaluated {
                    rules: &pwsh_rules,
                    reason: pwsh,
                    locations: &[first_step, second_step],
                },
                IncompletenessNote::Unevaluated {
                    rules: &missing_file_rules,
                    reason: main_file,
                    locations: &[manifest],
                },
            ]
        );
        let only_invalid_output_file = completeness
            .retaining_rules(|rule| !["shellcheck", "errexit-status"].contains(&rule.as_str()));
        let invalid_output_file_rules = rules(&["invalid-output-file"]);
        similar_asserts::assert_eq!(
            actual: only_invalid_output_file.notes(),
            expected: [
                IncompletenessNote::Reason {
                    reason: "plugin timed out",
                    locations: &[],
                },
                IncompletenessNote::Unevaluated {
                    rules: &invalid_output_file_rules,
                    reason: pwsh,
                    locations: &[first_step],
                },
                IncompletenessNote::Unevaluated {
                    rules: &missing_file_rules,
                    reason: main_file,
                    locations: &[manifest],
                },
            ]
        );
        let only_notes = Completeness::complete()
            .with_unevaluated_place(note("shellcheck", pwsh, first_step))
            .retaining_rules(|rule| rule.as_str() != "shellcheck");
        assert!(only_notes.is_complete());
    }

    #[test]
    fn a_reason_for_listed_rules_goes_with_the_last_of_them() {
        let step = location(0, 3, 22);
        let script_rules = [
            RuleId::new("shellcheck").unwrap(),
            RuleId::new("errexit-status").unwrap(),
        ];
        let completeness = Completeness::incomplete_for_rules_at(
            "\"pwsh\": not checked (no plugin)",
            &script_rules,
            step,
        )
        .combined_with(Completeness::incomplete("plugin timed out"));
        let without_shellcheck = completeness
            .clone()
            .retaining_rules(|rule| rule.as_str() != "shellcheck");
        let without_either = completeness.retaining_rules(|_| false);
        similar_asserts::assert_eq!(
            actual: (
                without_shellcheck.reasons_for_incompleteness(),
                without_either.reasons_for_incompleteness(),
            ),
            expected: (
                vec![
                    "\"pwsh\": not checked (no plugin)".to_owned(),
                    "plugin timed out".to_owned(),
                ],
                vec!["plugin timed out".to_owned()],
            )
        );
    }

    #[test]
    fn completeness_keeps_each_incomplete_rule_analysis_once() {
        let unknown_input = IncompleteRuleAnalysis {
            rule: RuleId::new("unknown-input").unwrap(),
            unchecked_location: location(0, 3, 22),
        };
        let required_input = IncompleteRuleAnalysis {
            rule: RuleId::new("required-input").unwrap(),
            unchecked_location: location(0, 3, 22),
        };
        let first = Completeness::complete().with_incomplete_rule_analysis(unknown_input.clone());
        assert!(!first.is_complete());
        similar_asserts::assert_eq!(
            actual: first.reasons_for_incompleteness(),
            expected: [] as [String; 0]
        );
        let combined = first.combined_with(
            Completeness::complete()
                .with_incomplete_rule_analysis(unknown_input.clone())
                .with_incomplete_rule_analysis(required_input.clone()),
        );
        similar_asserts::assert_eq!(
            actual: combined.incomplete_rule_analyses(),
            expected: [unknown_input, required_input]
        );
    }

    #[test]
    fn each_note_shape_reads_as_one_sentence() {
        let rules = |names: &[&str]| -> Vec<RuleId> {
            names
                .iter()
                .map(|name| RuleId::new(name).unwrap())
                .collect()
        };
        let pwsh = UnevaluatedReason {
            explanation: "cannot check the run scripts under shell \"pwsh\"",
            document: "ci.yml",
        };
        let no_rule = rules(&[]);
        let one_rule = rules(&["shellcheck"]);
        let two_rules = rules(&["errexit-status", "shellcheck"]);
        let three_rules = rules(&["errexit-status", "invalid-output-file", "shellcheck"]);
        let skipped = |rules| IncompletenessNote::Unevaluated {
            rules,
            reason: pwsh,
            locations: &[],
        };
        let shapes = [
            (
                "reason",
                IncompletenessNote::Reason {
                    reason: "plugin timed out",
                    locations: &[],
                },
            ),
            ("no rule", skipped(&no_rule)),
            ("one rule", skipped(&one_rule)),
            ("two rules", skipped(&two_rules)),
            ("three rules", skipped(&three_rules)),
        ];
        let sentences: Vec<(&str, String)> = shapes
            .iter()
            .map(|(shape, note)| (*shape, note.to_string()))
            .collect();
        similar_asserts::assert_eq!(
            actual: sentences,
            expected: [
                ("reason", "plugin timed out".to_owned()),
                (
                    "no rule",
                    "cannot check the run scripts under shell \"pwsh\" in ci.yml".to_owned()
                ),
                (
                    "one rule",
                    "rule shellcheck cannot check the run scripts under shell \"pwsh\" in ci.yml"
                        .to_owned()
                ),
                (
                    "two rules",
                    "rules errexit-status and shellcheck cannot check the run scripts under shell \"pwsh\" in ci.yml"
                        .to_owned()
                ),
                (
                    "three rules",
                    "rules errexit-status, invalid-output-file and shellcheck cannot check the run scripts under shell \"pwsh\" in ci.yml"
                        .to_owned()
                ),
            ]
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
        similar_asserts::assert_eq!(actual: mapped.value, expected: Some(42));
        similar_asserts::assert_eq!(actual: mapped.diagnostics.len(), expected: 1);
        assert!(mapped.completeness.is_complete());
        similar_asserts::assert_eq!(actual: Parsed::complete("tree").value, expected: Some("tree"));
    }
}
