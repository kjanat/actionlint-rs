use crate::interface::ProposedEdit;
use crate::interface::ProposedFix;
use crate::interface::Reporter;
use crate::interface::Resolution;
use crate::interface::Rule;
use crate::interface::RuleCode;
use crate::interface::RuleContext;
use crate::interface::RuleMetadata;
use crate::rules::edits::editable_source_text;
use crate::rules::edits::report_with_fix_when_available;
use crate::rules::edits::verbatim_scalar_replacement;
use crate::subjects::UsesStep;
use crate::subjects::UsesStepView;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::single_close_spelling;
use actionlint_semantic::ReferenceUnavailability;
use actionlint_workflow::model::ActionHost;
use actionlint_workflow::model::RepositoryReference;
use actionlint_workflow::model::UsesReference;
use actionlint_workflow::model::is_full_commit_object_id;

pub struct MissingRepositoryAction;

/// The runner looks for an action manifest or Dockerfile in the requested directory.
///
/// - [`ActionManager.cs`, lines 1436 to 1544][action-files]
///
/// [action-files]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionManager.cs#L1436-L1544
pub const REPOSITORY_ACTION_NOT_FOUND: RuleCode =
    RuleCode::evaluation_error("repository-action-not-found");

pub const REPOSITORY_REF_NOT_FOUND: RuleCode =
    RuleCode::evaluation_error("repository-ref-not-found");

impl Rule for MissingRepositoryAction {
    type Subject = UsesStep;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "missing-repository-action",
        "Report a missing repository ref or an action missing at that ref",
        &[&REPOSITORY_ACTION_NOT_FOUND, &REPOSITORY_REF_NOT_FOUND],
    );

    fn check<'project>(
        &self,
        subject: &UsesStepView<'project>,
        context: &RuleContext<'project, UsesStep>,
        report: &mut Reporter,
    ) {
        let UsesReference::Repository(repository) = &subject.uses.reference else {
            return;
        };
        let Resolution::Unavailable(unavailable) = context.callee() else {
            return;
        };
        let Some(git_ref) = repository.git_ref.as_deref() else {
            return;
        };
        let uses = &subject.uses.text;
        let ref_span = subject
            .uses
            .written_ref_span(context.scope().document.source());
        let path = official_path(repository);
        let (code, span, message) = match unavailable.reason {
            ReferenceUnavailability::RevisionNotFound => (
                &REPOSITORY_REF_NOT_FOUND,
                ref_span.unwrap_or(uses.span),
                format!(
                    "GitHub could not find ref \"{git_ref}\" in {}/{}",
                    repository.owner, repository.repository
                ),
            ),
            ReferenceUnavailability::ActionFilesMissing
            | ReferenceUnavailability::RepositoryMissingOrInaccessible => {
                if let Some(corrected) = path.as_deref().and_then(corrected_action) {
                    let mut replacement = format!("{}/{}", repository.owner, corrected.path);
                    let can_edit = corrected.can_correct_at(git_ref);
                    if can_edit {
                        replacement.push('@');
                        replacement.push_str(git_ref);
                    }
                    let edit = uses.text_span.filter(|_| can_edit).and_then(|span| {
                        verbatim_scalar_replacement(context, span, &uses.value, &replacement)
                    });
                    report_with_fix_when_available(
                        report,
                        &REPOSITORY_ACTION_NOT_FOUND,
                        uses.span,
                        format!(
                            "Check the spelling of \"{}\". Did you mean \"{replacement}\"?",
                            uses.value
                        ),
                        edit.map(|edit| ProposedFix {
                            title: format!("Write \"{replacement}\""),
                            applicability: FixApplicability::NeedsReview,
                            edits: vec![edit],
                        }),
                    );
                    return;
                }
                if unavailable.reason == ReferenceUnavailability::RepositoryMissingOrInaccessible {
                    return;
                }
                (
                    &REPOSITORY_ACTION_NOT_FOUND,
                    uses.span,
                    format!("GitHub could not find an action at \"{}\"", uses.value),
                )
            }
            ReferenceUnavailability::PinnedCommitOrFileMissing => {
                report.report(
                    &REPOSITORY_ACTION_NOT_FOUND,
                    uses.span,
                    format!(
                        "GitHub could not find the commit or action at \"{}\"",
                        uses.value
                    ),
                );
                return;
            }
            ReferenceUnavailability::LocalActionMissing
            | ReferenceUnavailability::WorkflowFileMissing
            | ReferenceUnavailability::StaleWhileOffline
            | ReferenceUnavailability::OutsideSuppliedFiles
            | ReferenceUnavailability::NotCachedWhileOffline
            | ReferenceUnavailability::RetrievalFailed { .. }
            | ReferenceUnavailability::LocalFileUnreadable { .. }
            | ReferenceUnavailability::LocalDirectoryMatchesOnlyWithoutCase { .. }
            | ReferenceUnavailability::HostNotSupported
            | ReferenceUnavailability::PathLeavesTheRepository => return,
        };
        let Some(action) = path
            .as_deref()
            .filter(|_| !is_full_commit_object_id(git_ref))
            .and_then(|path| official_actions().find(|action| action.path == path))
        else {
            report.report(code, span, message);
            return;
        };
        let tags: Vec<_> = action.tags().filter(|tag| *tag != git_ref).collect();
        if tags.is_empty() {
            report.report(code, span, message);
            return;
        }
        let wording = DiagnosticWording::stating(message).with_help(format!(
            "Known major tags for actions/{}: {}",
            action.path,
            tags.join(", ")
        ));
        let Some(edit_span) =
            ref_span.filter(|span| editable_source_text(context, *span).is_some())
        else {
            report.report(code, span, wording);
            return;
        };
        report.report_with_fixes(
            code,
            span,
            wording,
            tags.into_iter().map(|tag| ProposedFix {
                title: format!("Use actions/{}@{tag}", action.path),
                applicability: FixApplicability::RequiresChoice,
                edits: vec![ProposedEdit {
                    span: edit_span,
                    replacement: tag.to_owned(),
                }],
            }),
        );
    }
}

// Refresh with `pnpm run record:official-actions`. Only lookup results establish absence.
struct OfficialAction {
    path: &'static str,
    major_tags: &'static str,
}

impl OfficialAction {
    fn can_correct_at(&self, git_ref: &str) -> bool {
        let major = git_ref.strip_prefix('v').is_some_and(|version| {
            !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit())
        });
        !major || self.tags().any(|tag| tag == git_ref)
    }

    fn tags(&self) -> impl Iterator<Item = &'static str> {
        self.major_tags.split_ascii_whitespace()
    }
}

fn official_actions() -> impl Iterator<Item = OfficialAction> {
    include_str!("official_actions.txt").lines().map(|line| {
        let (path, major_tags) = line.split_once('\t').unwrap_or((line, ""));
        OfficialAction { path, major_tags }
    })
}

fn official_path(repository: &RepositoryReference) -> Option<String> {
    if repository.host != ActionHost::DefaultHost
        || !repository.owner.eq_ignore_ascii_case("actions")
    {
        return None;
    }
    let mut path = repository.repository.to_ascii_lowercase();
    if let Some(subpath) = &repository.subpath {
        path.push('/');
        path.push_str(subpath);
    }
    Some(path)
}

fn corrected_action(path: &str) -> Option<OfficialAction> {
    let candidate =
        single_close_spelling(path, official_actions().map(|action| action.path))?.candidate;
    official_actions().find(|action| action.path == candidate)
}
