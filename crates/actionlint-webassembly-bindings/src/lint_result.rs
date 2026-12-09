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
    NeedsGitFileModes,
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
    RuleLimitedHere {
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
    UndeclaredCode { rule: String, code: String },
    InvalidFix { rule: String, defect: String },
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
            code: (*code).to_owned(),
        },
        RuleDefect::InvalidFix { rule, defect } => RuleDefectReport::InvalidFix {
            rule: rule.to_string(),
            defect: defect.to_string(),
        },
    }
}
