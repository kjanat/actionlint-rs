use crate::interface::ProposedFix;
use crate::interface::Reporter;
use crate::interface::Resolution;
use crate::interface::Rule;
use crate::interface::RuleCode;
use crate::interface::RuleContext;
use crate::interface::RuleMetadata;
use crate::rules::edits::report_with_fix_when_available;
use crate::rules::edits::verbatim_scalar_replacement;
use crate::subjects::UsesStep;
use crate::subjects::UsesStepView;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::GithubRejection;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::single_close_spelling;
use actionlint_semantic::ReferenceUnavailability;
use actionlint_workflow::model::ActionHost;
use actionlint_workflow::model::RepositoryReference;
use actionlint_workflow::model::Spanned;
use actionlint_workflow::model::UsesReference;

pub struct MissingRepositoryAction;

/// The runner looks for an action manifest or Dockerfile in the requested directory.
///
/// - [`ActionManager.cs`, lines 1436 to 1544][action-files]
///
/// [action-files]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionManager.cs#L1436-L1544
pub const REPOSITORY_ACTION_NOT_FOUND: RuleCode =
    RuleCode::new("repository-action-not-found", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

impl Rule for MissingRepositoryAction {
    type Subject = UsesStep;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "missing-repository-action",
        "Report repository actions that GitHub could not find at the requested ref",
        &[&REPOSITORY_ACTION_NOT_FOUND],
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
        if context
            .project()
            .cached_answers_after_refetch_failure()
            .any(|answer| answer.site == unavailable.site)
        {
            return;
        }
        let uses = &subject.uses.text;
        let replacement = official_action_spelling(repository);
        let message = match (&unavailable.reason, &replacement) {
            (ReferenceUnavailability::NothingFoundAtReference, _) => {
                format!("GitHub could not find an action at \"{}\"", uses.value)
            }
            (ReferenceUnavailability::RepositoryMissingOrInaccessible, Some(name)) => {
                format!(
                    "Check the spelling of \"{}\". Did you mean \"{name}\"?",
                    uses.value
                )
            }
            _ => return,
        };
        report_with_fix_when_available(
            report,
            &REPOSITORY_ACTION_NOT_FOUND,
            uses.span,
            message,
            replacement.and_then(|name| official_action_fix(context, uses, &name)),
        );
    }
}

// Refresh with `pnpm run record:official-actions`. Only lookup results establish absence.
const OFFICIAL_ACTIONS: &str = include_str!("official_actions.txt");

fn official_action_spelling(repository: &RepositoryReference) -> Option<String> {
    if repository.host != ActionHost::DefaultHost
        || !repository.owner.eq_ignore_ascii_case("actions")
    {
        return None;
    }
    let git_ref = repository.git_ref.as_deref()?;
    let mut path = repository.repository.to_ascii_lowercase();
    if let Some(subpath) = &repository.subpath {
        path.push('/');
        path.push_str(subpath);
    }
    let close = single_close_spelling(&path, OFFICIAL_ACTIONS.lines())?;
    Some(format!(
        "{}/{}@{git_ref}",
        repository.owner, close.candidate
    ))
}

fn official_action_fix(
    context: &RuleContext<'_, UsesStep>,
    uses: &Spanned<String>,
    replacement: &str,
) -> Option<ProposedFix> {
    let edit = verbatim_scalar_replacement(context, uses.text_span?, &uses.value, replacement)?;
    Some(ProposedFix {
        title: format!("Write \"{replacement}\""),
        applicability: FixApplicability::NeedsReview,
        edits: vec![edit],
    })
}
