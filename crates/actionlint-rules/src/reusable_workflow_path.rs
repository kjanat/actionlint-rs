use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::ReusableWorkflowCall;
use actionlint_rule_analysis::subjects::ReusableWorkflowCallView;
use actionlint_workflow_documents::model::UsesReference;

pub struct ReusableWorkflowPath;

pub const REUSABLE_WORKFLOW_NOT_A_YAML_FILE: RuleCode =
    RuleCode::new("reusable-workflow-not-a-yaml-file", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const REUSABLE_WORKFLOW_OUTSIDE_WORKFLOWS_DIRECTORY: RuleCode = RuleCode::new(
    "reusable-workflow-outside-workflows-directory",
    Severity::Error,
)
.rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const JOB_USES_NAMES_NO_WORKFLOW: RuleCode =
    RuleCode::new("job-uses-names-no-workflow", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

const WORKFLOW_CALL_FORMS: &str = "write owner/repo/.github/workflows/FILE.yml@REF, or \
                                   ./.github/workflows/FILE.yml for a workflow of this repository";

const WORKFLOWS_DIRECTORY: &str = ".github/workflows";

const WORKFLOWS_SUBDIRECTORY_PREFIX: &str = ".github/workflows/";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReferenceForm {
    Local,
    OtherRepository,
}

impl Rule for ReusableWorkflowPath {
    type Subject = ReusableWorkflowCall;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "reusable-workflow-path",
        "Require a job's uses to name a .yml or .yaml file directly in \
                      .github/workflows",
        &[
            &REUSABLE_WORKFLOW_NOT_A_YAML_FILE,
            &REUSABLE_WORKFLOW_OUTSIDE_WORKFLOWS_DIRECTORY,
            &JOB_USES_NAMES_NO_WORKFLOW,
        ],
    );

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
            UsesReference::ContainerImage { .. } => {
                report_job_uses_without_workflow(subject, "names a container image", report);
                return;
            }
            UsesReference::UnresolvableRepository(_)
            | UsesReference::Workspace { .. }
            | UsesReference::Unknown(_) => return,
        };
        let uses = &subject.uses.text;
        let (directory, file) = path.rsplit_once('/').unwrap_or(("", path));
        // GitHub runs a call of `$/.github/workflows/<file>` and rejects a local call of a workflow
        // outside `.github/workflows` or in a directory below it, with `./` or `$/`.
        if !(file.ends_with(".yml") || file.ends_with(".yaml")) {
            report.report(
                &REUSABLE_WORKFLOW_NOT_A_YAML_FILE,
                uses.span,
                format!("\"{}\" isn't a workflow file", uses.value),
            );
            return;
        }
        if directory == WORKFLOWS_DIRECTORY {
            return;
        }
        let message = if directory.starts_with(WORKFLOWS_SUBDIRECTORY_PREFIX) {
            DiagnosticWording::stating(format!(
                "\"{}\" must be directly in {WORKFLOWS_DIRECTORY}",
                uses.value
            ))
        } else {
            match form {
                ReferenceForm::Local => DiagnosticWording::stating(format!(
                    "\"{}\" must be directly in {WORKFLOWS_DIRECTORY}",
                    uses.value
                )),
                ReferenceForm::OtherRepository => DiagnosticWording::stating(format!(
                    "\"{}\" must be directly in {WORKFLOWS_DIRECTORY}",
                    uses.value
                )),
            }
        };
        report.report(
            &REUSABLE_WORKFLOW_OUTSIDE_WORKFLOWS_DIRECTORY,
            uses.span,
            message,
        );
    }
}

fn report_job_uses_without_workflow(
    subject: &ReusableWorkflowCallView<'_>,
    what_it_names: &str,
    report: &mut Reporter,
) {
    let uses = &subject.uses.text;
    report.report(
        &JOB_USES_NAMES_NO_WORKFLOW,
        uses.span,
        DiagnosticWording::stating(format!(
            "\"{}\" {what_it_names}, a job can only call a workflow file",
            uses.value
        ))
        .with_help(WORKFLOW_CALL_FORMS),
    );
}
