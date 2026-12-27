use actionlint::in_memory_check;
use actionlint::report_rendering::JsonRuleDefect;
use actionlint_analysis::rule_defects::RuleDefect;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::IncompletenessNote as CompletenessNote;
use actionlint_diagnostics::serialized_findings::SerializedByteSpan;
use actionlint_diagnostics::serialized_findings::SerializedDiagnostic;
use actionlint_diagnostics::serialized_findings::SerializedFix;
use actionlint_diagnostics::serialized_findings::SerializedFixApplicability;
use actionlint_diagnostics::serialized_findings::SerializedIncompletenessNote;
use actionlint_diagnostics::serialized_findings::SerializedLocation;
use actionlint_diagnostics::serialized_findings::SerializedPosition;
use actionlint_diagnostics::serialized_findings::SerializedSeverity;
use actionlint_diagnostics::serialized_findings::SerializedTextEdit;
use actionlint_diagnostics::source_text::ColumnUnit;
use actionlint_project_model::Project;
use serde::Deserialize;
use serde::Serialize;
use tsify::Tsify;

pub const LINT_RESULT_COLUMN_UNIT: ColumnUnit = ColumnUnit::Utf16CodeUnits;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Tsify)]
#[tsify(missing_as_null)]
pub struct ProjectFile {
    pub path: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Tsify)]
#[serde(rename_all = "kebab-case")]
#[tsify(missing_as_null)]
pub enum ColumnUnitName {
    #[serde(rename = "utf-16-code-units")]
    Utf16CodeUnits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Tsify)]
#[tsify(missing_as_null)]
pub struct SourcePosition {
    pub line: u32,
    pub column: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Tsify)]
#[tsify(missing_as_null)]
pub struct ByteSpan {
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Tsify)]
#[serde(rename_all = "camelCase")]
#[tsify(missing_as_null)]
pub struct SourceLocation {
    pub file: Option<String>,
    pub byte_span: ByteSpan,
    pub start: Option<SourcePosition>,
    pub end: Option<SourcePosition>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Tsify)]
#[serde(rename_all = "lowercase")]
#[tsify(missing_as_null)]
pub enum DiagnosticSeverity {
    Information,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Tsify)]
#[serde(rename_all = "kebab-case")]
#[tsify(missing_as_null)]
pub enum FixSafety {
    Safe,
    NeedsReview,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Tsify)]
#[tsify(missing_as_null)]
pub struct TextReplacement {
    pub location: SourceLocation,
    pub replacement: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Tsify)]
#[tsify(missing_as_null)]
pub struct LintFix {
    pub title: String,
    pub applicability: FixSafety,
    pub edits: Vec<TextReplacement>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Tsify)]
#[serde(rename_all = "camelCase")]
#[tsify(missing_as_null)]
pub struct LintDiagnostic {
    pub rule: String,
    pub code: String,
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub cause: Option<String>,
    pub help: Option<String>,
    pub location: SourceLocation,
    pub found_inside: Vec<SourceLocation>,
    pub reported_through: Vec<SourceLocation>,
    pub fixes: Vec<LintFix>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Tsify)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[tsify(missing_as_null)]
pub enum IncompletenessNote {
    AnalysisIncomplete {
        reason: String,
        locations: Vec<SourceLocation>,
    },
    Unevaluated {
        rules: Vec<String>,
        reason: String,
        locations: Vec<SourceLocation>,
    },
    PluginNotAvailableHere {
        plugin: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Tsify)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[tsify(missing_as_null)]
pub enum RuleDefectReport {
    UndeclaredCode {
        rule: String,
        code: String,
    },
    InvalidFix {
        rule: String,
        defect: String,
    },
    Panicked {
        rule: String,
        message: Option<String>,
    },
}

/// A question about a repository on github.com that the check asked and its caller has yet to
/// answer. The caller retrieves the answer and passes it to the next call as
/// [`RetrievedRemoteData`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Tsify)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
#[tsify(missing_as_null)]
pub enum RemoteRequest {
    CommitOfRevision {
        owner: String,
        repository: String,
        git_ref: String,
    },
    TextOfFile {
        owner: String,
        repository: String,
        commit: String,
        path: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Tsify)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[tsify(missing_as_null)]
pub enum RetrievedCommitOfRevision {
    Commit { commit: String },
    RevisionNotFound,
    RetrievalFailed { detail: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Tsify)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[tsify(missing_as_null)]
pub enum RetrievedTextOfFile {
    Text { text: String },
    FileNotFound,
    RetrievalFailed { detail: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Tsify)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
#[tsify(missing_as_null)]
pub enum RetrievedRemoteData {
    CommitOfRevision {
        owner: String,
        repository: String,
        git_ref: String,
        retrieved: RetrievedCommitOfRevision,
    },
    TextOfFile {
        owner: String,
        repository: String,
        commit: String,
        path: String,
        retrieved: RetrievedTextOfFile,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Tsify)]
#[serde(rename_all = "camelCase")]
#[tsify(missing_as_null)]
pub struct LintResult {
    pub column_unit: ColumnUnitName,
    pub complete: bool,
    pub incompleteness: Vec<IncompletenessNote>,
    pub diagnostics: Vec<LintDiagnostic>,
    pub rule_defects: Vec<RuleDefectReport>,
    pub unanswered_remote_requests: Vec<RemoteRequest>,
}

impl From<SerializedPosition> for SourcePosition {
    fn from(position: SerializedPosition) -> Self {
        Self {
            line: position.line,
            column: position.column,
        }
    }
}

impl From<SerializedByteSpan> for ByteSpan {
    fn from(byte_span: SerializedByteSpan) -> Self {
        Self {
            start: byte_span.start,
            end: byte_span.end,
        }
    }
}

impl From<SerializedLocation> for SourceLocation {
    fn from(location: SerializedLocation) -> Self {
        Self {
            file: location.file,
            byte_span: location.byte_span.into(),
            start: location.start.map(Into::into),
            end: location.end.map(Into::into),
        }
    }
}

impl From<SerializedSeverity> for DiagnosticSeverity {
    fn from(severity: SerializedSeverity) -> Self {
        match severity {
            SerializedSeverity::Information => Self::Information,
            SerializedSeverity::Warning => Self::Warning,
            SerializedSeverity::Error => Self::Error,
        }
    }
}

impl From<SerializedFixApplicability> for FixSafety {
    fn from(applicability: SerializedFixApplicability) -> Self {
        match applicability {
            SerializedFixApplicability::Safe => Self::Safe,
            SerializedFixApplicability::NeedsReview => Self::NeedsReview,
        }
    }
}

impl From<SerializedTextEdit> for TextReplacement {
    fn from(edit: SerializedTextEdit) -> Self {
        Self {
            location: edit.location.into(),
            replacement: edit.replacement,
        }
    }
}

impl From<SerializedFix> for LintFix {
    fn from(fix: SerializedFix) -> Self {
        Self {
            title: fix.title,
            applicability: fix.applicability.into(),
            edits: fix.edits.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<SerializedDiagnostic> for LintDiagnostic {
    fn from(diagnostic: SerializedDiagnostic) -> Self {
        Self {
            rule: diagnostic.rule,
            code: diagnostic.code,
            severity: diagnostic.severity.into(),
            message: diagnostic.message,
            cause: diagnostic.cause,
            help: diagnostic.help,
            location: diagnostic.location.into(),
            found_inside: diagnostic
                .found_inside
                .into_iter()
                .map(Into::into)
                .collect(),
            reported_through: diagnostic
                .reported_through
                .into_iter()
                .map(Into::into)
                .collect(),
            fixes: diagnostic.fixes.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<SerializedIncompletenessNote> for IncompletenessNote {
    fn from(note: SerializedIncompletenessNote) -> Self {
        match note {
            SerializedIncompletenessNote::Reason { reason, locations } => {
                Self::AnalysisIncomplete {
                    reason,
                    locations: locations.into_iter().map(Into::into).collect(),
                }
            }
            SerializedIncompletenessNote::Unevaluated {
                rules,
                reason,
                locations,
            } => Self::Unevaluated {
                rules,
                reason,
                locations: locations.into_iter().map(Into::into).collect(),
            },
        }
    }
}

impl From<JsonRuleDefect> for RuleDefectReport {
    fn from(defect: JsonRuleDefect) -> Self {
        match defect {
            JsonRuleDefect::UndeclaredCode { rule, code } => Self::UndeclaredCode { rule, code },
            JsonRuleDefect::InvalidFix { rule, defect } => Self::InvalidFix { rule, defect },
            JsonRuleDefect::Panicked { rule, message } => Self::Panicked { rule, message },
        }
    }
}

impl From<in_memory_check::RemoteRequest> for RemoteRequest {
    fn from(request: in_memory_check::RemoteRequest) -> Self {
        match request {
            in_memory_check::RemoteRequest::CommitOfRevision {
                owner,
                repository,
                git_ref,
            } => Self::CommitOfRevision {
                owner,
                repository,
                git_ref,
            },
            in_memory_check::RemoteRequest::TextOfFile {
                owner,
                repository,
                commit,
                path,
            } => Self::TextOfFile {
                owner,
                repository,
                commit,
                path,
            },
        }
    }
}

impl From<RetrievedCommitOfRevision> for in_memory_check::RetrievedCommitOfRevision {
    fn from(retrieved: RetrievedCommitOfRevision) -> Self {
        match retrieved {
            RetrievedCommitOfRevision::Commit { commit } => Self::Commit { commit },
            RetrievedCommitOfRevision::RevisionNotFound => Self::RevisionNotFound,
            RetrievedCommitOfRevision::RetrievalFailed { detail } => {
                Self::RetrievalFailed { detail }
            }
        }
    }
}

impl From<RetrievedTextOfFile> for in_memory_check::RetrievedTextOfFile {
    fn from(retrieved: RetrievedTextOfFile) -> Self {
        match retrieved {
            RetrievedTextOfFile::Text { text } => Self::Text { text },
            RetrievedTextOfFile::FileNotFound => Self::FileNotFound,
            RetrievedTextOfFile::RetrievalFailed { detail } => Self::RetrievalFailed { detail },
        }
    }
}

impl From<RetrievedRemoteData> for in_memory_check::RetrievedRemoteData {
    fn from(data: RetrievedRemoteData) -> Self {
        match data {
            RetrievedRemoteData::CommitOfRevision {
                owner,
                repository,
                git_ref,
                retrieved,
            } => Self::CommitOfRevision {
                owner,
                repository,
                git_ref,
                retrieved: retrieved.into(),
            },
            RetrievedRemoteData::TextOfFile {
                owner,
                repository,
                commit,
                path,
                retrieved,
            } => Self::TextOfFile {
                owner,
                repository,
                commit,
                path,
                retrieved: retrieved.into(),
            },
        }
    }
}

pub fn lint_diagnostic(project: &Project, diagnostic: &Diagnostic) -> LintDiagnostic {
    SerializedDiagnostic::new(diagnostic, LINT_RESULT_COLUMN_UNIT, |source| {
        project.source(source)
    })
    .into()
}

pub fn incompleteness_note(project: &Project, note: CompletenessNote<'_>) -> IncompletenessNote {
    SerializedIncompletenessNote::new(note, LINT_RESULT_COLUMN_UNIT, |source| {
        project.source(source)
    })
    .into()
}

pub fn rule_defect_report(defect: &RuleDefect) -> RuleDefectReport {
    JsonRuleDefect::from(defect).into()
}

#[cfg(test)]
mod tests {
    use actionlint_analysis::rule_defects::PanicPayload;
    use actionlint_diagnostics::Blocking;
    use actionlint_diagnostics::DiagnosticCode;
    use actionlint_diagnostics::DiagnosticWording;
    use actionlint_diagnostics::Fix;
    use actionlint_diagnostics::FixApplicability;
    use actionlint_diagnostics::InvalidFix;
    use actionlint_diagnostics::LifecycleReport;
    use actionlint_diagnostics::Location;
    use actionlint_diagnostics::RuleId;
    use actionlint_diagnostics::Severity;
    use actionlint_diagnostics::TextEdit;
    use actionlint_diagnostics::serialized_findings::SerializedColumnUnit;
    use actionlint_diagnostics::source_text::ByteOffset;
    use actionlint_diagnostics::source_text::SourceId;
    use actionlint_diagnostics::source_text::Span;
    use actionlint_project_model::ProjectBuilder;
    use indoc::indoc;
    use serde_json::Map;
    use serde_json::Value;
    use serde_json::json;

    use super::*;

    const TEXT_WITH_CHARACTERS_OUTSIDE_THE_BASIC_MULTILINGUAL_PLANE: &str = indoc! {"
        a: 🦀 b
        c: 🦀🦀 d
    "};

    fn project_with_one_source() -> (Project, SourceId) {
        let mut builder = ProjectBuilder::new();
        let source = builder
            .add_source(
                "ci.yml",
                TEXT_WITH_CHARACTERS_OUTSIDE_THE_BASIC_MULTILINGUAL_PLANE,
            )
            .unwrap();
        (builder.build(), source)
    }

    fn located(source: SourceId, start: u32, end: u32) -> Location {
        Location {
            source,
            span: Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap(),
        }
    }

    fn source_location(project: &Project, location: Location) -> SourceLocation {
        SerializedLocation::new(location, LINT_RESULT_COLUMN_UNIT, |source| {
            project.source(source)
        })
        .into()
    }

    fn lint_fix(project: &Project, fix: &Fix) -> LintFix {
        SerializedFix::new(fix, LINT_RESULT_COLUMN_UNIT, |source| {
            project.source(source)
        })
        .into()
    }

    fn place_in_ci_yml(
        start: u32,
        end: u32,
        start_position: (u32, u32),
        end_position: (u32, u32),
    ) -> SourceLocation {
        SourceLocation {
            file: Some("ci.yml".to_owned()),
            byte_span: ByteSpan { start, end },
            start: Some(SourcePosition {
                line: start_position.0,
                column: start_position.1,
            }),
            end: Some(SourcePosition {
                line: end_position.0,
                column: end_position.1,
            }),
        }
    }

    #[test]
    fn a_character_outside_the_basic_multilingual_plane_counts_as_two_columns() {
        let (project, source) = project_with_one_source();
        similar_asserts::assert_eq!(
            actual: source_location(&project, located(source, 8, 9)),
            expected: place_in_ci_yml(8, 9, (1, 7), (1, 8))
        );
        similar_asserts::assert_eq!(
            actual: source_location(&project, located(source, 22, 23)),
            expected: place_in_ci_yml(22, 23, (2, 9), (2, 10))
        );
        similar_asserts::assert_eq!(
            actual: source_location(&project, located(source, 3, 22)),
            expected: place_in_ci_yml(3, 22, (1, 4), (2, 9))
        );
    }

    #[test]
    fn a_location_in_a_source_the_project_lacks_keeps_its_byte_span_without_file_and_positions() {
        let (project, _) = project_with_one_source();
        similar_asserts::assert_eq!(
            actual: source_location(&project, located(SourceId::new(9), 8, 9)),
            expected: SourceLocation {
                file: None,
                byte_span: ByteSpan { start: 8, end: 9 },
                start: None,
                end: None,
            }
        );
    }

    fn fix_with_two_edits(source: SourceId, applicability: FixApplicability) -> Fix {
        Fix::new(
            "Rewrite both",
            applicability,
            vec![
                TextEdit {
                    location: located(source, 22, 23),
                    replacement: "e".to_owned(),
                },
                TextEdit {
                    location: located(source, 8, 9),
                    replacement: String::new(),
                },
            ],
        )
        .unwrap()
    }

    fn two_edits_in_ci_yml() -> Vec<TextReplacement> {
        vec![
            TextReplacement {
                location: place_in_ci_yml(8, 9, (1, 7), (1, 8)),
                replacement: String::new(),
            },
            TextReplacement {
                location: place_in_ci_yml(22, 23, (2, 9), (2, 10)),
                replacement: "e".to_owned(),
            },
        ]
    }

    #[test]
    fn a_fix_keeps_its_title_its_safety_and_each_edit_with_its_place() {
        let (project, source) = project_with_one_source();
        similar_asserts::assert_eq!(
            actual: lint_fix(&project, &fix_with_two_edits(source, FixApplicability::Safe)),
            expected: LintFix {
                title: "Rewrite both".to_owned(),
                applicability: FixSafety::Safe,
                edits: two_edits_in_ci_yml(),
            }
        );
        similar_asserts::assert_eq!(
            actual: lint_fix(
                &project,
                &fix_with_two_edits(source, FixApplicability::NeedsReview)
            ),
            expected: LintFix {
                title: "Rewrite both".to_owned(),
                applicability: FixSafety::NeedsReview,
                edits: two_edits_in_ci_yml(),
            }
        );
    }

    fn sample_diagnostic(
        severity: Severity,
        origin: Location,
        wording: DiagnosticWording,
    ) -> Diagnostic {
        Diagnostic::new(
            RuleId::new("sample-rule").unwrap(),
            DiagnosticCode::new("sample-code").unwrap(),
            severity,
            origin,
            wording,
        )
    }

    #[test]
    fn a_diagnostic_keeps_its_rule_code_severity_wording_places_and_fixes() {
        let (project, source) = project_with_one_source();
        let with_everything = sample_diagnostic(
            Severity::Warning,
            located(source, 8, 9),
            DiagnosticWording::stating("statement")
                .with_cause("cause")
                .with_help("help text"),
        )
        .with_place_found_inside(located(source, 8, 9))
        .with_reported_through(located(source, 22, 23))
        .with_fix(fix_with_two_edits(source, FixApplicability::Safe));
        similar_asserts::assert_eq!(
            actual: lint_diagnostic(&project, &with_everything),
            expected: LintDiagnostic {
                rule: "sample-rule".to_owned(),
                code: "sample-code".to_owned(),
                severity: DiagnosticSeverity::Warning,
                message: "statement".to_owned(),
                cause: Some("cause".to_owned()),
                help: Some("help text".to_owned()),
                location: place_in_ci_yml(8, 9, (1, 7), (1, 8)),
                found_inside: vec![place_in_ci_yml(8, 9, (1, 7), (1, 8))],
                reported_through: vec![place_in_ci_yml(22, 23, (2, 9), (2, 10))],
                fixes: vec![LintFix {
                    title: "Rewrite both".to_owned(),
                    applicability: FixSafety::Safe,
                    edits: two_edits_in_ci_yml(),
                }],
            }
        );
    }

    #[test]
    fn a_diagnostic_without_help_through_places_and_fixes_has_none_at_each_severity() {
        let (project, source) = project_with_one_source();
        let severities: Vec<DiagnosticSeverity> =
            [Severity::Information, Severity::Warning, Severity::Error]
                .into_iter()
                .map(|severity| {
                    let converted = lint_diagnostic(
                        &project,
                        &sample_diagnostic(
                            severity,
                            located(source, 8, 9),
                            DiagnosticWording::stating("statement"),
                        ),
                    );
                    similar_asserts::assert_eq!(
                        actual: (
                            converted.cause,
                            converted.help,
                            converted.found_inside,
                            converted.reported_through,
                            converted.fixes
                        ),
                        expected: (None, None, vec![], vec![], vec![])
                    );
                    converted.severity
                })
                .collect();
        similar_asserts::assert_eq!(
            actual: severities,
            expected: [
                DiagnosticSeverity::Information,
                DiagnosticSeverity::Warning,
                DiagnosticSeverity::Error
            ]
        );
    }

    #[test]
    fn each_kind_of_rule_defect_names_its_rule_and_what_is_wrong() {
        let rule = RuleId::new("sample-rule").unwrap();
        similar_asserts::assert_eq!(
            actual: rule_defect_report(&RuleDefect::UndeclaredCode {
                rule: rule.clone(),
                code: "mystery-code".to_owned(),
            }),
            expected: RuleDefectReport::UndeclaredCode {
                rule: "sample-rule".to_owned(),
                code: "mystery-code".to_owned(),
            }
        );
        similar_asserts::assert_eq!(
            actual: rule_defect_report(&RuleDefect::InvalidFix {
                rule: rule.clone(),
                defect: InvalidFix::NoEdits,
            }),
            expected: RuleDefectReport::InvalidFix {
                rule: "sample-rule".to_owned(),
                defect: InvalidFix::NoEdits.to_string(),
            }
        );
        similar_asserts::assert_eq!(
            actual: [
                PanicPayload::Text("index out of bounds".to_owned()),
                PanicPayload::NotText,
            ]
            .map(|payload| {
                rule_defect_report(&RuleDefect::Panicked {
                    rule: rule.clone(),
                    payload,
                })
            }),
            expected: [
                RuleDefectReport::Panicked {
                    rule: "sample-rule".to_owned(),
                    message: Some("index out of bounds".to_owned()),
                },
                RuleDefectReport::Panicked {
                    rule: "sample-rule".to_owned(),
                    message: None,
                },
            ]
        );
    }

    fn in_camel_case(key: &str) -> String {
        let mut words = key.split('_');
        let first = words.next().unwrap_or_default().to_owned();
        words.fold(first, |joined, word| {
            let (initial, rest) = word.split_at(1);
            format!("{joined}{}{rest}", initial.to_ascii_uppercase())
        })
    }

    fn with_keys_in_camel_case(value: Value) -> Value {
        match value {
            Value::Object(object) => object
                .into_iter()
                .map(|(key, value)| (in_camel_case(&key), with_keys_in_camel_case(value)))
                .collect::<Map<_, _>>()
                .into(),
            Value::Array(values) => values
                .into_iter()
                .map(with_keys_in_camel_case)
                .collect::<Vec<_>>()
                .into(),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => value,
        }
    }

    fn json_of_the_mirror_and_of_its_model<Model, Mirror>(model: Model) -> (Value, Value)
    where
        Model: Serialize,
        Mirror: Serialize + From<Model>,
    {
        let of_the_model = with_keys_in_camel_case(serde_json::to_value(&model).unwrap());
        let of_the_mirror = serde_json::to_value(Mirror::from(model)).unwrap();
        (of_the_mirror, of_the_model)
    }

    fn assert_the_mirror_writes_the_json_of_its_model<Model, Mirror>(model: Model)
    where
        Model: Serialize,
        Mirror: Serialize + From<Model>,
    {
        let (mirror, model) = json_of_the_mirror_and_of_its_model::<Model, Mirror>(model);
        similar_asserts::assert_eq!(actual: mirror, expected: model);
    }

    fn serialized_location(project: &Project, location: Location) -> SerializedLocation {
        SerializedLocation::new(location, LINT_RESULT_COLUMN_UNIT, |source| {
            project.source(source)
        })
    }

    #[test]
    fn a_mirror_writes_the_json_of_its_model_with_keys_in_camel_case() {
        let (project, source) = project_with_one_source();
        let place = serialized_location(&project, located(source, 8, 9));
        let unknown_place = serialized_location(&project, located(SourceId::new(9), 8, 9));
        assert_the_mirror_writes_the_json_of_its_model::<_, SourcePosition>(place.start.unwrap());
        assert_the_mirror_writes_the_json_of_its_model::<_, ByteSpan>(place.byte_span);
        assert_the_mirror_writes_the_json_of_its_model::<_, SourceLocation>(place.clone());
        assert_the_mirror_writes_the_json_of_its_model::<_, SourceLocation>(unknown_place);
        for severity in [
            SerializedSeverity::Information,
            SerializedSeverity::Warning,
            SerializedSeverity::Error,
        ] {
            assert_the_mirror_writes_the_json_of_its_model::<_, DiagnosticSeverity>(severity);
        }
        for applicability in [
            SerializedFixApplicability::Safe,
            SerializedFixApplicability::NeedsReview,
        ] {
            assert_the_mirror_writes_the_json_of_its_model::<_, FixSafety>(applicability);
        }
        assert_the_mirror_writes_the_json_of_its_model::<_, TextReplacement>(SerializedTextEdit {
            location: place.clone(),
            replacement: "e".to_owned(),
        });
        assert_the_mirror_writes_the_json_of_its_model::<_, LintFix>(SerializedFix::new(
            &fix_with_two_edits(source, FixApplicability::NeedsReview),
            LINT_RESULT_COLUMN_UNIT,
            |source| project.source(source),
        ));
        assert_the_mirror_writes_the_json_of_its_model::<_, IncompletenessNote>(
            SerializedIncompletenessNote::Unevaluated {
                rules: vec!["sample-rule".to_owned()],
                reason: "cannot check the script".to_owned(),
                locations: vec![place],
            },
        );
        let rule = "sample-rule".to_owned();
        for defect in [
            JsonRuleDefect::UndeclaredCode {
                rule: rule.clone(),
                code: "mystery-code".to_owned(),
            },
            JsonRuleDefect::InvalidFix {
                rule: rule.clone(),
                defect: "a fix needs at least one edit".to_owned(),
            },
            JsonRuleDefect::Panicked {
                rule: rule.clone(),
                message: Some("index out of bounds".to_owned()),
            },
            JsonRuleDefect::Panicked {
                rule,
                message: None,
            },
        ] {
            assert_the_mirror_writes_the_json_of_its_model::<_, RuleDefectReport>(defect);
        }
        similar_asserts::assert_eq!(
            actual: serde_json::to_value(ColumnUnitName::Utf16CodeUnits).unwrap(),
            expected: serde_json::to_value(SerializedColumnUnit::from(LINT_RESULT_COLUMN_UNIT))
                .unwrap()
        );
    }

    #[test]
    fn the_mirror_of_a_remote_request_writes_the_json_of_its_model() {
        for request in [
            in_memory_check::RemoteRequest::CommitOfRevision {
                owner: "actions".to_owned(),
                repository: "checkout".to_owned(),
                git_ref: "v4".to_owned(),
            },
            in_memory_check::RemoteRequest::TextOfFile {
                owner: "actions".to_owned(),
                repository: "checkout".to_owned(),
                commit: "11d5960a326750d5838078e36cf38b85af677262".to_owned(),
                path: "action.yml".to_owned(),
            },
        ] {
            assert_the_mirror_writes_the_json_of_its_model::<_, RemoteRequest>(request);
        }
    }

    #[test]
    fn the_mirror_of_retrieved_remote_data_reads_the_json_of_its_model_and_converts_to_it() {
        let commit_of_revision =
            |retrieved| in_memory_check::RetrievedRemoteData::CommitOfRevision {
                owner: "actions".to_owned(),
                repository: "checkout".to_owned(),
                git_ref: "v4".to_owned(),
                retrieved,
            };
        let text_of_file = |retrieved| in_memory_check::RetrievedRemoteData::TextOfFile {
            owner: "actions".to_owned(),
            repository: "checkout".to_owned(),
            commit: "11d5960a326750d5838078e36cf38b85af677262".to_owned(),
            path: "action.yml".to_owned(),
            retrieved,
        };
        for model in [
            commit_of_revision(in_memory_check::RetrievedCommitOfRevision::Commit {
                commit: "11d5960a326750d5838078e36cf38b85af677262".to_owned(),
            }),
            commit_of_revision(in_memory_check::RetrievedCommitOfRevision::RevisionNotFound),
            commit_of_revision(
                in_memory_check::RetrievedCommitOfRevision::RetrievalFailed {
                    detail: "GitHub answered with status 403".to_owned(),
                },
            ),
            text_of_file(in_memory_check::RetrievedTextOfFile::Text {
                text: "name: Checkout".to_owned(),
            }),
            text_of_file(in_memory_check::RetrievedTextOfFile::FileNotFound),
            text_of_file(in_memory_check::RetrievedTextOfFile::RetrievalFailed {
                detail: "GitHub answered with status 500".to_owned(),
            }),
        ] {
            let json_of_the_model = serde_json::to_value(&model).unwrap();
            let mirror: RetrievedRemoteData =
                serde_json::from_value(json_of_the_model.clone()).unwrap();
            similar_asserts::assert_eq!(
                actual: serde_json::to_value(&mirror).unwrap(),
                expected: json_of_the_model
            );
            similar_asserts::assert_eq!(
                actual: in_memory_check::RetrievedRemoteData::from(mirror),
                expected: model
            );
        }
    }

    #[test]
    fn the_mirror_of_a_note_with_a_reason_has_its_own_kind_and_the_json_of_its_model() {
        let (project, source) = project_with_one_source();
        let (mirror, mut model) = json_of_the_mirror_and_of_its_model::<_, IncompletenessNote>(
            SerializedIncompletenessNote::Reason {
                reason: "the plugin timed out".to_owned(),
                locations: vec![serialized_location(&project, located(source, 8, 9))],
            },
        );
        similar_asserts::assert_eq!(actual: &model["kind"], expected: &json!("reason"));
        model["kind"] = json!("analysis-incomplete");
        similar_asserts::assert_eq!(actual: mirror, expected: model);
    }

    #[test]
    fn the_mirror_of_a_diagnostic_holds_each_empty_part_and_leaves_out_blocking_and_lifecycle() {
        let (project, source) = project_with_one_source();
        let serialized = |diagnostic: Diagnostic| {
            SerializedDiagnostic::new(&diagnostic, LINT_RESULT_COLUMN_UNIT, |source| {
                project.source(source)
            })
        };
        let without_optional_parts = serialized(sample_diagnostic(
            Severity::Warning,
            located(source, 8, 9),
            DiagnosticWording::stating("statement"),
        ));
        let (mirror, mut model) =
            json_of_the_mirror_and_of_its_model::<_, LintDiagnostic>(without_optional_parts);
        similar_asserts::assert_eq!(actual: model.get("help"), expected: None);
        model["help"] = Value::Null;
        similar_asserts::assert_eq!(actual: model.get("cause"), expected: None);
        model["cause"] = Value::Null;
        similar_asserts::assert_eq!(actual: model.get("foundInside"), expected: None);
        model["foundInside"] = json!([]);
        similar_asserts::assert_eq!(actual: mirror, expected: model);

        let with_every_part = serialized(
            sample_diagnostic(
                Severity::Warning,
                located(source, 8, 9),
                DiagnosticWording::stating("statement")
                    .with_cause("cause")
                    .with_help("help text"),
            )
            .with_place_found_inside(located(source, 8, 9))
            .with_reported_through(located(source, 22, 23))
            .with_fix(fix_with_two_edits(source, FixApplicability::Safe))
            .with_blocking(Blocking::ReportedWithoutBlocking)
            .with_lifecycle(LifecycleReport {
                subject: "runner".to_owned(),
                name: "ubuntu-20.04".to_owned(),
                event: "retired".to_owned(),
                source: "https://example.com/".to_owned(),
                announced_on: None,
                effective_on: None,
                as_of: "2026-02-01".to_owned(),
                policies: Vec::new(),
            }),
        );
        let (mirror, model) =
            json_of_the_mirror_and_of_its_model::<_, LintDiagnostic>(with_every_part);
        let (only_in_the_model, shared): (Map<_, _>, Map<_, _>) = model
            .as_object()
            .unwrap()
            .clone()
            .into_iter()
            .partition(|(key, _)| !mirror.as_object().unwrap().contains_key(key));
        similar_asserts::assert_eq!(
            actual: only_in_the_model.keys().map(String::as_str).collect::<Vec<_>>(),
            expected: ["blocking", "lifecycle"]
        );
        similar_asserts::assert_eq!(actual: mirror, expected: Value::Object(shared));
    }
}
