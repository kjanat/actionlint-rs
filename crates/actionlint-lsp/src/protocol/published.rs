use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use actionlint::CheckedProject;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::Fix;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::IncompletenessNote;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::ReportedText;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::source_text::ColumnUnit;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::Span;
use actionlint_linter::report::GithubFailure;
use actionlint_semantic::ActionDeclaration;
use actionlint_semantic::DocumentOrigin;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectDocument;
use actionlint_semantic::UsesResolution;
use actionlint_workflow::model::UsesReference;
use indoc::formatdoc;
use lsp_types::CodeActionKind;
use lsp_types::DiagnosticRelatedInformation;
use lsp_types::DiagnosticSeverity;
use lsp_types::NumberOrString;
use lsp_types::Range;
use lsp_types::TextEdit;
use lsp_types::Uri;

use crate::protocol::analysis_notes::AnalysisNote;
use crate::protocol::file_uri::PathConvention;
use crate::protocol::file_uri::file_uri_of_path;
use crate::protocol::position_conversion::lsp_range;
use crate::protocol::remote_documents::RemoteDocumentFiles;
use actionlint::editor_features::callee_hover::HoverTargetContent;
use actionlint::editor_features::callee_hover::caller_with_keys;
use actionlint::editor_features::callee_hover::describe_uses_locations;
use actionlint::editor_features::navigation_links::navigation_links;
use actionlint::editor_features::syntax_context::FindingSyntaxContext;
use actionlint::editor_features::syntax_context::ParsedYamlText;
use actionlint::editor_features::uses_rewrites::DescribedRewrite;
use actionlint::editor_features::uses_rewrites::rewrites_for_site;

const DIAGNOSTIC_SOURCE: &str = "actionlint";
const REPORTED_THROUGH_MESSAGE: &str = "the finding is reported through this location";
pub const RELATED_LOCATION_MESSAGE: &str = "the finding refers to this location";
pub const PLACE_FOUND_INSIDE_MESSAGE: &str = "the problem stands here";
/// A finding behind many aliases is reported through each of them, and an editor keeps every
/// related location of every diagnostic.
const MOST_RELATED_LOCATIONS_OF_ONE_DIAGNOSTIC: usize = 100;
const MOST_RELATED_LOCATIONS_OF_ONE_DOCUMENT: usize = 2000;
pub const NEEDS_REVIEW_FIX_KIND: &str = "quickfix.needs-review";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublishedValidity {
    MatchesCurrentText,
    AwaitsRecheck,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrackedTextEdit {
    pub edit: TextEdit,
    pub replaced_text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileEdits {
    pub path: PathBuf,
    pub uri: Uri,
    pub edits: Vec<TrackedTextEdit>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PublishedFix {
    pub touches_repository_reference: bool,
    pub title: String,
    pub kind: CodeActionKind,
    pub applicability: FixApplicability,
    pub edits: Vec<FileEdits>,
    pub validity: PublishedValidity,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PublishedDiagnostic {
    pub rule: String,
    pub statement: String,
    pub help: Option<String>,
    pub reported_text: Option<ReportedText>,
    pub github_verdict: Option<GithubFailure>,
    pub diagnostic: lsp_types::Diagnostic,
    pub fixes: Vec<PublishedFix>,
    pub origin_text: String,
    /// Neighbouring findings in one YAML node share it. It holds the source text of a scalar.
    pub syntax_context: Arc<FindingSyntaxContext>,
    pub depends_on: BTreeSet<PathBuf>,
    pub validity: PublishedValidity,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PublishedFile {
    pub path: PathBuf,
    pub uri: Uri,
    pub diagnostics: Vec<PublishedDiagnostic>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PublishedHoverTarget {
    pub path: PathBuf,
    pub range: Range,
    pub origin_text: String,
    pub content_reads: Vec<TextUnderRange>,
    pub syntax_context: FindingSyntaxContext,
    pub depends_on: BTreeSet<PathBuf>,
    pub content: HoverTargetContent,
    pub validity: PublishedValidity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedText {
    pub path: PathBuf,
    pub uri: Uri,
    pub range: Range,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PublishedNavigationLink {
    pub reference: PlacedText,
    pub declaration: PlacedText,
    pub bindings: Vec<PlacedText>,
    pub validity: PublishedValidity,
}

impl PublishedNavigationLink {
    pub fn places(&self) -> impl Iterator<Item = &PlacedText> {
        [&self.reference, &self.declaration]
            .into_iter()
            .chain(&self.bindings)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PublishedRewrite {
    pub path: PathBuf,
    pub range: Range,
    pub origin_text: String,
    pub syntax_context: FindingSyntaxContext,
    pub depends_on: BTreeSet<PathBuf>,
    pub rewrite: PublishedFix,
    pub validity: PublishedValidity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextUnderRange {
    pub range: Range,
    pub text: String,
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
    pub hover_targets: Vec<PublishedHoverTarget>,
    pub rewrites: Vec<PublishedRewrite>,
    pub navigation_links: Vec<PublishedNavigationLink>,
    pub unplaced: Vec<UnplacedDiagnostic>,
    pub notes: Vec<AnalysisNote>,
}

struct PlacedLocation {
    path: PathBuf,
    uri: Uri,
    range: Range,
    text: String,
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
    let text = source
        .slice(location.span)
        .ok_or(UnplacedLocationReason::SpanIsNotOnCharacterBoundaries)?
        .to_owned();
    Ok(PlacedLocation {
        path,
        uri,
        range,
        text,
    })
}

fn repository_path_segments(reference_path: &str) -> Vec<&str> {
    let mut segments: Vec<&str> = Vec::new();
    for segment in reference_path.split('/') {
        match segment {
            "" | "." | "$" => {}
            ".." => {
                segments.pop();
            }
            name => segments.push(name),
        }
    }
    segments
}

fn repository_root_of(project: &Project, document: &ProjectDocument) -> Option<PathBuf> {
    let repository_path = project.document_repository_path(document.id())?;
    Path::new(document.source().name())
        .ancestors()
        .nth(repository_path.split('/').count())
        .map(Path::to_path_buf)
}

fn project_file_document(project: &Project, source: SourceId) -> Option<&ProjectDocument> {
    project.documents().iter().find(|document| {
        document.id().source() == source && document.origin() == DocumentOrigin::ProjectFile
    })
}

fn callee_documents_and_files(project: &Project, document: &ProjectDocument) -> Vec<SourceId> {
    let mut reached = Vec::new();
    for site in project.uses_sites() {
        if site.id.document != document.id() {
            continue;
        }
        match project.uses_resolution(site.id) {
            Some(UsesResolution::ReusableWorkflow(callee)) => reached.push(callee.source()),
            Some(UsesResolution::Action(action)) => {
                match project.action(action).map(|action| &action.declaration) {
                    Some(ActionDeclaration::ManifestFile { manifest }) => {
                        reached.push(manifest.source());
                    }
                    Some(ActionDeclaration::DockerfileWithoutManifest { dockerfile }) => {
                        reached.push(*dockerfile);
                    }
                    Some(ActionDeclaration::ContainerImageInUses { .. }) | None => {}
                }
            }
            Some(
                UsesResolution::LocalWorkflowFileMissing | UsesResolution::DependsOnCallerCheckout,
            )
            | None => {}
        }
    }
    reached
}

fn local_reference_paths(project: &Project, document: &ProjectDocument) -> Vec<PathBuf> {
    let Some(root) = repository_root_of(project, document) else {
        return Vec::new();
    };
    project
        .uses_sites()
        .into_iter()
        .filter(|site| site.id.document == document.id())
        .filter_map(|site| match &site.specification.reference {
            UsesReference::Workspace { path } | UsesReference::SelfRepository { path } => Some(
                repository_path_segments(path)
                    .into_iter()
                    .fold(root.clone(), |directory, segment| directory.join(segment)),
            ),
            UsesReference::Repository(_)
            | UsesReference::UnresolvableRepository(_)
            | UsesReference::ContainerImage { .. }
            | UsesReference::Unknown(_) => None,
        })
        .collect()
}

fn finding_dependency_files(
    project: &Project,
    diagnostic: &Diagnostic,
    origin_path: &Path,
) -> BTreeSet<PathBuf> {
    location_dependency_files(
        project,
        diagnostic.origin(),
        diagnostic
            .found_inside()
            .iter()
            .chain(diagnostic.reported_through())
            .chain(diagnostic.related_locations()),
        origin_path,
    )
}

fn location_dependency_files<'location>(
    project: &Project,
    origin: Location,
    other_locations: impl Iterator<Item = &'location Location>,
    origin_path: &Path,
) -> BTreeSet<PathBuf> {
    let mut depends_on: BTreeSet<PathBuf> = other_locations
        .filter_map(|location| project.source(location.source))
        .map(|source| PathBuf::from(source.name()))
        .collect();
    let mut visited = BTreeSet::new();
    let mut pending = vec![origin.source];
    while let Some(source) = pending.pop() {
        if !visited.insert(source) {
            continue;
        }
        if let Some(name) = project.source(source).map(|source| source.name()) {
            depends_on.insert(PathBuf::from(name));
        }
        let Some(document) = project_file_document(project, source) else {
            continue;
        };
        depends_on.extend(local_reference_paths(project, document));
        pending.extend(callee_documents_and_files(project, document));
    }
    depends_on.remove(origin_path);
    depends_on
}

fn lsp_severity(severity: Severity) -> DiagnosticSeverity {
    match severity {
        Severity::Error => DiagnosticSeverity::ERROR,
        Severity::Warning => DiagnosticSeverity::WARNING,
        Severity::Information => DiagnosticSeverity::INFORMATION,
    }
}

fn statement_with_its_cause(diagnostic: &Diagnostic) -> String {
    match diagnostic.cause() {
        Some(cause) => format!("{}: {cause}", diagnostic.message()),
        None => diagnostic.message().to_owned(),
    }
}

fn editor_message_of(diagnostic: &Diagnostic) -> String {
    let statement = statement_with_its_cause(diagnostic);
    match diagnostic.help() {
        Some(help) => formatdoc! {r#"
            {statement}

            help: {help}"#
        },
        None => statement,
    }
}

fn prepare_fix(
    project: &Project,
    fix: &Fix,
    repository_uses: &BTreeMap<SourceId, Vec<Span>>,
    uri_of: &dyn Fn(&Path) -> Option<Uri>,
) -> Result<PublishedFix, UnplacedLocationReason> {
    let mut edits: Vec<FileEdits> = Vec::new();
    for edit in fix.edits() {
        let placed = place(project, edit.location, uri_of)?;
        let text_edit = TrackedTextEdit {
            edit: TextEdit {
                range: placed.range,
                new_text: edit.replacement.clone(),
            },
            replaced_text: placed.text,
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
    let kind = match fix.applicability() {
        FixApplicability::Safe => CodeActionKind::QUICKFIX,
        FixApplicability::NeedsReview | FixApplicability::RequiresChoice => {
            CodeActionKind::new(NEEDS_REVIEW_FIX_KIND)
        }
    };
    Ok(PublishedFix {
        touches_repository_reference: fix.edits().iter().any(|edit| {
            repository_uses
                .get(&edit.location.source)
                .is_some_and(|sites| {
                    sites.iter().any(|site| {
                        site.overlaps(edit.location.span) || site.contains_span(edit.location.span)
                    })
                })
        }),
        title: fix.title().to_owned(),
        kind,
        applicability: fix.applicability(),
        edits,
        validity: PublishedValidity::MatchesCurrentText,
    })
}

fn place_text(
    checked: &CheckedProject,
    location: Location,
    uri_of: &dyn Fn(&Path) -> Option<Uri>,
    remote_document_files: &dyn RemoteDocumentFiles,
    path_convention: PathConvention,
) -> Option<PlacedText> {
    let project = &checked.project;
    match place(project, location, uri_of) {
        Ok(placed) => Some(PlacedText {
            path: placed.path,
            uri: placed.uri,
            range: placed.range,
            text: placed.text,
        }),
        Err(UnplacedLocationReason::PathHasNoFileUri(_)) => {
            let source = project.source(location.source)?;
            let path = remote_document_files.file_of(
                checked.cache_directory.as_deref(),
                source.name(),
                source.text(),
            )?;
            Some(PlacedText {
                uri: file_uri_of_path(&path, path_convention)?,
                path,
                range: lsp_range(source, location.span)?,
                text: source.slice(location.span)?.to_owned(),
            })
        }
        Err(
            UnplacedLocationReason::SourceIsMissing
            | UnplacedLocationReason::SpanIsNotOnCharacterBoundaries,
        ) => None,
    }
}

fn prepare_rewrite(
    project: &Project,
    rewrite: &DescribedRewrite,
    touches_repository_reference: bool,
    uri_of: &dyn Fn(&Path) -> Option<Uri>,
) -> Result<PublishedRewrite, UnplacedLocationReason> {
    let origin = place(project, rewrite.location, uri_of)?;
    let edits = rewrite
        .edits
        .iter()
        .map(|edit| {
            place(
                project,
                Location {
                    source: rewrite.location.source,
                    span: edit.span,
                },
                uri_of,
            )
            .map(|placed| TrackedTextEdit {
                edit: TextEdit {
                    range: placed.range,
                    new_text: edit.replacement.clone(),
                },
                replaced_text: placed.text,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(PublishedRewrite {
        depends_on: location_dependency_files(
            project,
            rewrite.location,
            std::iter::empty(),
            &origin.path,
        ),
        syntax_context: syntax_context_of(project, rewrite.location),
        rewrite: PublishedFix {
            touches_repository_reference,
            title: rewrite.title.clone(),
            kind: CodeActionKind::REFACTOR_REWRITE,
            applicability: FixApplicability::NeedsReview,
            edits: vec![FileEdits {
                path: origin.path.clone(),
                uri: origin.uri,
                edits,
            }],
            validity: PublishedValidity::MatchesCurrentText,
        },
        path: origin.path,
        range: origin.range,
        origin_text: origin.text,
        validity: PublishedValidity::MatchesCurrentText,
    })
}

fn syntax_context_of(project: &Project, origin: Location) -> FindingSyntaxContext {
    let Some(document) = project
        .documents()
        .iter()
        .find(|document| document.source().id() == origin.source)
    else {
        return FindingSyntaxContext::OriginIsNotAWorkflowOrActionManifest;
    };
    ParsedYamlText::new(document.source(), &document.layout().yaml_stream).context_of(origin.span)
}

fn message_for_place_without_uri(project: &Project, location: Location, path: &Path) -> String {
    let line = project
        .source(location.source)
        .and_then(|source| source.line_column(location.span.start(), ColumnUnit::Utf8Bytes))
        .map_or_else(String::new, |position| {
            format!(":{}", position.one_based_line)
        });
    format!("the problem stands at {}{line}", path.display())
}

fn prepare_diagnostic(
    project: &Project,
    diagnostic: &actionlint_linter::report::Finding,
    repository_uses: &BTreeMap<SourceId, Vec<Span>>,
    uri_of: &dyn Fn(&Path) -> Option<Uri>,
    related_locations_by_document: &mut BTreeMap<PathBuf, usize>,
) -> Result<(PathBuf, Uri, PublishedDiagnostic), UnplacedLocationReason> {
    let origin = place(project, diagnostic.origin(), uri_of)?;
    let already_in_the_document = related_locations_by_document
        .get(&origin.path)
        .copied()
        .unwrap_or_default();
    let most_related_locations = MOST_RELATED_LOCATIONS_OF_ONE_DOCUMENT
        .saturating_sub(already_in_the_document)
        .min(MOST_RELATED_LOCATIONS_OF_ONE_DIAGNOSTIC);
    let related_location_count = diagnostic.found_inside().len()
        + diagnostic.reported_through().len()
        + diagnostic.related_locations().len();
    let mut related_information = diagnostic
        .found_inside()
        .iter()
        .map(|location| (location, PLACE_FOUND_INSIDE_MESSAGE))
        .chain(
            diagnostic
                .reported_through()
                .iter()
                .map(|location| (location, REPORTED_THROUGH_MESSAGE)),
        )
        .chain(
            diagnostic
                .related_locations()
                .iter()
                .map(|location| (location, RELATED_LOCATION_MESSAGE)),
        )
        .take(most_related_locations)
        .map(
            |(location, message)| match place(project, *location, uri_of) {
                Ok(placed) => Ok(DiagnosticRelatedInformation {
                    location: lsp_types::Location {
                        uri: placed.uri,
                        range: placed.range,
                    },
                    message: message.to_owned(),
                }),
                Err(UnplacedLocationReason::PathHasNoFileUri(path))
                    if message == PLACE_FOUND_INSIDE_MESSAGE =>
                {
                    Ok(DiagnosticRelatedInformation {
                        location: lsp_types::Location {
                            uri: origin.uri.clone(),
                            range: origin.range,
                        },
                        message: message_for_place_without_uri(project, *location, &path),
                    })
                }
                Err(reason) => Err(reason),
            },
        )
        .collect::<Result<Vec<_>, _>>()?;
    let published_related_locations = related_information.len();
    let left_out = related_location_count - published_related_locations;
    if left_out > 0 {
        related_information.push(DiagnosticRelatedInformation {
            location: lsp_types::Location {
                uri: origin.uri.clone(),
                range: origin.range,
            },
            message: format!("more related locations of this finding: {left_out}"),
        });
    }
    let fixes = diagnostic
        .fixes()
        .iter()
        .map(|fix| prepare_fix(project, fix, repository_uses, uri_of))
        .collect::<Result<Vec<_>, _>>()?;
    related_locations_by_document.insert(
        origin.path.clone(),
        already_in_the_document + published_related_locations,
    );
    let rule = diagnostic.rule().to_string();
    let depends_on = finding_dependency_files(project, diagnostic, &origin.path);
    let lsp_diagnostic = lsp_types::Diagnostic {
        range: origin.range,
        severity: Some(lsp_severity(diagnostic.severity())),
        code: Some(NumberOrString::String(diagnostic.code().to_string())),
        code_description: None,
        source: Some(DIAGNOSTIC_SOURCE.to_owned()),
        message: editor_message_of(diagnostic),
        related_information: (!related_information.is_empty()).then_some(related_information),
        tags: None,
        data: None,
    };
    Ok((
        origin.path,
        origin.uri,
        PublishedDiagnostic {
            rule,
            statement: statement_with_its_cause(diagnostic),
            help: diagnostic.help().map(str::to_owned),
            reported_text: diagnostic.reported_text(),
            github_verdict: diagnostic.github_failure(),
            diagnostic: lsp_diagnostic,
            fixes,
            origin_text: origin.text,
            syntax_context: Arc::new(syntax_context_of(project, diagnostic.origin())),
            depends_on,
            validity: PublishedValidity::MatchesCurrentText,
        },
    ))
}

pub fn prepare_analysis(
    projects: &[CheckedProject],
    uri_of: &dyn Fn(&Path) -> Option<Uri>,
    remote_document_files: &dyn RemoteDocumentFiles,
    path_convention: PathConvention,
) -> PublishedAnalysis {
    let placed_text_at = |checked: &CheckedProject, location: Location| {
        place_text(
            checked,
            location,
            uri_of,
            remote_document_files,
            path_convention,
        )
    };
    let mut files: BTreeMap<PathBuf, PublishedFile> = BTreeMap::new();
    let mut hover_targets = Vec::new();
    let mut rewrites: Vec<PublishedRewrite> = Vec::new();
    let mut links: Vec<PublishedNavigationLink> = Vec::new();
    let mut unplaced = Vec::new();
    let mut related_locations_by_document = BTreeMap::new();
    for checked in projects {
        let mut noted_reasons = BTreeSet::new();
        for note in checked.analysis.completeness.notes() {
            if let IncompletenessNote::Reason { reason, locations } = note {
                noted_reasons.extend(locations.iter().map(|location| (*location, reason)));
            }
        }
        for described in describe_uses_locations(&checked.project) {
            if let HoverTargetContent::UnavailableReference { reason } = &described.content
                && !noted_reasons.contains(&(described.location, reason.as_str()))
            {
                continue;
            }
            let Ok(placed) = place(&checked.project, described.location, uri_of) else {
                continue;
            };
            let Ok(content_reads) = described
                .content_reads
                .iter()
                .map(|location| {
                    place(&checked.project, *location, uri_of).map(|read| TextUnderRange {
                        range: read.range,
                        text: read.text,
                    })
                })
                .collect::<Result<Vec<_>, _>>()
            else {
                continue;
            };
            hover_targets.push(PublishedHoverTarget {
                depends_on: location_dependency_files(
                    &checked.project,
                    described.location,
                    std::iter::empty(),
                    &placed.path,
                ),
                syntax_context: syntax_context_of(&checked.project, described.location),
                path: placed.path,
                range: placed.range,
                origin_text: placed.text,
                content_reads,
                content: described.content,
                validity: PublishedValidity::MatchesCurrentText,
            });
        }
        for link in navigation_links(&checked.project) {
            let (Some(reference), Some(declaration)) = (
                placed_text_at(checked, link.reference),
                placed_text_at(checked, link.declaration),
            ) else {
                continue;
            };
            let Some(bindings) = link
                .bindings
                .iter()
                .map(|binding| placed_text_at(checked, *binding))
                .collect::<Option<Vec<PlacedText>>>()
            else {
                continue;
            };
            let published = PublishedNavigationLink {
                reference,
                declaration,
                bindings,
                validity: PublishedValidity::MatchesCurrentText,
            };
            if !links.contains(&published) {
                links.push(published);
            }
        }
        let mut repository_uses: BTreeMap<SourceId, Vec<Span>> = BTreeMap::new();
        for site in checked.project.uses_sites() {
            let repository_use =
                matches!(site.specification.reference, UsesReference::Repository(_));
            if repository_use && let Some(document) = checked.project.document(site.id.document) {
                let spans = repository_uses
                    .entry(site.id.document.source())
                    .or_default();
                spans.push(site.specification.text.span);
                spans.extend(
                    caller_with_keys(document, site.caller)
                        .into_iter()
                        .map(|(_, span)| span),
                );
            }
            for rewrite in rewrites_for_site(&checked.project, &site) {
                let Ok(published) =
                    prepare_rewrite(&checked.project, &rewrite, repository_use, uri_of)
                else {
                    continue;
                };
                let already_published = rewrites.iter().any(|earlier| {
                    earlier.path == published.path
                        && earlier.range == published.range
                        && earlier.rewrite.title == published.rewrite.title
                });
                if !already_published {
                    rewrites.push(published);
                }
            }
        }
        for diagnostic in &checked.analysis.diagnostics {
            let published = prepare_diagnostic(
                &checked.project,
                diagnostic,
                &repository_uses,
                uri_of,
                &mut related_locations_by_document,
            );
            match published {
                Ok((path, uri, mut published)) => {
                    let in_this_file = &mut files
                        .entry(path.clone())
                        .or_insert_with(|| PublishedFile {
                            path,
                            uri,
                            diagnostics: Vec::new(),
                        })
                        .diagnostics;
                    if let Some(previous) = in_this_file.last()
                        && previous.syntax_context == published.syntax_context
                    {
                        published.syntax_context = Arc::clone(&previous.syntax_context);
                    }
                    in_this_file.push(published);
                }
                Err(reason) => unplaced.push(UnplacedDiagnostic {
                    rule: diagnostic.rule().to_string(),
                    message: editor_message_of(diagnostic),
                    reason,
                }),
            }
        }
    }
    PublishedAnalysis {
        files: files.into_values().collect(),
        hover_targets,
        rewrites,
        navigation_links: links,
        unplaced,
        notes: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use indoc::indoc;
    use std::str::FromStr;

    use super::*;
    use crate::protocol::remote_documents::WithoutRemoteDocumentFiles;
    use actionlint_diagnostics::Completeness;
    use actionlint_diagnostics::DiagnosticCode;
    use actionlint_diagnostics::DiagnosticWording;
    use actionlint_diagnostics::RuleId;
    use actionlint_diagnostics::TextEdit as FixEdit;
    use actionlint_diagnostics::source_text::ByteOffset;
    use actionlint_diagnostics::source_text::SourceId;
    use actionlint_diagnostics::source_text::Span;
    use actionlint_linter::report::CheckReport;
    use actionlint_semantic::DocumentRole;
    use actionlint_semantic::ProjectBuilder;
    use actionlint_workflow::model::DocumentKind;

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
    fn findings_carry_reported_through_and_related_locations_and_fixes_or_unplaced_reason() {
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
            .with_related_location(location(second, 0, 1))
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
            analysis: CheckReport::new(Completeness::complete()).with_project_diagnostics(vec![
                placed,
                diagnostic(location(SourceId::new(9), 0, 0)),
                diagnostic(location(first, 2, 3)),
                diagnostic(location(first, 0, 1)).with_fix(unfixable_edit),
                diagnostic(location(first, 0, 1)).with_reported_through(location(
                    SourceId::new(9),
                    0,
                    0,
                )),
            ]),
            plugin_failures: Vec::new(),
            unavailable_plugins: Vec::new(),
            hidden_remote_findings: 0,
            cache_directory: None,
        };
        let published = prepare_analysis(
            std::slice::from_ref(&checked),
            &|path| Uri::from_str(&format!("file://{}", path.display())).ok(),
            &WithoutRemoteDocumentFiles,
            PathConvention::Posix,
        );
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
        similar_asserts::assert_eq!(
            actual: published.files,
            expected: [PublishedFile {
                path: PathBuf::from("/repository/a.yml"),
                uri: uri("file:///repository/a.yml"),
                diagnostics: vec![PublishedDiagnostic {
                    rule: "job-id".to_owned(),
                    statement: "job id is invalid".to_owned(),
                    help: None,
                    reported_text: None,
                    github_verdict: None,
                    diagnostic: lsp_types::Diagnostic {
                        range: range(0, 1),
                        severity: Some(DiagnosticSeverity::INFORMATION),
                        code: Some(NumberOrString::String("invalid-job-id".to_owned())),
                        code_description: None,
                        source: Some(DIAGNOSTIC_SOURCE.to_owned()),
                        message: "job id is invalid".to_owned(),
                        related_information: Some(vec![
                            DiagnosticRelatedInformation {
                                location: lsp_types::Location {
                                    uri: uri("file:///repository/b.yml"),
                                    range: range(1, 2),
                                },
                                message: REPORTED_THROUGH_MESSAGE.to_owned(),
                            },
                            DiagnosticRelatedInformation {
                                location: lsp_types::Location {
                                    uri: uri("file:///repository/b.yml"),
                                    range: range(0, 1),
                                },
                                message: RELATED_LOCATION_MESSAGE.to_owned(),
                            },
                        ]),
                        tags: None,
                        data: None,
                    },
                    fixes: vec![PublishedFix {
                        touches_repository_reference: false,
                        title: "Rename".to_owned(),
                        kind: CodeActionKind::QUICKFIX,
                        applicability: FixApplicability::Safe,
                        edits: vec![FileEdits {
                            path: PathBuf::from("/repository/b.yml"),
                            uri: uri("file:///repository/b.yml"),
                            edits: vec![TrackedTextEdit {
                                edit: TextEdit {
                                    range: range(0, 2),
                                    new_text: "c".to_owned(),
                                },
                                replaced_text: "bb".to_owned(),
                            }],
                        }],
                        validity: PublishedValidity::MatchesCurrentText,
                    }],
                    origin_text: "a".to_owned(),
                    syntax_context: Arc::new(
                        FindingSyntaxContext::OriginIsNotAWorkflowOrActionManifest,
                    ),
                    depends_on: BTreeSet::from([PathBuf::from("/repository/b.yml")]),
                    validity: PublishedValidity::MatchesCurrentText,
                }],
            }]
        );
        let unplaced = |reason| UnplacedDiagnostic {
            rule: "job-id".to_owned(),
            message: "job id is invalid".to_owned(),
            reason,
        };
        similar_asserts::assert_eq!(
            actual: published.unplaced,
            expected: [
                unplaced(UnplacedLocationReason::SourceIsMissing),
                unplaced(UnplacedLocationReason::SpanIsNotOnCharacterBoundaries),
                unplaced(UnplacedLocationReason::SpanIsNotOnCharacterBoundaries),
                unplaced(UnplacedLocationReason::SourceIsMissing),
            ]
        );
        let without_uris = prepare_analysis(
            &[checked],
            &|_| None,
            &WithoutRemoteDocumentFiles,
            PathConvention::Posix,
        );
        assert!(without_uris.files.is_empty());
        similar_asserts::assert_eq!(
            actual: without_uris.unplaced[0],
            expected: unplaced(UnplacedLocationReason::PathHasNoFileUri(PathBuf::from(
                "/repository/a.yml"
            )))
        );
    }

    #[test]
    fn place_in_called_file_becomes_related_information_or_message() {
        const MANIFEST: &str = "github.com/octo/a/action.yml@v1";
        let mut builder = ProjectBuilder::new();
        let workflow = builder.add_source("/repository/a.yml", "uses\n").unwrap();
        let manifest = builder
            .add_source(MANIFEST, concat!("name\n", "runs\n"))
            .unwrap();
        let checked = CheckedProject {
            project: builder.build(),
            analysis: CheckReport::new(Completeness::complete()).with_project_diagnostics(vec![
                diagnostic(location(workflow, 0, 4))
                    .with_place_found_inside(location(manifest, 5, 9)),
            ]),
            plugin_failures: Vec::new(),
            unavailable_plugins: Vec::new(),
            hidden_remote_findings: 0,
            cache_directory: None,
        };
        let related_information = |uri_of: &dyn Fn(&Path) -> Option<Uri>| {
            let published = prepare_analysis(
                std::slice::from_ref(&checked),
                uri_of,
                &WithoutRemoteDocumentFiles,
                PathConvention::Posix,
            );
            published.files[0].diagnostics[0]
                .diagnostic
                .related_information
                .as_ref()
                .unwrap()
                .iter()
                .map(|related| {
                    (
                        related.location.uri.as_str().to_owned(),
                        related.location.range.start.line,
                        related.message.clone(),
                    )
                })
                .collect::<Vec<_>>()
        };
        similar_asserts::assert_eq!(
            actual: [
                related_information(&|path| Some(uri(&format!("file:///{}", path.display())))),
                related_information(&|path| {
                    (path != Path::new(MANIFEST)).then(|| uri("file:///repository/a.yml"))
                }),
            ],
            expected: [
                vec![(
                    format!("file:///{MANIFEST}"),
                    1,
                    PLACE_FOUND_INSIDE_MESSAGE.to_owned()
                )],
                vec![(
                    "file:///repository/a.yml".to_owned(),
                    0,
                    format!("the problem stands at {MANIFEST}:2")
                )],
            ]
        );
    }

    #[test]
    fn finding_publishes_first_hundred_related_locations_and_count_of_rest() {
        let mut builder = ProjectBuilder::new();
        let source = builder.add_source("/repository/a.yml", "aé\n").unwrap();
        let project = builder.build();
        let origin = location(source, 0, 1);
        let behind_150_aliases = (0..150).fold(diagnostic(origin), |diagnostic, _| {
            diagnostic.with_reported_through(origin)
        });
        let uri_of = |path: &Path| Uri::from_str(&format!("file://{}", path.display())).ok();
        let (_, _, published) = prepare_diagnostic(
            &project,
            &actionlint_linter::report::Finding::project(behind_150_aliases),
            &BTreeMap::new(),
            &uri_of,
            &mut BTreeMap::new(),
        )
        .unwrap();
        let related = published.diagnostic.related_information.unwrap();
        let messages = related.iter().map(|related| related.message.as_str());
        let mut messages: Vec<&str> = messages.collect();
        let about_the_others = messages.pop();
        similar_asserts::assert_eq!(
            actual: (
                messages,
                about_the_others,
                related.last().map(|last| last.location.range)
            ),
            expected: (
                vec![REPORTED_THROUGH_MESSAGE; 100],
                Some("more related locations of this finding: 50"),
                Some(published.diagnostic.range)
            )
        );
    }

    #[test]
    fn document_publishes_two_thousand_related_locations_then_counts() {
        let mut builder = ProjectBuilder::new();
        let crowded = builder.add_source("/repository/a.yml", "aé\n").unwrap();
        let other = builder.add_source("/repository/b.yml", "bb\n").unwrap();
        let project = builder.build();
        let behind = |aliases: usize, source: SourceId| {
            let origin = location(source, 0, 1);
            (0..aliases).fold(diagnostic(origin), |diagnostic, _| {
                diagnostic.with_reported_through(origin)
            })
        };
        let mut diagnostics = vec![behind(100, crowded); 19];
        diagnostics.extend([
            behind(60, crowded),
            behind(50, crowded),
            behind(3, crowded),
            behind(0, crowded),
            behind(3, other),
        ]);
        let checked = CheckedProject {
            project,
            analysis: CheckReport::new(Completeness::complete())
                .with_project_diagnostics(diagnostics),
            plugin_failures: Vec::new(),
            unavailable_plugins: Vec::new(),
            hidden_remote_findings: 0,
            cache_directory: None,
        };
        let published = prepare_analysis(
            &[checked],
            &|path| Uri::from_str(&format!("file://{}", path.display())).ok(),
            &WithoutRemoteDocumentFiles,
            PathConvention::Posix,
        );
        let places_and_other_count = |published: &PublishedDiagnostic| {
            let related = published.diagnostic.related_information.iter().flatten();
            let (places, others): (Vec<&str>, Vec<&str>) = related
                .map(|related| related.message.as_str())
                .partition(|message| *message == REPORTED_THROUGH_MESSAGE);
            (places.len(), others.join(", "))
        };
        let by_file: Vec<Vec<(usize, String)>> = published
            .files
            .iter()
            .map(|file| {
                file.diagnostics
                    .iter()
                    .map(places_and_other_count)
                    .collect()
            })
            .collect();
        let mut in_the_crowded_document = vec![(100, String::new()); 19];
        in_the_crowded_document.extend([
            (60, String::new()),
            (40, "more related locations of this finding: 10".to_owned()),
            (0, "more related locations of this finding: 3".to_owned()),
            (0, String::new()),
        ]);
        similar_asserts::assert_eq!(
            actual: by_file,
            expected: [in_the_crowded_document, vec![(3, String::new())]]
        );
    }

    #[test]
    fn neighbouring_findings_in_one_scalar_share_its_syntax_context_and_a_finding_in_another_does_not()
     {
        let text = indoc! {r#"
            on: push
            name: first second
        "#};
        let mut builder = ProjectBuilder::new();
        builder
            .add_document(
                "/repository/ci.yml",
                text,
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        let project = builder.build();
        let source = project.documents()[0].source().id();
        let finding_at = |found: &str| {
            let start = text.find(found).unwrap();
            let span = Span::new(
                ByteOffset::from_usize(start).unwrap(),
                ByteOffset::from_usize(start + found.len()).unwrap(),
            );
            diagnostic(Location {
                source,
                span: span.unwrap(),
            })
        };
        let checked = CheckedProject {
            project,
            analysis: CheckReport::new(Completeness::complete())
                .with_project_diagnostics(["push", "first", "second"].map(finding_at).to_vec()),
            plugin_failures: Vec::new(),
            unavailable_plugins: Vec::new(),
            hidden_remote_findings: 0,
            cache_directory: None,
        };
        let published = prepare_analysis(
            &[checked],
            &|path| Uri::from_str(&format!("file://{}", path.display())).ok(),
            &WithoutRemoteDocumentFiles,
            PathConvention::Posix,
        );
        let [on, first_in_name, second_in_name] = published.files[0].diagnostics.as_slice() else {
            panic!("{:?}", published.files);
        };
        similar_asserts::assert_eq!(
            actual: (
                Arc::ptr_eq(&on.syntax_context, &first_in_name.syntax_context),
                Arc::ptr_eq(&first_in_name.syntax_context, &second_in_name.syntax_context),
            ),
            expected: (false, true)
        );
    }

    #[test]
    fn editor_message_holds_statement_cause_blank_line_and_help() {
        let mut builder = ProjectBuilder::new();
        let first = builder.add_source("/repository/a.yml", "aé\n").unwrap();
        let project = builder.build();
        let with_help = |origin| {
            Diagnostic::new(
                RuleId::new("job-id").unwrap(),
                DiagnosticCode::new("invalid-job-id").unwrap(),
                Severity::Information,
                origin,
                DiagnosticWording::stating("job id is invalid")
                    .with_cause("it starts with a digit")
                    .with_help(r#"an id starts with an ASCII letter or "_""#),
            )
        };
        let editor_message = indoc! {r#"
            job id is invalid: it starts with a digit

            help: an id starts with an ASCII letter or "_""#};
        let checked = CheckedProject {
            project,
            analysis: CheckReport::new(Completeness::complete()).with_project_diagnostics(vec![
                with_help(location(first, 0, 1)),
                with_help(location(first, 2, 3)),
            ]),
            plugin_failures: Vec::new(),
            unavailable_plugins: Vec::new(),
            hidden_remote_findings: 0,
            cache_directory: None,
        };
        let published = prepare_analysis(
            &[checked],
            &|path| Uri::from_str(&format!("file://{}", path.display())).ok(),
            &WithoutRemoteDocumentFiles,
            PathConvention::Posix,
        );
        similar_asserts::assert_eq!(
            actual: published.files[0].diagnostics[0].diagnostic.message,
            expected: editor_message
        );
        similar_asserts::assert_eq!(
            actual: published.unplaced,
            expected: [UnplacedDiagnostic {
                rule: "job-id".to_owned(),
                message: editor_message.to_owned(),
                reason: UnplacedLocationReason::SpanIsNotOnCharacterBoundaries,
            }]
        );
    }

    #[test]
    fn finding_depends_on_callees_and_reported_through_callers() {
        use actionlint::host::RemoteRepositoryFiles;
        use actionlint::in_memory_check::InMemoryFile;
        use actionlint::in_memory_check::check_in_memory_files;
        use actionlint::memory::InMemoryRemoteRepositoryFiles;
        use actionlint_semantic::RemoteFileLocation;
        use actionlint_semantic::RemoteRepository;
        use actionlint_semantic::RemoteRepositoryHost;
        use actionlint_semantic::RemoteRevision;
        let file = |path: &str, text: &str| InMemoryFile {
            path: path.to_owned(),
            text: text.to_owned(),
        };
        let files = [
            file(
                ".github/workflows/ci.yml",
                indoc! {r#"
                    on: push
                    jobs:
                      build:
                        runs-on: ubuntu-latest
                        steps:
                          - uses: ./actions/setup
                          - uses: ./docker-only
                          - uses: docker://alpine:3
                          - uses: ./missing
                          - uses: octo/remote@v1
                      call:
                        uses: ./.github/workflows/reusable.yml
                      absent:
                        uses: ./.github/workflows/absent.yml
                "#},
            ),
            file(
                ".github/workflows/reusable.yml",
                indoc! {r#"
                    on: workflow_call
                    jobs:
                      run:
                        runs-on: ubuntu-latest
                        steps:
                          - run: echo
                "#},
            ),
            file(
                "actions/setup/action.yml",
                indoc! {r#"
                    name: setup
                    description: setup
                    runs:
                      using: composite
                      steps:
                        - uses: ./actions/inner
                "#},
            ),
            file(
                "actions/inner/action.yml",
                indoc! {r#"
                    name: inner
                    description: inner
                    runs:
                      using: composite
                      steps:
                        - run: echo
                          shell: bash
                "#},
            ),
            file("docker-only/Dockerfile", "FROM alpine\n"),
        ];
        let remote_action = RemoteFileLocation {
            revision: RemoteRevision {
                repository: RemoteRepository {
                    host: RemoteRepositoryHost::GitHubDotCom,
                    owner: "octo".to_owned(),
                    name: "remote".to_owned(),
                },
                git_ref: "v1".to_owned(),
            },
            path: "action.yml".to_owned(),
        };
        let remote_files = |_policy, _directory: &Path| -> Box<dyn RemoteRepositoryFiles> {
            Box::new(InMemoryRemoteRepositoryFiles::new().with_file(
                &remote_action,
                indoc! {r#"
                    name: remote
                    description: remote
                    runs:
                      using: composite
                      steps:
                        - uses: ./local
                "#},
            ))
        };
        let checked = check_in_memory_files(&files, None, &remote_files, None).unwrap();
        let project = &checked[0].project;
        let source_by_name = |name: &str| {
            project
                .documents()
                .iter()
                .find(|document| document.source().name() == name)
                .map(|document| document.source().id())
                .unwrap()
        };
        let remote_name = project
            .documents()
            .iter()
            .find(|document| document.origin() == DocumentOrigin::RemoteRepositoryFile)
            .map(|document| document.source().name().to_owned())
            .unwrap();
        let finding = diagnostic(location(source_by_name(".github/workflows/ci.yml"), 0, 2))
            .with_reported_through(location(
                source_by_name(".github/workflows/reusable.yml"),
                0,
                2,
            ));
        similar_asserts::assert_eq!(
            actual: finding_dependency_files(project, &finding, Path::new(".github/workflows/ci.yml")),
            expected: [
                ".github/workflows/absent.yml",
                ".github/workflows/reusable.yml",
                "actions/inner",
                "actions/inner/action.yml",
                "actions/setup",
                "actions/setup/action.yml",
                "docker-only",
                "docker-only/Dockerfile",
                "missing",
                remote_name.as_str(),
            ]
            .into_iter()
            .map(PathBuf::from)
            .collect::<BTreeSet<_>>()
        );
    }
}
