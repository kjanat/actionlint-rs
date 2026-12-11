use crate::source_text_edits::{editable_source_text, report_with_fix_when_available};
use actionlint_diagnostic::{DiagnosticWording, FixApplicability, Severity};
use actionlint_project_model::WorkspaceCheckout;
use actionlint_rule_api::{
    GithubRunEffect, ProposedEdit, ProposedFix, Reporter, Rule, RuleCode, RuleContext,
    RuleMetadata, UsesStep, UsesStepView,
};
use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_model::{UsesReference, UsesSpecification};

pub struct WorkspaceRelativeUses;

/// A composite step with `uses: ./path` reads the workspace of the calling job, and `uses: $/path`
/// reads the repository of the composite action at the same revision.
///
/// ```yaml
/// # a workflow step without a checkout runs uses: $/outer
/// runs:
///   using: composite
///   steps:
///     - uses: ./inner
/// ```
///
/// The step failed, and GitHub said "Can't find 'action.yml', 'action.yaml' or 'Dockerfile'
/// under". With `uses: $/inner`, the step ran the inner action.
///
/// - [`ActionManager.cs`, lines 855 to 866][composite-self-repository]
///
/// [composite-self-repository]: https://github.com/actions/runner/blob/4f3a1023d8715cf4e18d94a16429ba99901182ac/src/Runner.Worker/ActionManager.cs#L855-L866
pub const WORKSPACE_PATH_IN_ACTION_MANIFEST: RuleCode = RuleCode::new(
    "workspace-path-in-action-manifest",
    Severity::Warning,
    GithubRunEffect::NoEffectOnTheRun,
);

pub const WORKSPACE_PATH_WITHOUT_A_KNOWN_CHECKOUT: RuleCode = RuleCode::new(
    "workspace-path-without-a-known-checkout",
    Severity::Information,
    GithubRunEffect::NoEffectOnTheRun,
);

impl Rule for WorkspaceRelativeUses {
    type Subject = UsesStep;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "workspace-relative-uses",
        "Report local action references that read the workspace instead of the repository",
        &[
            &WORKSPACE_PATH_IN_ACTION_MANIFEST,
            &WORKSPACE_PATH_WITHOUT_A_KNOWN_CHECKOUT,
        ],
    );

    fn check<'project>(
        &self,
        subject: &UsesStepView<'project>,
        context: &RuleContext<'project, UsesStep>,
        report: &mut Reporter,
    ) {
        let uses = subject.uses;
        let UsesReference::Workspace { path } = &uses.reference else {
            return;
        };
        let self_repository_reference = format!("$/{path}");
        let written = &uses.text.value;
        if context.scope().document.action_manifest().is_some() {
            report_with_fix_when_available(
                report,
                &WORKSPACE_PATH_IN_ACTION_MANIFEST,
                uses.text.span,
                DiagnosticWording::stating(format!(
                    "\"{written}\" reads the workspace of the calling job, which holds what the caller checked out"
                ))
                .with_help(format!(
                    "write \"{self_repository_reference}\" to run the action from the repository of this action at the same revision"
                )),
                self_repository_fix(context, uses, FixApplicability::Safe),
            );
            return;
        }
        if context.preceding().workspace == WorkspaceCheckout::Undetermined {
            report_with_fix_when_available(
                report,
                &WORKSPACE_PATH_WITHOUT_A_KNOWN_CHECKOUT,
                uses.text.span,
                DiagnosticWording::stating(format!(
                    "\"{written}\" reads the runner workspace, and no earlier step is known to check out this repository there"
                ))
                .with_help(format!(
                    "write \"{self_repository_reference}\" to run the action from this repository at the revision of the run"
                )),
                self_repository_fix(context, uses, FixApplicability::NeedsReview),
            );
        }
    }
}

/// A fix that turns the `.` of a verbatim `./path` into `$`.
pub(crate) fn self_repository_fix(
    context: &RuleContext<'_, UsesStep>,
    uses: &UsesSpecification,
    applicability: FixApplicability,
) -> Option<ProposedFix> {
    let span = uses.verbatim_text_span?;
    let written = editable_source_text(context, span)?;
    let rest = written.strip_prefix("./")?;
    if written != uses.text.value {
        return None;
    }
    let dot = Span::new(span.start(), ByteOffset::new(span.start().to_u32() + 1))?;
    Some(ProposedFix {
        title: format!("Write \"$/{rest}\""),
        applicability,
        edits: vec![ProposedEdit {
            span: dot,
            replacement: "$".to_owned(),
        }],
    })
}
