use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    GithubRunEffect, Reporter, ReusableWorkflowCall, ReusableWorkflowCallView, Rule, RuleCode,
    RuleContext, RuleMetadata,
};
use actionlint_workflow_model::UsesReference;

pub struct ReusableWorkflowPath;

pub const REUSABLE_WORKFLOW_NOT_A_YAML_FILE: RuleCode = RuleCode {
    name: "reusable-workflow-not-a-yaml-file",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup,
};

pub const REUSABLE_WORKFLOW_OUTSIDE_WORKFLOWS_DIRECTORY: RuleCode = RuleCode {
    name: "reusable-workflow-outside-workflows-directory",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup,
};

const WORKFLOWS_DIRECTORY: &str = ".github/workflows";

const WORKFLOWS_SUBDIRECTORY_PREFIX: &str = ".github/workflows/";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReferenceForm {
    Local,
    OtherRepository,
}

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
        let (path, form) = match &subject.uses.reference {
            UsesReference::Repository(reference) => match &reference.subpath {
                Some(subpath) => (subpath.as_str(), ReferenceForm::OtherRepository),
                None => ("", ReferenceForm::OtherRepository),
            },
            UsesReference::SelfRepository { path } => (path.as_str(), ReferenceForm::Local),
            UsesReference::UnresolvableRepository(_)
            | UsesReference::Workspace { .. }
            | UsesReference::ContainerImage { .. }
            | UsesReference::Builtin { .. }
            | UsesReference::Unknown(_) => return,
        };
        let uses = &subject.uses.text;
        let (directory, file) = path.rsplit_once('/').unwrap_or(("", path));
        // GitHub ran `$/.github/workflows/<file>` in run 48115337569, and rejected local references outside .github/workflows in runs 48115334632 and 48115331376 and below it in runs 48116197570 and 48116199801.
        if !(file.ends_with(".yml") || file.ends_with(".yaml")) {
            report.report(
                &REUSABLE_WORKFLOW_NOT_A_YAML_FILE,
                uses.span,
                format!(
                    "reusable workflow \"{}\" names no .yml or .yaml file, and a job can call only a workflow file",
                    uses.value
                ),
            );
            return;
        }
        if directory == WORKFLOWS_DIRECTORY {
            return;
        }
        let message = if directory.starts_with(WORKFLOWS_SUBDIRECTORY_PREFIX) {
            format!(
                "reusable workflow \"{}\" lies in a subdirectory of {WORKFLOWS_DIRECTORY}, and GitHub Actions calls a workflow only from directly in {WORKFLOWS_DIRECTORY}; move the file up to {WORKFLOWS_DIRECTORY}",
                uses.value
            )
        } else {
            match form {
                ReferenceForm::Local => format!(
                    "reusable workflow \"{}\" lies outside {WORKFLOWS_DIRECTORY}, and GitHub Actions calls a workflow only from directly in {WORKFLOWS_DIRECTORY}; GitHub reads any other path as a remote reference and rejects the file with \"invalid value workflow reference: no version specified\"",
                    uses.value
                ),
                ReferenceForm::OtherRepository => format!(
                    "reusable workflow \"{}\" lies outside {WORKFLOWS_DIRECTORY}, and GitHub Actions calls a workflow only from directly in {WORKFLOWS_DIRECTORY}",
                    uses.value
                ),
            }
        };
        report.report(
            &REUSABLE_WORKFLOW_OUTSIDE_WORKFLOWS_DIRECTORY,
            uses.span,
            message,
        );
    }
}
