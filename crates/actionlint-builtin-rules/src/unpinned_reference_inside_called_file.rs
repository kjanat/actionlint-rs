use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::DistinctValues;
use actionlint_diagnostic::Location;
use actionlint_diagnostic::Severity;
use actionlint_project_model::CallChainOutcome;
use actionlint_project_model::DocumentOrigin;
use actionlint_project_model::FileBehindACall;
use actionlint_project_model::Project;
use actionlint_project_model::UsesSiteId;
use actionlint_project_model::host_ports::RemoteRepository;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::UsesReference;
use actionlint_rule_analysis::subjects::UsesReferenceSite;
use actionlint_rule_analysis::subjects::UsesReferenceView;
use actionlint_workflow_documents::model::ActionExecution;
use actionlint_workflow_documents::model::ContainerImageSource;
use actionlint_workflow_documents::model::RepositoryReference;
use actionlint_workflow_documents::model::UsesReference as UsesReferenceKind;
use actionlint_workflow_documents::model::is_full_commit_object_id;

use crate::unpinned_reference::can_change_under_its_name;

pub struct UnpinnedReferenceInsideCalledFile;

pub const PINNED_CALL_RUNS_UNPINNED_ACTION: RuleCode =
    RuleCode::new("pinned-call-runs-unpinned-action", Severity::Warning);

pub const UNPINNED_CALL_RUNS_UNPINNED_ACTION: RuleCode =
    RuleCode::new("unpinned-call-runs-unpinned-action", Severity::Information);

impl Rule for UnpinnedReferenceInsideCalledFile {
    type Subject = UsesReference;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "unpinned-reference-inside-called-file",
        "Report calls of an action or reusable workflow that itself runs an action, a workflow or an image that is not pinned",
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
        let files = context.call_chains().files_behind_call(site, &|inner| {
            runs_the_code_that_the_call_chose(&inner.specification.reference, called)
        });
        let mut known_locations = DistinctValues::default();
        let places: Vec<UnpinnedPlace> = files
            .iter()
            .flat_map(|file| unpinned_places_in(project, file, called))
            .filter(|place| known_locations.add(place.location))
            .collect();
        let Some(first) = places.first() else {
            return;
        };
        let name = called.name_with_a_readable_ref();
        let (code, statement) = if is_unpinned(called) {
            (
                &UNPINNED_CALL_RUNS_UNPINNED_ACTION,
                format!(
                    "{kind} \"{name}\" uses something that isn't pinned, so what it runs can change"
                ),
            )
        } else {
            (
                &PINNED_CALL_RUNS_UNPINNED_ACTION,
                format!(
                    "{kind} \"{name}\" is pinned, but something it uses isn't, so what it runs can still change"
                ),
            )
        };
        let (cause, pin) = match &first.target {
            UnpinnedTarget::Repository(inner) => (
                format!(
                    "\"{}\" names a tag or a branch",
                    inner.name_with_a_readable_ref()
                ),
                format!("pins \"{}/{}\" to a commit", inner.owner, inner.repository),
            ),
            UnpinnedTarget::ContainerImage(image) => (
                format!("container image \"docker://{image}\" has no digest"),
                format!("pins \"docker://{image}\" to a digest"),
            ),
        };
        let issues = first.repository.issues_address();
        let locations: Vec<Location> = places.iter().map(|place| place.location).collect();
        report.report_found_inside(
            code,
            subject.specification.occurrence_span(),
            &locations,
            DiagnosticWording::stating(statement)
                .with_cause(cause)
                .with_help(format!(
                    "use a version that {pin}, or ask for one at {issues}"
                )),
        );
    }
}

struct UnpinnedPlace<'project> {
    repository: &'project RemoteRepository,
    location: Location,
    target: UnpinnedTarget<'project>,
}

enum UnpinnedTarget<'project> {
    Repository(&'project RepositoryReference),
    ContainerImage(&'project str),
}

fn unpinned_places_in<'project>(
    project: &'project Project,
    file: &FileBehindACall<'project>,
    called: &RepositoryReference,
) -> Vec<UnpinnedPlace<'project>> {
    let Some(revision) = project.remote_document_revision(file.document) else {
        return Vec::new();
    };
    let place = |span, target| UnpinnedPlace {
        repository: &revision.repository,
        location: Location {
            source: file.document.source(),
            span,
        },
        target,
    };
    let image_of_the_action = project
        .document(file.document)
        .and_then(|document| document.action_manifest())
        .and_then(|manifest| manifest.runs.as_ref())
        .and_then(|runs| match &runs.execution {
            ActionExecution::Container(container) => container.image.as_ref(),
            ActionExecution::Composite(_)
            | ActionExecution::JavaScript(_)
            | ActionExecution::Plugin(_)
            | ActionExecution::Undetermined => None,
        })
        .filter(|_| can_run(file.outcome))
        .and_then(|image| match &image.value {
            ContainerImageSource::RegistryImage { image: name }
                if can_change_under_its_name(name) =>
            {
                Some(place(image.span, UnpinnedTarget::ContainerImage(name)))
            }
            ContainerImageSource::RegistryImage { .. }
            | ContainerImageSource::DockerfileInActionDirectory { .. }
            | ContainerImageSource::Unrecognized { .. } => None,
        });
    let calls = file
        .calls
        .iter()
        .filter(|call| can_run(call.outcome))
        .filter_map(|call| {
            let target = match &call.site.specification.reference {
                UsesReferenceKind::Repository(inner)
                    if is_unpinned(inner) && !is_the_version_of_the_call(inner, called) =>
                {
                    UnpinnedTarget::Repository(inner)
                }
                UsesReferenceKind::ContainerImage { image } if can_change_under_its_name(image) => {
                    UnpinnedTarget::ContainerImage(image)
                }
                UsesReferenceKind::Repository(_)
                | UsesReferenceKind::ContainerImage { .. }
                | UsesReferenceKind::UnresolvableRepository(_)
                | UsesReferenceKind::Workspace { .. }
                | UsesReferenceKind::SelfRepository { .. }
                | UsesReferenceKind::Unknown(_) => return None,
            };
            Some(place(call.site.location.span, target))
        });
    image_of_the_action.into_iter().chain(calls).collect()
}

fn can_run(outcome: CallChainOutcome) -> bool {
    outcome != CallChainOutcome::CallSkippedByConstantCondition
}

fn is_unpinned(reference: &RepositoryReference) -> bool {
    reference
        .git_ref
        .as_ref()
        .is_some_and(|git_ref| !is_full_commit_object_id(git_ref))
}

fn is_the_version_of_the_call(inner: &RepositoryReference, called: &RepositoryReference) -> bool {
    inner.host == called.host
        && inner.owner.eq_ignore_ascii_case(&called.owner)
        && inner.repository.eq_ignore_ascii_case(&called.repository)
        && inner.git_ref == called.git_ref
}

/// `$/` names the declaring repository at the revision that the caller chose.
fn runs_the_code_that_the_call_chose(
    reference: &UsesReferenceKind,
    called: &RepositoryReference,
) -> bool {
    match reference {
        UsesReferenceKind::Repository(inner) => {
            !is_unpinned(inner) || is_the_version_of_the_call(inner, called)
        }
        UsesReferenceKind::SelfRepository { .. } => true,
        UsesReferenceKind::UnresolvableRepository(_)
        | UsesReferenceKind::Workspace { .. }
        | UsesReferenceKind::ContainerImage { .. }
        | UsesReferenceKind::Unknown(_) => false,
    }
}
