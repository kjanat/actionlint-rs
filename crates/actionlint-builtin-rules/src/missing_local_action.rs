use crate::pinned_sources;
use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_project_model::{ReferenceUnavailability, UnavailableReference};
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Resolution, Rule, RuleCode, RuleContext, RuleMetadata, UsesStep,
    UsesStepView,
};
use actionlint_semantic_facts::WorkspaceCheckout;
use actionlint_workflow_model::UsesReference;

pub struct MissingLocalAction;

pub const LOCAL_ACTION_NOT_FOUND: RuleCode = RuleCode {
    name: "local-action-not-found",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        pinned_sources::actions_runner_line("src/Runner.Worker/ActionManager.cs", 912),
    ),
};

pub const LOCAL_ACTION_BEFORE_CHECKOUT: RuleCode = RuleCode {
    name: "local-action-before-checkout",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        pinned_sources::actions_runner_line("src/Runner.Worker/ActionManager.cs", 912),
    ),
};

impl Rule for MissingLocalAction {
    type Subject = UsesStep;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "missing-local-action",
        description: "Report local action references that name no action",
        codes: &[&LOCAL_ACTION_NOT_FOUND, &LOCAL_ACTION_BEFORE_CHECKOUT],
    };

    /// The runner fails with "Can't find 'action.yml', 'action.yaml' or 'Dockerfile'".
    ///
    /// - [`ActionManager.cs`, line 912][action-manager]
    ///
    /// [action-manager]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionManager.cs#L912
    fn check<'project>(
        &self,
        subject: &UsesStepView<'project>,
        context: &RuleContext<'project, UsesStep>,
        report: &mut Reporter,
    ) {
        let uses = &subject.uses.text;
        let nothing_found = matches!(
            context.callee(),
            Resolution::Unavailable(UnavailableReference {
                reason: ReferenceUnavailability::NothingFoundAtReference,
                ..
            })
        );
        match (&subject.uses.reference, context.preceding().workspace) {
            (UsesReference::Workspace { .. }, WorkspaceCheckout::NothingCheckedOut) => {
                report.report(
                    &LOCAL_ACTION_BEFORE_CHECKOUT,
                    uses.span,
                    DiagnosticWording::stating(format!(
                        "\"{}\" runs from the runner workspace, and no earlier step checks out a repository, so the runner finds no action there",
                        uses.value
                    ))
                    .with_help("check out the repository first"),
                );
            }
            (
                UsesReference::Workspace { path } | UsesReference::SelfRepository { path },
                _,
            ) if nothing_found
                && let Some(source) = mapped_source(context, path) =>
            {
                report.report(
                    &LOCAL_ACTION_NOT_FOUND,
                    uses.span,
                    DiagnosticWording::stating(format!(
                        "local-actions maps \"{}\" to directory \"{source}\", which has no action.yml, action.yaml or Dockerfile in this repository",
                        uses.value
                    ))
                    .with_help("map it to the checked-in directory that holds the action.yml"),
                );
            }
            (
                UsesReference::Workspace { path },
                WorkspaceCheckout::UnmodifiedCheckoutOfProjectRepository,
            ) if nothing_found => report.report(
                &LOCAL_ACTION_NOT_FOUND,
                uses.span,
                format!(
                    "\"{}\" names {}, which has no action.yml, action.yaml or Dockerfile in this repository, and the step runs on a checkout of this repository",
                    uses.value,
                    directory_description(path)
                ),
            ),
            (UsesReference::SelfRepository { path }, _) if nothing_found => report.report(
                &LOCAL_ACTION_NOT_FOUND,
                uses.span,
                format!(
                    "\"{}\" names {}, which has no action.yml, action.yaml or Dockerfile in this repository",
                    uses.value,
                    directory_description(path)
                ),
            ),
            _ => {}
        }
    }
}

fn mapped_source<'project>(
    context: &RuleContext<'project, UsesStep>,
    path: &str,
) -> Option<&'project str> {
    let directory = path
        .split('/')
        .filter(|segment| !segment.is_empty() && *segment != ".")
        .collect::<Vec<_>>()
        .join("/");
    context.project().local_action_source(&directory)
}

fn directory_description(path: &str) -> String {
    if path
        .split('/')
        .all(|segment| segment.is_empty() || segment == ".")
    {
        "the repository root".to_owned()
    } else {
        format!("directory \"{path}\"")
    }
}
