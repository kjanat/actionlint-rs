use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    Reporter, ReusableWorkflowCall, ReusableWorkflowCallView, Rule, RuleCode, RuleContext,
    RuleMetadata,
};
use actionlint_workflow_model::UsesReference;

pub struct ReusableWorkflowPath;

pub const REUSABLE_WORKFLOW_NOT_A_YAML_FILE: RuleCode = RuleCode {
    name: "reusable-workflow-not-a-yaml-file",
    default_severity: Severity::Error,
};

pub const REUSABLE_WORKFLOW_OUTSIDE_WORKFLOWS_DIRECTORY: RuleCode = RuleCode {
    name: "reusable-workflow-outside-workflows-directory",
    default_severity: Severity::Error,
};

const WORKFLOWS_DIRECTORY: &str = ".github/workflows";

impl Rule for ReusableWorkflowPath {
    type Subject = ReusableWorkflowCall;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "reusable-workflow-path",
        description: "Require a job's uses to name a .yml or .yaml file directly in .github/workflows",
        codes: &[
            &REUSABLE_WORKFLOW_NOT_A_YAML_FILE,
            &REUSABLE_WORKFLOW_OUTSIDE_WORKFLOWS_DIRECTORY,
        ],
    };

    fn check<'project>(
        &self,
        subject: &ReusableWorkflowCallView<'project>,
        _context: &RuleContext<'project, ReusableWorkflowCall>,
        report: &mut Reporter,
    ) {
        let path = match &subject.uses.reference {
            UsesReference::Repository(reference) => match &reference.subpath {
                Some(subpath) => subpath.as_str(),
                None => "",
            },
            UsesReference::SelfRepository { path } => path.as_str(),
            UsesReference::UnresolvableRepository(_)
            | UsesReference::Workspace { .. }
            | UsesReference::ContainerImage { .. }
            | UsesReference::Builtin { .. }
            | UsesReference::Unknown(_) => return,
        };
        let uses = &subject.uses.text;
        let (directory, file) = path.rsplit_once('/').unwrap_or(("", path));
        // Reusable workflow files live directly in .github/workflows and end in .yml or .yaml: https://docs.github.com/en/actions/how-tos/reuse-automations/reuse-workflows#creating-a-reusable-workflow
        if !(file.ends_with(".yml") || file.ends_with(".yaml")) {
            report.report(
                &REUSABLE_WORKFLOW_NOT_A_YAML_FILE,
                uses.span,
                format!(
                    "reusable workflow \"{}\" names no .yml or .yaml file, and a job can call only a workflow file",
                    uses.value
                ),
            );
        } else if directory != WORKFLOWS_DIRECTORY {
            report.report(
                &REUSABLE_WORKFLOW_OUTSIDE_WORKFLOWS_DIRECTORY,
                uses.span,
                format!(
                    "reusable workflow \"{}\" is not directly in {WORKFLOWS_DIRECTORY}, the only directory GitHub Actions calls workflows from",
                    uses.value
                ),
            );
        }
    }
}
