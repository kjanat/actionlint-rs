use actionlint_diagnostic::{DiagnosticWording, Location, Severity};
use actionlint_project_model::{
    CallChainOutcome, DocumentOrigin, UsesSiteId, calls_inside_called_files,
};
use actionlint_rule_analysis::rule_interface::{
    Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_rule_analysis::subjects::{UsesReference, UsesReferenceSite, UsesReferenceView};
use actionlint_workflow_documents::model::{
    RepositoryReference, UsesReference as UsesReferenceKind, is_full_commit_object_id,
};

pub struct UnpinnedReferenceInsideCalledFile;

pub const PINNED_CALL_RUNS_UNPINNED_ACTION: RuleCode =
    RuleCode::new("pinned-call-runs-unpinned-action", Severity::Warning);

pub const UNPINNED_CALL_RUNS_UNPINNED_ACTION: RuleCode =
    RuleCode::new("unpinned-call-runs-unpinned-action", Severity::Information);

impl Rule for UnpinnedReferenceInsideCalledFile {
    type Subject = UsesReference;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "unpinned-reference-inside-called-file",
        "Report calls of an action or reusable workflow that itself calls one by a tag or branch",
        &[
            &PINNED_CALL_RUNS_UNPINNED_ACTION,
            &UNPINNED_CALL_RUNS_UNPINNED_ACTION,
        ],
    );

    fn check<'project>(
        &self,
        subject: &UsesReferenceView<'project>,
        context: &RuleContext<'project, UsesReference>,
        report: &mut Reporter,
    ) {
        let document = context.scope().document;
        let UsesReferenceKind::Repository(called) = &subject.specification.reference else {
            return;
        };
        if document.origin() != DocumentOrigin::ProjectFile {
            return;
        }
        let (kind, site) = match subject.site {
            UsesReferenceSite::Step { .. } => (
                "action",
                UsesSiteId::step(document.id(), subject.specification),
            ),
            UsesReferenceSite::ReusableWorkflowCall { .. } => (
                "reusable workflow",
                UsesSiteId::job(document.id(), subject.specification),
            ),
        };
        let project = context.project();
        let mut places: Vec<Location> = Vec::new();
        let mut first_unpinned = None;
        for call in calls_inside_called_files(project, site, &|inner| {
            runs_the_same_code_in_every_run(&inner.specification.reference)
        }) {
            let UsesReferenceKind::Repository(inner) = &call.site.specification.reference else {
                continue;
            };
            if !is_unpinned(inner)
                || call.outcome == CallChainOutcome::CallSkippedByConstantCondition
            {
                continue;
            }
            let place = Location {
                source: call.site.location.document.source(),
                span: call.site.location.span,
            };
            if !places.contains(&place) {
                places.push(place);
            }
            first_unpinned.get_or_insert(inner);
        }
        let Some(first_unpinned) = first_unpinned else {
            return;
        };
        let name = called.name_with_a_readable_ref();
        let inner = first_unpinned.name_with_a_readable_ref();
        let (code, statement) = if is_unpinned(called) {
            (
                &UNPINNED_CALL_RUNS_UNPINNED_ACTION,
                format!(
                    "{kind} \"{name}\" runs \"{inner}\", which can change without a new version of \"{}/{}\"",
                    called.owner, called.repository
                ),
            )
        } else {
            (
                &PINNED_CALL_RUNS_UNPINNED_ACTION,
                format!(
                    "{kind} \"{name}\" is pinned to a commit and runs \"{inner}\", which can still change"
                ),
            )
        };
        let request = places
            .first()
            .and_then(|place| {
                project
                    .documents()
                    .iter()
                    .find(|document| document.source().id() == place.source)
            })
            .and_then(|document| project.remote_document_revision(document.id()))
            .map_or_else(
                || "ask its author for one".to_owned(),
                |revision| format!("ask for one at {}", revision.repository.issues_address()),
            );
        report.report_found_inside(
            code,
            subject.specification.text.span,
            &places,
            DiagnosticWording::stating(statement).with_help(format!(
                "use a version that pins \"{}/{}\" to a commit, or {request}",
                first_unpinned.owner, first_unpinned.repository
            )),
        );
    }
}

fn is_unpinned(reference: &RepositoryReference) -> bool {
    reference
        .git_ref
        .as_ref()
        .is_some_and(|git_ref| !is_full_commit_object_id(git_ref))
}

/// `$/` names the declaring repository at the revision that the caller chose.
fn runs_the_same_code_in_every_run(reference: &UsesReferenceKind) -> bool {
    match reference {
        UsesReferenceKind::Repository(repository) => !is_unpinned(repository),
        UsesReferenceKind::SelfRepository { .. } => true,
        UsesReferenceKind::UnresolvableRepository(_)
        | UsesReferenceKind::Workspace { .. }
        | UsesReferenceKind::ContainerImage { .. }
        | UsesReferenceKind::Unknown(_) => false,
    }
}
