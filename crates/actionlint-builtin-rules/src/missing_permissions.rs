use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_analysis::rule_interface::{
    Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_rule_analysis::subjects::WorkflowFile;
use actionlint_workflow_documents::model::{TriggerEvent, TriggerEventName, Workflow};

pub struct MissingPermissions {
    pub requirement: PermissionRequirement,
}

/// The locations follow the `require-at` option of the Go implementation.
///
/// - [`missing_permissions.go`, lines 13 to 22][locations]
///
/// [locations]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/missing_permissions.go#L13-L22
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PermissionRequirement {
    #[default]
    WorkflowOrEveryJob,
    Workflow,
    EveryJob,
    WorkflowAndEveryJob,
}

impl PermissionRequirement {
    pub fn requiring(workflow: bool, every_job: bool) -> Option<Self> {
        match (workflow, every_job) {
            (true, true) => Some(Self::WorkflowAndEveryJob),
            (true, false) => Some(Self::Workflow),
            (false, true) => Some(Self::EveryJob),
            (false, false) => None,
        }
    }

    fn requires_the_workflow(self) -> bool {
        match self {
            Self::Workflow | Self::WorkflowAndEveryJob => true,
            Self::WorkflowOrEveryJob | Self::EveryJob => false,
        }
    }
}

pub const JOB_WITHOUT_PERMISSIONS: RuleCode =
    RuleCode::new("job-without-permissions", Severity::Error);

pub const WORKFLOW_WITHOUT_PERMISSIONS: RuleCode =
    RuleCode::new("workflow-without-permissions", Severity::Error);

impl Rule for MissingPermissions {
    type Subject = WorkflowFile;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "missing-permissions",
        "Report jobs whose token permissions neither the job nor the workflow declares",
        &[&JOB_WITHOUT_PERMISSIONS, &WORKFLOW_WITHOUT_PERMISSIONS],
    );

    /// Without a declaration the token gets the repository's default permissions:
    /// <https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#permissions>
    fn check<'project>(
        &self,
        subject: &&'project Workflow,
        _context: &RuleContext<'project, WorkflowFile>,
        report: &mut Reporter,
    ) {
        let workflow = *subject;
        if self.requirement.requires_the_workflow() && workflow.permissions.is_none() {
            report.report(
                &WORKFLOW_WITHOUT_PERMISSIONS,
                workflow.span,
                DiagnosticWording::stating(
                    "the workflow declares no token permissions at its top level, which the configuration requires",
                )
                .with_help(
                    "add permissions at the top level of the workflow, or use permissions: {} to grant none",
                ),
            );
        }
        let (consequence, help) = match self.requirement {
            PermissionRequirement::Workflow => return,
            PermissionRequirement::WorkflowOrEveryJob => {
                if workflow.permissions.is_some() || !started_by_an_event(workflow) {
                    return;
                }
                (
                    "so the token gets the repository default",
                    "add permissions to this job or the workflow, or use permissions: {} to grant none",
                )
            }
            PermissionRequirement::EveryJob | PermissionRequirement::WorkflowAndEveryJob => (
                "which the configuration requires on every job",
                "add permissions to this job, or use permissions: {} to grant none",
            ),
        };
        for job in workflow
            .jobs
            .iter()
            .flat_map(|jobs| &jobs.jobs)
            .filter(|job| job.permissions.is_none())
        {
            report.report(
                &JOB_WITHOUT_PERMISSIONS,
                job.id.span,
                DiagnosticWording::stating(format!(
                    "job \"{}\" does not declare token permissions, {consequence}",
                    job.id.value
                ))
                .with_help(help),
            );
        }
    }
}

fn started_by_an_event(workflow: &Workflow) -> bool {
    workflow
        .triggers
        .iter()
        .flat_map(|triggers| &triggers.triggers)
        .any(|trigger| trigger.event.value != TriggerEventName::Known(TriggerEvent::WorkflowCall))
}
