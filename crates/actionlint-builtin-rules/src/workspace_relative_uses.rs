use crate::source_text_edits::{editable_source_text, report_with_fix_when_available};
use actionlint_diagnostic::{DiagnosticWording, FixApplicability, Severity};
use actionlint_project_model::{
    ReferenceUnavailability, StepCheckout, StepPosition, UnavailableReference, WorkspaceCheckout,
    checks_out_project_repository_unmodified, step_checkout, steps_in_sequence,
};
use actionlint_rule_api::{
    ProposedEdit, ProposedFix, Reporter, Resolution, Rule, RuleCode, RuleContext, RuleMetadata,
    UsesStep, UsesStepView,
};
use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_model::{
    StaticCondition, Step, StepExecution, Templated, UsesActionStep, UsesReference,
    UsesSpecification, static_condition,
};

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
///
/// A finding on a workflow step is information, and a finding on a composite step a warning.
pub const WORKSPACE_PATH_WITHOUT_A_KNOWN_CHECKOUT: RuleCode =
    RuleCode::new("workspace-path-without-a-known-checkout", Severity::Warning);

impl Rule for WorkspaceRelativeUses {
    type Subject = UsesStep;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "workspace-relative-uses",
        "Report local action references that read the workspace instead of the repository",
        &[&WORKSPACE_PATH_WITHOUT_A_KNOWN_CHECKOUT],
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
        let directory = path
            .split('/')
            .filter(|segment| !segment.is_empty() && *segment != ".")
            .collect::<Vec<_>>()
            .join("/");
        if context.project().local_action_source(&directory).is_some() {
            return;
        }
        let self_repository_reference = format!("$/{path}");
        let written = &uses.text.value;
        if context.scope().document.action_manifest().is_some() {
            report_with_fix_when_available(
                report,
                &WORKSPACE_PATH_WITHOUT_A_KNOWN_CHECKOUT,
                uses.text.span,
                DiagnosticWording::stating(format!(
                    "\"{written}\" reads the workspace of the calling job, which holds what the caller checked out"
                ))
                .with_help(format!(
                    "write \"{self_repository_reference}\" to run the action from the repository of this action at the same revision"
                )),
                self_repository_fix(context, uses, FixApplicability::NeedsReview),
            );
            return;
        }
        let preceding = context.preceding();
        let earlier = match preceding.position {
            StepPosition::Sequential { earlier } => earlier,
            StepPosition::InsideParallelGroup { earlier_than_group } => earlier_than_group,
        };
        let earlier_steps = steps_in_sequence(earlier);
        let completes_before_this_step =
            |position: usize, step: &Step, uses_step: &UsesActionStep| {
                let runs_and_completes = matches!(
                    static_condition(uses_step.condition.as_ref()),
                    StaticCondition::Absent | StaticCondition::ConstantTrue
                ) && step
                    .continue_on_error
                    .as_ref()
                    .is_none_or(|continue_on_error| continue_on_error.literal() == Some(&false));
                let waited = match &uses_step.background {
                    Some(background) if background.value => {
                        waited_for(step, &earlier_steps[position + 1..])
                    }
                    Some(_) | None => true,
                };
                runs_and_completes && waited
            };
        let an_earlier_step_checks_out_the_repository =
            earlier_steps
                .iter()
                .enumerate()
                .any(|(position, step)| match &step.execution {
                    StepExecution::UsesAction(uses_step) => {
                        completes_before_this_step(position, step, uses_step)
                            && checks_out_project_repository_unmodified(uses_step)
                    }
                    StepExecution::RunScript(_)
                    | StepExecution::WaitForBackgroundSteps(_)
                    | StepExecution::WaitForAllBackgroundSteps(_)
                    | StepExecution::CancelBackgroundStep(_)
                    | StepExecution::Ambiguous(_)
                    | StepExecution::Undetermined => false,
                });
        if preceding.workspace == WorkspaceCheckout::NothingCheckedOut
            || an_earlier_step_checks_out_the_repository
        {
            return;
        }
        let checkout_directory = earlier_steps
            .iter()
            .enumerate()
            .rev()
            .find_map(|(position, step)| match &step.execution {
                StepExecution::UsesAction(uses_step) => match step_checkout(uses_step) {
                    StepCheckout::NoCheckoutAction => None,
                    StepCheckout::ProjectRepository { path }
                        if completes_before_this_step(position, step, uses_step) =>
                    {
                        Some(checkout_directory_in_the_workspace(&path))
                    }
                    StepCheckout::ProjectRepository { .. } | StepCheckout::OtherOrUndetermined => {
                        Some(None)
                    }
                },
                StepExecution::RunScript(_)
                | StepExecution::WaitForBackgroundSteps(_)
                | StepExecution::WaitForAllBackgroundSteps(_)
                | StepExecution::CancelBackgroundStep(_)
                | StepExecution::Ambiguous(_)
                | StepExecution::Undetermined => None,
            })
            .flatten();
        let path_in_the_repository = checkout_directory.as_deref().and_then(|checkout| {
            written
                .strip_prefix("./")?
                .strip_prefix(checkout)?
                .strip_prefix('/')
                .filter(|rest| !rest.is_empty())
                .map(|rest| (checkout, rest))
        });
        let (help, fix) = match path_in_the_repository {
            Some((checkout, rest)) => (
                format!(
                    "write \"$/{rest}\" to run the action from this repository at the revision of the run"
                ),
                checkout_directory_fix(context, uses, checkout, rest),
            ),
            None if repository_holds_no_action_there(context) => (
                "write \"$/\" and the directory of the action in this repository".to_owned(),
                None,
            ),
            None => (
                format!(
                    "write \"{self_repository_reference}\" to run the action from this repository at the revision of the run"
                ),
                self_repository_fix(context, uses, FixApplicability::NeedsReview),
            ),
        };
        report.report_with_severity(
            &WORKSPACE_PATH_WITHOUT_A_KNOWN_CHECKOUT,
            uses.text.span,
            Severity::Information,
            DiagnosticWording::stating(format!(
                "\"{written}\" reads the runner workspace, and no earlier step is known to check out this repository there"
            ))
            .with_help(help),
            fix,
        );
    }
}

/// The directory below the workspace root that a constant checkout `path` names.
fn checkout_directory_in_the_workspace(path: &str) -> Option<String> {
    if path.starts_with('/') || path.contains(['\\', '$', '~', ':']) {
        return None;
    }
    let segments: Vec<&str> = path
        .split('/')
        .filter(|segment| !segment.is_empty() && *segment != ".")
        .collect();
    if segments.is_empty() || segments.contains(&"..") {
        return None;
    }
    Some(segments.join("/"))
}

/// A fix that turns `./<checkout directory>` of a verbatim `./<checkout directory>/<path>`
/// into `$`.
fn checkout_directory_fix(
    context: &RuleContext<'_, UsesStep>,
    uses: &UsesSpecification,
    checkout: &str,
    rest: &str,
) -> Option<ProposedFix> {
    let span = uses.verbatim_text_span?;
    let written = editable_source_text(context, span)?;
    if written != uses.text.value {
        return None;
    }
    let end = span.start().to_u32() + u32::try_from(2 + checkout.len()).ok()?;
    let directory = Span::new(span.start(), ByteOffset::new(end))?;
    Some(ProposedFix {
        title: format!("Write \"$/{rest}\""),
        applicability: FixApplicability::NeedsReview,
        edits: vec![ProposedEdit {
            span: directory,
            replacement: "$".to_owned(),
        }],
    })
}

/// `wait-all` waits for every earlier background step, and `wait` for the ones it names.
fn waited_for(background_step: &Step, later_steps: &[&Step]) -> bool {
    later_steps.iter().any(|later| match &later.execution {
        StepExecution::WaitForAllBackgroundSteps(_) => true,
        StepExecution::WaitForBackgroundSteps(wait) => {
            let Some(Templated::Literal(step_ids)) = &wait.step_ids else {
                return false;
            };
            background_step
                .id
                .as_ref()
                .is_some_and(|id| step_ids.value.iter().any(|waited| waited.value == id.value))
        }
        StepExecution::RunScript(_)
        | StepExecution::UsesAction(_)
        | StepExecution::CancelBackgroundStep(_)
        | StepExecution::Ambiguous(_)
        | StepExecution::Undetermined => false,
    })
}

pub(crate) fn repository_holds_no_action_there(context: &RuleContext<'_, UsesStep>) -> bool {
    matches!(
        context.callee(),
        Resolution::Unavailable(UnavailableReference {
            reason: ReferenceUnavailability::NothingFoundAtReference,
            ..
        })
    )
}

/// A fix that turns the `.` of a verbatim `./path` into `$`.
pub(crate) fn self_repository_fix(
    context: &RuleContext<'_, UsesStep>,
    uses: &UsesSpecification,
    applicability: FixApplicability,
) -> Option<ProposedFix> {
    if repository_holds_no_action_there(context) {
        return None;
    }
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
