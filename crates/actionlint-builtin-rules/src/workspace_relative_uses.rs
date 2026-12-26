use crate::source_text_edits::editable_source_text;
use crate::source_text_edits::help_without_a_fix;
use crate::source_text_edits::report_with_fix_when_available;
use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::Severity;
use actionlint_project_model::CheckoutBeforeStep;
use actionlint_project_model::ReferenceUnavailability;
use actionlint_project_model::UnavailableReference;
use actionlint_project_model::WorkspaceCheckout;
use actionlint_project_model::checkout_before_step;
use actionlint_rule_analysis::rule_interface::ProposedEdit;
use actionlint_rule_analysis::rule_interface::ProposedFix;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Resolution;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_interface::ScopeOwner;
use actionlint_rule_analysis::subjects::UsesStep;
use actionlint_rule_analysis::subjects::UsesStepView;
use actionlint_source_text::ByteOffset;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::UsesReference;
use actionlint_workflow_documents::model::UsesSpecification;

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
            let fix = self_repository_fix(context, uses, FixApplicability::NeedsReview);
            report_with_fix_when_available(
                report,
                &WORKSPACE_PATH_WITHOUT_A_KNOWN_CHECKOUT,
                uses.text.span,
                help_without_a_fix(
                    DiagnosticWording::stating(format!(
                        "\"{written}\" looks in the repository of whoever calls this action"
                    )),
                    format!("\"{self_repository_reference}\" stays in this repository"),
                    fix.as_ref(),
                ),
                fix,
            );
            return;
        }
        let preceding = context.preceding();
        let scope = context.scope();
        let checkout_before = if let ScopeOwner::Steps(owner) = scope.owner {
            checkout_before_step(scope.document, owner, preceding.position, &directory)
        } else {
            CheckoutBeforeStep::Undetermined
        };
        let a_checkout_of_this_repository_holds_the_path = matches!(
            checkout_before,
            CheckoutBeforeStep::ProjectRepository { .. }
        );
        if preceding.workspace == WorkspaceCheckout::NothingCheckedOut
            || a_checkout_of_this_repository_holds_the_path
        {
            return;
        }
        let statement = DiagnosticWording::stating(format!(
            "\"{written}\" needs a checkout, no earlier step is known to do one"
        ));
        let (wording, fix) = match checkout_before {
            CheckoutBeforeStep::NoCheckoutStep if repository_holds_no_action_there(context) => (
                statement.with_help(
                    "\"$/\" and the action's directory in this repository needs no checkout",
                ),
                None,
            ),
            CheckoutBeforeStep::NoCheckoutStep => {
                let fix = self_repository_fix(context, uses, FixApplicability::NeedsReview);
                let help = format!("\"{self_repository_reference}\" needs no checkout");
                (help_without_a_fix(statement, help, fix.as_ref()), fix)
            }
            CheckoutBeforeStep::ProjectRepository { .. } | CheckoutBeforeStep::Undetermined => {
                (statement, None)
            }
        };
        report.report_with_severity(
            &WORKSPACE_PATH_WITHOUT_A_KNOWN_CHECKOUT,
            uses.text.span,
            Severity::Information,
            wording,
            fix,
        );
    }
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
