use crate::interface::Reporter;
use crate::interface::Rule;
use crate::interface::RuleCode;
use crate::interface::RuleContext;
use crate::interface::RuleMetadata;
use crate::subjects::WorkflowFile;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::GithubRejection;
use actionlint_diagnostics::Severity;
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
