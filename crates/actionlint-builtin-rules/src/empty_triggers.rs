use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::WorkflowFile;
use actionlint_workflow_documents::model::Workflow;

pub struct EmptyTriggers;

/// GitHub run 49587809541 rejected `on: {}` at load: "No event triggers defined in `on`".
pub const WORKFLOW_WITHOUT_TRIGGERS: RuleCode =
    RuleCode::new("workflow-without-triggers", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

impl Rule for EmptyTriggers {
    type Subject = WorkflowFile;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "empty-triggers",
        "Report workflows whose on section names no event",
        &[&WORKFLOW_WITHOUT_TRIGGERS],
    );

    fn check<'project>(
        &self,
        subject: &&'project Workflow,
        _context: &RuleContext<'project, WorkflowFile>,
        report: &mut Reporter,
    ) {
        let Some(triggers) = &subject.triggers else {
            return;
        };
        if triggers.triggers.is_empty() {
            report.report(
                &WORKFLOW_WITHOUT_TRIGGERS,
                triggers.span,
                DiagnosticWording::stating(
                    "\"on\" names no event, so nothing starts this workflow",
                ),
            );
        }
    }
}
