use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use actionlint::CheckedProject;
use actionlint::diagnostic::{Diagnostic, Fix, FixApplicability, Location, Severity};
use actionlint::project_model::Project;
use lsp_types::{
    CodeActionKind, DiagnosticRelatedInformation, DiagnosticSeverity, NumberOrString, Range,
    TextEdit, Uri,
};

use crate::position_conversion::lsp_range;

pub const DIAGNOSTIC_SOURCE: &str = "actionlint";
pub const REPORTED_THROUGH_MESSAGE: &str = "the finding is reported through this location";
pub const NEEDS_REVIEW_FIX_KIND: &str = "quickfix.needs-review";

#[derive(Debug, Clone, PartialEq)]
pub struct FileEdits {
    pub path: PathBuf,
    pub uri: Uri,
    pub edits: Vec<TextEdit>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PublishedFix {
    pub title: String,
    pub kind: CodeActionKind,
    pub preferred: FixPreference,
    pub edits: Vec<FileEdits>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixPreference {
    PreferredSafeFix,
    NeedsReview,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PublishedDiagnostic {
    pub rule: String,
    pub code: String,
    pub diagnostic: lsp_types::Diagnostic,
    pub fixes: Vec<PublishedFix>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PublishedFile {
    pub path: PathBuf,
    pub uri: Uri,
    pub diagnostics: Vec<PublishedDiagnostic>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnplacedLocationReason {
    SourceIsMissing,
    PathHasNoFileUri(PathBuf),
    SpanIsNotOnCharacterBoundaries,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnplacedDiagnostic {
    pub rule: String,
    pub message: String,
    pub reason: UnplacedLocationReason,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PublishedAnalysis {
    pub files: Vec<PublishedFile>,
    pub unplaced: Vec<UnplacedDiagnostic>,
}

struct PlacedLocation {
    path: PathBuf,
    uri: Uri,
    range: Range,
}

fn place(
    project: &Project,
    location: Location,
    uri_of: &dyn Fn(&Path) -> Option<Uri>,
) -> Result<PlacedLocation, UnplacedLocationReason> {
    let source = project
        .source(location.source)
        .ok_or(UnplacedLocationReason::SourceIsMissing)?;
    let path = PathBuf::from(source.name());
    let uri =
        uri_of(&path).ok_or_else(|| UnplacedLocationReason::PathHasNoFileUri(path.clone()))?;
    let range = lsp_range(source, location.span)
        .ok_or(UnplacedLocationReason::SpanIsNotOnCharacterBoundaries)?;
    Ok(PlacedLocation { path, uri, range })
}

fn lsp_severity(severity: Severity) -> DiagnosticSeverity {
    match severity {
        Severity::Error => DiagnosticSeverity::ERROR,
        Severity::Warning => DiagnosticSeverity::WARNING,
        Severity::Information => DiagnosticSeverity::INFORMATION,
    }
}

fn published_fix(
    project: &Project,
    fix: &Fix,
    uri_of: &dyn Fn(&Path) -> Option<Uri>,
) -> Result<PublishedFix, UnplacedLocationReason> {
    let mut edits: Vec<FileEdits> = Vec::new();
    for edit in fix.edits() {
        let placed = place(project, edit.location, uri_of)?;
        let text_edit = TextEdit {
            range: placed.range,
            new_text: edit.replacement.clone(),
        };
        match edits.iter_mut().find(|file| file.path == placed.path) {
            Some(file) => file.edits.push(text_edit),
            None => edits.push(FileEdits {
                path: placed.path,
                uri: placed.uri,
                edits: vec![text_edit],
            }),
        }
    }
    let (kind, preferred) = match fix.applicability() {
        FixApplicability::Safe => (CodeActionKind::QUICKFIX, FixPreference::PreferredSafeFix),
        FixApplicability::NeedsReview => (
            CodeActionKind::new(NEEDS_REVIEW_FIX_KIND),
            FixPreference::NeedsReview,
        ),
    };
    Ok(PublishedFix {
        title: fix.title().to_owned(),
        kind,
        preferred,
        edits,
    })
}

fn published_diagnostic(
    project: &Project,
    diagnostic: &Diagnostic,
    uri_of: &dyn Fn(&Path) -> Option<Uri>,
) -> Result<(PathBuf, Uri, PublishedDiagnostic), UnplacedLocationReason> {
    let origin = place(project, diagnostic.origin(), uri_of)?;
    let related_information = diagnostic
        .reported_through()
        .iter()
        .map(|location| {
            place(project, *location, uri_of).map(|placed| DiagnosticRelatedInformation {
                location: lsp_types::Location {
                    uri: placed.uri,
                    range: placed.range,
                },
                message: REPORTED_THROUGH_MESSAGE.to_owned(),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let fixes = diagnostic
        .fixes()
        .iter()
        .map(|fix| published_fix(project, fix, uri_of))
        .collect::<Result<Vec<_>, _>>()?;
    let rule = diagnostic.rule().to_string();
    let code = diagnostic.code().to_string();
    let lsp_diagnostic = lsp_types::Diagnostic {
        range: origin.range,
        severity: Some(lsp_severity(diagnostic.severity())),
        code: Some(NumberOrString::String(code.clone())),
        code_description: None,
        source: Some(DIAGNOSTIC_SOURCE.to_owned()),
        message: diagnostic.message().to_owned(),
        related_information: (!related_information.is_empty()).then_some(related_information),
        tags: None,
        data: None,
    };
    Ok((
        origin.path,
        origin.uri,
        PublishedDiagnostic {
            rule,
            code,
            diagnostic: lsp_diagnostic,
            fixes,
        },
    ))
}

pub fn published_analysis(
    projects: &[CheckedProject],
    uri_of: &dyn Fn(&Path) -> Option<Uri>,
) -> PublishedAnalysis {
    let mut files: BTreeMap<PathBuf, PublishedFile> = BTreeMap::new();
    let mut unplaced = Vec::new();
    for checked in projects {
        for diagnostic in &checked.analysis.diagnostics {
            match published_diagnostic(&checked.project, diagnostic, uri_of) {
                Ok((path, uri, published)) => files
                    .entry(path.clone())
                    .or_insert_with(|| PublishedFile {
                        path,
                        uri,
                        diagnostics: Vec::new(),
                    })
                    .diagnostics
                    .push(published),
                Err(reason) => unplaced.push(UnplacedDiagnostic {
                    rule: diagnostic.rule().to_string(),
                    message: diagnostic.message().to_owned(),
                    reason,
                }),
            }
        }
    }
    PublishedAnalysis {
        files: files.into_values().collect(),
        unplaced,
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;
    use actionlint::AnalysisReport;
    use actionlint::diagnostic::{Completeness, DiagnosticCode, RuleId, TextEdit as FixEdit};
    use actionlint::project_model::ProjectBuilder;
    use actionlint::source_text::{ByteOffset, SourceId, Span};

    fn location(source: SourceId, start: u32, end: u32) -> Location {
        Location {
            source,
            span: Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap(),
        }
    }

    fn diagnostic(origin: Location) -> Diagnostic {
        Diagnostic::new(
            RuleId::new("job-id").unwrap(),
            DiagnosticCode::new("invalid-job-id").unwrap(),
            Severity::Information,
            origin,
            "job id is invalid",
        )
    }

    fn uri(text: &str) -> Uri {
        Uri::from_str(text).unwrap()
    }

    #[test]
    fn findings_carry_their_related_locations_and_fixes_or_name_why_they_have_no_place() {
        let mut builder = ProjectBuilder::new();
        let first = builder.add_source("/repository/a.yml", "aé\n").unwrap();
        let second = builder.add_source("/repository/b.yml", "bb\n").unwrap();
        let project = builder.build();
        let fix = Fix::new(
            "Rename",
            FixApplicability::Safe,
            vec![FixEdit {
                location: location(second, 0, 2),
                replacement: "c".to_owned(),
            }],
        )
        .unwrap();
        let placed = diagnostic(location(first, 0, 1))
            .with_reported_through(location(second, 1, 2))
            .with_fix(fix);
        let unfixable_edit = Fix::new(
            "Rename",
            FixApplicability::Safe,
            vec![FixEdit {
                location: location(first, 2, 3),
                replacement: "c".to_owned(),
            }],
        )
        .unwrap();
        let checked = CheckedProject {
            project,
            analysis: AnalysisReport {
                diagnostics: vec![
                    placed,
                    diagnostic(location(SourceId::new(9), 0, 0)),
                    diagnostic(location(first, 2, 3)),
                    diagnostic(location(first, 0, 1)).with_fix(unfixable_edit),
                    diagnostic(location(first, 0, 1)).with_reported_through(location(
                        SourceId::new(9),
                        0,
                        0,
                    )),
                ],
                completeness: Completeness::complete(),
                rule_defects: Vec::new(),
            },
            plugin_failures: Vec::new(),
            unavailable_plugins: Vec::new(),
        };
        let published = published_analysis(std::slice::from_ref(&checked), &|path| {
            Uri::from_str(&format!("file://{}", path.display())).ok()
        });
        let range = |start: u32, end: u32| Range {
            start: lsp_types::Position {
                line: 0,
                character: start,
            },
            end: lsp_types::Position {
                line: 0,
                character: end,
            },
        };
        assert_eq!(
            published.files,
            [PublishedFile {
                path: PathBuf::from("/repository/a.yml"),
                uri: uri("file:///repository/a.yml"),
                diagnostics: vec![PublishedDiagnostic {
                    rule: "job-id".to_owned(),
                    code: "invalid-job-id".to_owned(),
                    diagnostic: lsp_types::Diagnostic {
                        range: range(0, 1),
                        severity: Some(DiagnosticSeverity::INFORMATION),
                        code: Some(NumberOrString::String("invalid-job-id".to_owned())),
                        code_description: None,
                        source: Some(DIAGNOSTIC_SOURCE.to_owned()),
                        message: "job id is invalid".to_owned(),
                        related_information: Some(vec![DiagnosticRelatedInformation {
                            location: lsp_types::Location {
                                uri: uri("file:///repository/b.yml"),
                                range: range(1, 2),
                            },
                            message: REPORTED_THROUGH_MESSAGE.to_owned(),
                        }]),
                        tags: None,
                        data: None,
                    },
                    fixes: vec![PublishedFix {
                        title: "Rename".to_owned(),
                        kind: CodeActionKind::QUICKFIX,
                        preferred: FixPreference::PreferredSafeFix,
                        edits: vec![FileEdits {
                            path: PathBuf::from("/repository/b.yml"),
                            uri: uri("file:///repository/b.yml"),
                            edits: vec![TextEdit {
                                range: range(0, 2),
                                new_text: "c".to_owned(),
                            }],
                        }],
                    }],
                }],
            }]
        );
        let unplaced = |reason| UnplacedDiagnostic {
            rule: "job-id".to_owned(),
            message: "job id is invalid".to_owned(),
            reason,
        };
        assert_eq!(
            published.unplaced,
            [
                unplaced(UnplacedLocationReason::SourceIsMissing),
                unplaced(UnplacedLocationReason::SpanIsNotOnCharacterBoundaries),
                unplaced(UnplacedLocationReason::SpanIsNotOnCharacterBoundaries),
                unplaced(UnplacedLocationReason::SourceIsMissing),
            ]
        );
        let without_uris = published_analysis(&[checked], &|_| None);
        assert!(without_uris.files.is_empty());
        assert_eq!(
            without_uris.unplaced[0],
            unplaced(UnplacedLocationReason::PathHasNoFileUri(PathBuf::from(
                "/repository/a.yml"
            )))
        );
    }
}
