use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_project_model::ReferenceUnavailability;
use actionlint_project_model::UnavailableReference;
use actionlint_project_model::UsesSiteId;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::UsesReference;
use actionlint_rule_analysis::subjects::UsesReferenceSite;
use actionlint_rule_analysis::subjects::UsesReferenceView;

pub struct UnreadableLocalFile;

pub const LOCAL_ACTION_UNREADABLE: RuleCode =
    RuleCode::new("local-action-unreadable", Severity::Warning);

pub const LOCAL_WORKFLOW_UNREADABLE: RuleCode =
    RuleCode::new("local-workflow-unreadable", Severity::Warning);

impl Rule for UnreadableLocalFile {
    type Subject = UsesReference;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "unreadable-local-file",
        "Report local actions and reusable workflows whose files the check cannot read",
        &[&LOCAL_ACTION_UNREADABLE, &LOCAL_WORKFLOW_UNREADABLE],
    );

    fn check<'project>(
        &self,
        subject: &UsesReferenceView<'project>,
        context: &RuleContext<'project, UsesReference>,
        report: &mut Reporter,
    ) {
        let document = context.scope().document.id();
        let (code, kind, site) = match subject.site {
            UsesReferenceSite::Step { .. } => (
                &LOCAL_ACTION_UNREADABLE,
                "local action",
                UsesSiteId::step(document, subject.specification),
            ),
            UsesReferenceSite::ReusableWorkflowCall { .. } => (
                &LOCAL_WORKFLOW_UNREADABLE,
                "local reusable workflow",
                UsesSiteId::job(document, subject.specification),
            ),
        };
        let Some(UnavailableReference {
            reason: ReferenceUnavailability::LocalFileUnreadable { detail },
            ..
        }) = context.project().unavailable_reference(site)
        else {
            return;
        };
        let text = &subject.specification.text;
        report.report(
            code,
            text.span,
            DiagnosticWording::stating(format!(
                "the check could not read {kind} \"{}\": {detail}",
                text.value
            )),
        );
    }
}
