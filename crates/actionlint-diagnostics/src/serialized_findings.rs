use crate::source_text::ColumnUnit;
use crate::source_text::LineColumn;
use crate::source_text::SourceId;
use crate::source_text::SourceText;
use serde::Deserialize;
use serde::Serialize;

use crate::Blocking;
use crate::Diagnostic;
use crate::Fix;
use crate::FixApplicability;
use crate::IncompletenessNote;
use crate::LifecyclePolicyEnforcement;
use crate::LifecyclePolicyReport;
use crate::LifecycleReport;
use crate::Location;
use crate::Severity;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
#[serde(rename_all = "kebab-case")]
pub enum SerializedColumnUnit {
    #[serde(rename = "utf-8-bytes")]
    Utf8Bytes,
    #[serde(rename = "utf-16-code-units")]
    Utf16CodeUnits,
    UnicodeScalarValues,
}

impl From<ColumnUnit> for SerializedColumnUnit {
    fn from(column_unit: ColumnUnit) -> Self {
        match column_unit {
            ColumnUnit::Utf8Bytes => Self::Utf8Bytes,
            ColumnUnit::Utf16CodeUnits => Self::Utf16CodeUnits,
            ColumnUnit::UnicodeScalarValues => Self::UnicodeScalarValues,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
#[serde(rename_all = "kebab-case")]
pub enum SerializedBlocking {
    #[default]
    BlocksTheCheck,
    ReportedWithoutBlocking,
}

impl SerializedBlocking {
    fn blocks_the_check(&self) -> bool {
        *self == Self::BlocksTheCheck
    }
}

impl From<Blocking> for SerializedBlocking {
    fn from(blocking: Blocking) -> Self {
        match blocking {
            Blocking::BlocksTheCheck => Self::BlocksTheCheck,
            Blocking::ReportedWithoutBlocking => Self::ReportedWithoutBlocking,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
#[serde(rename_all = "lowercase")]
pub enum SerializedSeverity {
    Information,
    Warning,
    Error,
}

impl From<Severity> for SerializedSeverity {
    fn from(severity: Severity) -> Self {
        match severity {
            Severity::Information => Self::Information,
            Severity::Warning => Self::Warning,
            Severity::Error => Self::Error,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
pub struct SerializedByteSpan {
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
pub struct SerializedPosition {
    pub line: u32,
    pub column: u32,
}

impl From<LineColumn> for SerializedPosition {
    fn from(position: LineColumn) -> Self {
        Self {
            line: position.one_based_line,
            column: position.one_based_column,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
pub struct SerializedLocation {
    pub file: Option<String>,
    pub byte_span: SerializedByteSpan,
    pub start: Option<SerializedPosition>,
    pub end: Option<SerializedPosition>,
}

impl SerializedLocation {
    pub fn new<'source>(
        location: Location,
        column_unit: ColumnUnit,
        source_text_of: impl Fn(SourceId) -> Option<&'source SourceText>,
    ) -> Self {
        let source = source_text_of(location.source);
        let position = |offset| {
            source
                .and_then(|source| source.line_column(offset, column_unit))
                .map(SerializedPosition::from)
        };
        Self {
            file: source.map(|source| source.name().to_owned()),
            byte_span: SerializedByteSpan {
                start: location.span.start().to_u32(),
                end: location.span.end().to_u32(),
            },
            start: position(location.span.start()),
            end: position(location.span.end()),
        }
    }
}

fn serialized_locations<'source>(
    locations: &[Location],
    column_unit: ColumnUnit,
    source_text_of: impl Fn(SourceId) -> Option<&'source SourceText> + Copy,
) -> Vec<SerializedLocation> {
    locations
        .iter()
        .map(|location| SerializedLocation::new(*location, column_unit, source_text_of))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
#[serde(rename_all = "kebab-case")]
pub enum SerializedFixApplicability {
    Safe,
    NeedsReview,
}

impl From<FixApplicability> for SerializedFixApplicability {
    fn from(applicability: FixApplicability) -> Self {
        match applicability {
            FixApplicability::Safe => Self::Safe,
            FixApplicability::NeedsReview => Self::NeedsReview,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
pub struct SerializedTextEdit {
    pub location: SerializedLocation,
    pub replacement: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
pub struct SerializedFix {
    pub title: String,
    pub applicability: SerializedFixApplicability,
    pub edits: Vec<SerializedTextEdit>,
}

impl SerializedFix {
    pub fn new<'source>(
        fix: &Fix,
        column_unit: ColumnUnit,
        source_text_of: impl Fn(SourceId) -> Option<&'source SourceText> + Copy,
    ) -> Self {
        Self {
            title: fix.title().to_owned(),
            applicability: fix.applicability().into(),
            edits: fix
                .edits()
                .iter()
                .map(|edit| SerializedTextEdit {
                    location: SerializedLocation::new(edit.location, column_unit, source_text_of),
                    replacement: edit.replacement.clone(),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
pub struct SerializedDiagnostic {
    pub rule: String,
    pub code: String,
    pub severity: SerializedSeverity,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    pub location: SerializedLocation,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub found_inside: Vec<SerializedLocation>,
    pub reported_through: Vec<SerializedLocation>,
    pub fixes: Vec<SerializedFix>,
    #[serde(default, skip_serializing_if = "SerializedBlocking::blocks_the_check")]
    pub blocking: SerializedBlocking,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lifecycle: Option<Box<SerializedLifecycle>>,
}

impl SerializedDiagnostic {
    pub fn new<'source>(
        diagnostic: &Diagnostic,
        column_unit: ColumnUnit,
        source_text_of: impl Fn(SourceId) -> Option<&'source SourceText> + Copy,
    ) -> Self {
        Self {
            rule: diagnostic.rule().to_string(),
            code: diagnostic.code().to_string(),
            severity: diagnostic.severity().into(),
            message: diagnostic.message().to_owned(),
            cause: diagnostic.cause().map(str::to_owned),
            help: diagnostic.help().map(str::to_owned),
            location: SerializedLocation::new(diagnostic.origin(), column_unit, source_text_of),
            found_inside: serialized_locations(
                diagnostic.found_inside(),
                column_unit,
                source_text_of,
            ),
            reported_through: serialized_locations(
                diagnostic.reported_through(),
                column_unit,
                source_text_of,
            ),
            fixes: diagnostic
                .fixes()
                .iter()
                .map(|fix| SerializedFix::new(fix, column_unit, source_text_of))
                .collect(),
            blocking: diagnostic.blocking().into(),
            lifecycle: diagnostic
                .lifecycle()
                .map(|lifecycle| Box::new(lifecycle.into())),
        }
    }
}

/// The keys follow the `lifecycle` object of a Go report.
///
/// - [`diagnostic.go`, lines 40 to 58][go-report]
///
/// [go-report]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/results/diagnostic.go#L40-L58
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
pub struct SerializedLifecycle {
    pub subject: String,
    pub name: String,
    pub event: String,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub announced_on: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effective_on: Option<String>,
    pub as_of: String,
    pub policies: Vec<SerializedLifecyclePolicy>,
}

impl From<&LifecycleReport> for SerializedLifecycle {
    fn from(lifecycle: &LifecycleReport) -> Self {
        Self {
            subject: lifecycle.subject.clone(),
            name: lifecycle.name.clone(),
            event: lifecycle.event.clone(),
            source: lifecycle.source.clone(),
            announced_on: lifecycle.announced_on.clone(),
            effective_on: lifecycle.effective_on.clone(),
            as_of: lifecycle.as_of.clone(),
            policies: lifecycle
                .policies
                .iter()
                .map(SerializedLifecyclePolicy::from)
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
pub struct SerializedLifecyclePolicy {
    pub id: String,
    pub description: String,
    pub origin: String,
    pub severity: SerializedSeverity,
    pub starts_on: String,
    pub enforced: bool,
}

impl From<&LifecyclePolicyReport> for SerializedLifecyclePolicy {
    fn from(policy: &LifecyclePolicyReport) -> Self {
        Self {
            id: policy.id.clone(),
            description: policy.description.clone(),
            origin: policy.origin.clone(),
            severity: policy.severity.into(),
            starts_on: policy.starts_on.clone(),
            enforced: policy.enforcement == LifecyclePolicyEnforcement::Required,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(tsify::Tsify), tsify(missing_as_null))]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum SerializedIncompletenessNote {
    Reason {
        reason: String,
        locations: Vec<SerializedLocation>,
    },
    Unevaluated {
        rules: Vec<String>,
        reason: String,
        locations: Vec<SerializedLocation>,
    },
}

impl SerializedIncompletenessNote {
    pub fn new<'source>(
        note: IncompletenessNote<'_>,
        column_unit: ColumnUnit,
        source_text_of: impl Fn(SourceId) -> Option<&'source SourceText> + Copy,
    ) -> Self {
        match note {
            IncompletenessNote::Reason { reason, locations } => Self::Reason {
                reason: reason.to_owned(),
                locations: serialized_locations(locations, column_unit, source_text_of),
            },
            IncompletenessNote::Unevaluated {
                rules,
                reason,
                locations,
            } => Self::Unevaluated {
                rules: rules.iter().map(ToString::to_string).collect(),
                reason: reason.to_string(),
                locations: serialized_locations(locations, column_unit, source_text_of),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Debug;

    use crate::source_text::ByteOffset;
    use crate::source_text::Span;
    use serde::de::DeserializeOwned;

    use super::*;
    use crate::Completeness;
    use crate::DiagnosticCode;
    use crate::DiagnosticWording;
    use crate::RuleId;
    use crate::TextEdit;
    use crate::UnevaluatedPlace;

    const WORKFLOW: &str = "a: 🦀 b\n";
    const COLUMN_UNITS: [ColumnUnit; 3] = [
        ColumnUnit::Utf8Bytes,
        ColumnUnit::Utf16CodeUnits,
        ColumnUnit::UnicodeScalarValues,
    ];

    fn workflow() -> SourceText {
        SourceText::new(SourceId::new(0), "ci.yml", WORKFLOW).unwrap()
    }

    fn location_of(source: SourceId, text: &str) -> Location {
        let start = WORKFLOW.find(text).unwrap();
        Location {
            source,
            span: Span::between_offsets_saturating(start, start + text.len()),
        }
    }

    fn read_back<Serialized: Serialize + DeserializeOwned>(serialized: &Serialized) -> Serialized {
        serde_json::from_str(&serde_json::to_string(serialized).unwrap()).unwrap()
    }

    fn assert_reads_back<Serialized>(serialized: Serialized)
    where
        Serialized: Serialize + DeserializeOwned + Debug + PartialEq,
    {
        similar_asserts::assert_eq!(actual: read_back(&serialized), expected: serialized);
    }

    fn sample_diagnostic(severity: Severity, wording: DiagnosticWording) -> Diagnostic {
        Diagnostic::new(
            RuleId::new("sample-rule").unwrap(),
            DiagnosticCode::new("sample-code").unwrap(),
            severity,
            location_of(SourceId::new(0), "b"),
            wording,
        )
    }

    fn fix(applicability: FixApplicability) -> Fix {
        Fix::new(
            "Write \"c\"",
            applicability,
            vec![TextEdit {
                location: location_of(SourceId::new(0), "b"),
                replacement: "c".to_owned(),
            }],
        )
        .unwrap()
    }

    fn lifecycle(dates: Option<&str>) -> LifecycleReport {
        let policy = |severity, enforcement| LifecyclePolicyReport {
            id: "sample-policy".to_owned(),
            description: "a policy".to_owned(),
            origin: "project".to_owned(),
            severity,
            starts_on: "2026-01-01".to_owned(),
            enforcement,
        };
        LifecycleReport {
            subject: "runner".to_owned(),
            name: "ubuntu-20.04".to_owned(),
            event: "retired".to_owned(),
            source: "https://example.com/".to_owned(),
            announced_on: dates.map(str::to_owned),
            effective_on: dates.map(str::to_owned),
            as_of: "2026-02-01".to_owned(),
            policies: vec![
                policy(Severity::Warning, LifecyclePolicyEnforcement::Optional),
                policy(Severity::Error, LifecyclePolicyEnforcement::Required),
            ],
        }
    }

    #[test]
    fn a_diagnostic_reads_back_with_and_without_its_optional_parts() {
        let workflow = workflow();
        let source_text_of = |source| (source == workflow.id()).then_some(&workflow);
        let with_every_part = sample_diagnostic(
            Severity::Error,
            DiagnosticWording::stating("statement")
                .with_cause("cause")
                .with_help("help text"),
        )
        .with_place_found_inside(location_of(SourceId::new(0), "b"))
        .with_reported_through(location_of(SourceId::new(0), "a"))
        .with_reported_through(location_of(SourceId::new(9), "a"))
        .with_fix(fix(FixApplicability::Safe))
        .with_fix(fix(FixApplicability::NeedsReview))
        .with_blocking(Blocking::ReportedWithoutBlocking)
        .with_lifecycle(lifecycle(Some("2025-01-01")));
        let with_a_lifecycle_without_dates =
            sample_diagnostic(Severity::Warning, DiagnosticWording::stating("statement"))
                .with_lifecycle(lifecycle(None));
        let without_optional_parts = sample_diagnostic(
            Severity::Information,
            DiagnosticWording::stating("statement"),
        );
        for diagnostic in [
            with_every_part,
            with_a_lifecycle_without_dates,
            without_optional_parts,
        ] {
            assert_reads_back(SerializedDiagnostic::new(
                &diagnostic,
                ColumnUnit::UnicodeScalarValues,
                source_text_of,
            ));
        }
    }

    #[test]
    fn both_kinds_of_incompleteness_note_read_back() {
        let workflow = workflow();
        let source_text_of = |source| (source == workflow.id()).then_some(&workflow);
        let place = location_of(SourceId::new(0), "b");
        let completeness = Completeness::incomplete_at("the plugin timed out", place)
            .with_unevaluated_place(UnevaluatedPlace {
                rule: RuleId::new("sample-rule").unwrap(),
                explanation: "cannot check the script".to_owned(),
                document: "ci.yml".to_owned(),
                location: place,
            });
        let notes: Vec<SerializedIncompletenessNote> = completeness
            .notes()
            .into_iter()
            .map(|note| {
                SerializedIncompletenessNote::new(
                    note,
                    ColumnUnit::UnicodeScalarValues,
                    source_text_of,
                )
            })
            .collect();
        similar_asserts::assert_eq!(
            actual: notes
                .iter()
                .map(|note| matches!(note, SerializedIncompletenessNote::Unevaluated { .. }))
                .collect::<Vec<_>>(),
            expected: [false, true]
        );
        assert_reads_back(notes);
    }

    #[test]
    fn a_column_unit_has_the_name_of_its_unit_and_reads_back() {
        let units = COLUMN_UNITS.map(SerializedColumnUnit::from);
        similar_asserts::assert_eq!(
            actual: serde_json::to_value(units).unwrap(),
            expected: serde_json::json!(["utf-8-bytes", "utf-16-code-units", "unicode-scalar-values"])
        );
        assert_reads_back(units);
    }

    #[test]
    fn the_positions_of_a_location_count_columns_in_the_unit_of_the_caller() {
        let workflow = workflow();
        let place = location_of(SourceId::new(0), "b");
        let columns = |offset: ByteOffset| {
            COLUMN_UNITS.map(|unit| workflow.line_column(offset, unit).map(Into::into))
        };
        let locations =
            COLUMN_UNITS.map(|unit| SerializedLocation::new(place, unit, |_| Some(&workflow)));
        similar_asserts::assert_eq!(
            actual: (
                locations.each_ref().map(|location| location.start),
                locations.each_ref().map(|location| location.end),
            ),
            expected: (columns(place.span.start()), columns(place.span.end()))
        );
    }
}
