use actionlint::diagnostic::{Diagnostic, Fix, FixApplicability, Location, Severity};
use actionlint::project_model::Project;
use actionlint::rule_api::RuleDefect;
use actionlint::source_text::{ColumnUnit, LineColumn};
use serde::{Deserialize, Serialize};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Tsify)]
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
    pub help: Option<String>,
    pub location: SourceLocation,
    pub reported_through: Vec<SourceLocation>,
    pub fixes: Vec<LintFix>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Tsify)]
#[serde(rename_all = "kebab-case")]
#[tsify(missing_as_null)]
pub enum RuleUnavailabilityReason {
    LinksGplLicensedShellCheck,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Tsify)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[tsify(missing_as_null)]
pub enum IncompletenessNote {
    AnalysisIncomplete {
        reason: String,
        locations: Vec<SourceLocation>,
    },
    RuleSkipped {
        rules: Vec<String>,
        reason: String,
        locations: Vec<SourceLocation>,
    },
    RuleNotAvailableHere {
        rule: String,
        reason: RuleUnavailabilityReason,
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
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Tsify)]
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

impl RetrievedRemoteData {
    pub fn request(&self) -> RemoteRequest {
        match self {
            Self::CommitOfRevision {
                owner,
                repository,
                git_ref,
                ..
            } => RemoteRequest::CommitOfRevision {
                owner: owner.clone(),
                repository: repository.clone(),
                git_ref: git_ref.clone(),
            },
            Self::TextOfFile {
                owner,
                repository,
                commit,
                path,
                ..
            } => RemoteRequest::TextOfFile {
                owner: owner.clone(),
                repository: repository.clone(),
                commit: commit.clone(),
                path: path.clone(),
            },
        }
    }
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

fn source_position(position: LineColumn) -> SourcePosition {
    SourcePosition {
        line: position.one_based_line,
        column: position.one_based_column,
    }
}

pub fn source_location(project: &Project, location: Location) -> SourceLocation {
    let source = project.source(location.source);
    let position = |offset| {
        source
            .and_then(|source| source.line_column(offset, LINT_RESULT_COLUMN_UNIT))
            .map(source_position)
    };
    SourceLocation {
        file: source.map(|source| source.name().to_owned()),
        byte_span: ByteSpan {
            start: location.span.start().to_u32(),
            end: location.span.end().to_u32(),
        },
        start: position(location.span.start()),
        end: position(location.span.end()),
    }
}

fn diagnostic_severity(severity: Severity) -> DiagnosticSeverity {
    match severity {
        Severity::Information => DiagnosticSeverity::Information,
        Severity::Warning => DiagnosticSeverity::Warning,
        Severity::Error => DiagnosticSeverity::Error,
    }
}

fn lint_fix(project: &Project, fix: &Fix) -> LintFix {
    LintFix {
        title: fix.title().to_owned(),
        applicability: match fix.applicability() {
            FixApplicability::Safe => FixSafety::Safe,
            FixApplicability::NeedsReview => FixSafety::NeedsReview,
        },
        edits: fix
            .edits()
            .iter()
            .map(|edit| TextReplacement {
                location: source_location(project, edit.location),
                replacement: edit.replacement.clone(),
            })
            .collect(),
    }
}

pub fn lint_diagnostic(project: &Project, diagnostic: &Diagnostic) -> LintDiagnostic {
    LintDiagnostic {
        rule: diagnostic.rule().to_string(),
        code: diagnostic.code().to_string(),
        severity: diagnostic_severity(diagnostic.severity()),
        message: diagnostic.message().to_owned(),
        help: diagnostic.help().map(str::to_owned),
        location: source_location(project, diagnostic.origin()),
        reported_through: diagnostic
            .reported_through()
            .iter()
            .map(|location| source_location(project, *location))
            .collect(),
        fixes: diagnostic
            .fixes()
            .iter()
            .map(|fix| lint_fix(project, fix))
            .collect(),
    }
}

pub fn rule_defect_report(defect: &RuleDefect) -> RuleDefectReport {
    match defect {
        RuleDefect::UndeclaredCode { rule, code } => RuleDefectReport::UndeclaredCode {
            rule: rule.to_string(),
            code: code.clone(),
        },
        RuleDefect::InvalidFix { rule, defect } => RuleDefectReport::InvalidFix {
            rule: rule.to_string(),
            defect: defect.to_string(),
        },
        RuleDefect::Panicked { rule, payload } => RuleDefectReport::Panicked {
            rule: rule.to_string(),
            message: payload.text().map(str::to_owned),
        },
    }
}

#[cfg(test)]
mod tests {
    use actionlint::diagnostic::{DiagnosticCode, DiagnosticWording, InvalidFix, RuleId, TextEdit};
    use actionlint::project_model::ProjectBuilder;
    use actionlint::rule_api::PanicPayload;
    use actionlint::source_text::{ByteOffset, SourceId, Span};
    use indoc::indoc;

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
            DiagnosticWording::stating("statement").with_help("help text"),
        )
        .with_reported_through(located(source, 22, 23))
        .with_fix(fix_with_two_edits(source, FixApplicability::Safe));
        similar_asserts::assert_eq!(
            actual: lint_diagnostic(&project, &with_everything),
            expected: LintDiagnostic {
                rule: "sample-rule".to_owned(),
                code: "sample-code".to_owned(),
                severity: DiagnosticSeverity::Warning,
                message: "statement".to_owned(),
                help: Some("help text".to_owned()),
                location: place_in_ci_yml(8, 9, (1, 7), (1, 8)),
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
                            converted.help,
                            converted.reported_through,
                            converted.fixes
                        ),
                        expected: (None, vec![], vec![])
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
}
