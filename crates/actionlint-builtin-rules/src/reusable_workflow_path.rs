use crate::github_probe_runs;
use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    GithubRunEffect, Reporter, ReusableWorkflowCall, ReusableWorkflowCallView, Rule, RuleCode,
    RuleContext, RuleMetadata, RunEffectEvidence,
};
use actionlint_workflow_model::UsesReference;

pub struct ReusableWorkflowPath;

pub const REUSABLE_WORKFLOW_NOT_A_YAML_FILE: RuleCode = RuleCode {
    name: "reusable-workflow-not-a-yaml-file",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::REUSABLE_WORKFLOW_NOT_A_YAML_FILE_PROBE],
        },
    ),
};

pub const REUSABLE_WORKFLOW_OUTSIDE_WORKFLOWS_DIRECTORY: RuleCode = RuleCode {
    name: "reusable-workflow-outside-workflows-directory",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::JOB_USES_EXISTING_WORKFLOW_OUTSIDE_WORKFLOWS_DIRECTORY_PROBE,
                github_probe_runs::REUSABLE_WORKFLOW_OUTSIDE_WORKFLOWS_DIRECTORY_PROBE,
                github_probe_runs::DOT_OUTSIDE_PROBE,
                github_probe_runs::DOLLAR_OUTSIDE_PROBE,
                github_probe_runs::JOB_USES_DOLLAR_SLASH_WORKFLOW_OUTSIDE_WORKFLOWS_DIRECTORY_PROBE,
                github_probe_runs::DOT_NESTED_DIRECTORY_PROBE,
                github_probe_runs::DOLLAR_NESTED_DIRECTORY_PROBE,
            ],
        },
    ),
};

pub const JOB_USES_NAMES_NO_WORKFLOW: RuleCode = RuleCode {
    name: "job-uses-names-no-workflow",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::JOB_USES_CONTAINER_IMAGE_PROBE],
        },
    ),
};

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

    const METADATA: RuleMetadata = RuleMetadata {
        id: "reusable-workflow-path",
        description: "Require a job's uses to name a .yml or .yaml file directly in \
                      .github/workflows",
        codes: &[
            &REUSABLE_WORKFLOW_NOT_A_YAML_FILE,
            &REUSABLE_WORKFLOW_OUTSIDE_WORKFLOWS_DIRECTORY,
            &JOB_USES_NAMES_NO_WORKFLOW,
        ],
        code_families: &[],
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
        // outside `.github/workflows` or in a directory below it.
        //
        // - `$/` inside .github/workflows: the workflow ran ([probe file][dollar-inside],
        //   [run][dollar-inside-run])
        // - `./` outside .github/workflows: GitHub rejected the workflow file at load
        //   ([probe file][dot-outside], [run][dot-outside-run])
        // - `$/` outside .github/workflows: GitHub rejected the workflow file at load
        //   ([probe file][dollar-outside], [run][dollar-outside-run])
        // - `./` in a nested directory: GitHub rejected the workflow file at load
        //   ([probe file][dot-nested-directory], [run][dot-nested-directory-run])
        // - `$/` in a nested directory: GitHub rejected the workflow file at load
        //   ([probe file][dollar-nested-directory], [run][dollar-nested-directory-run])
        //
        // [dollar-inside]: https://github.com/kjanat/actionlint-rs/blob/6ff81671e1f889d7e93da58d7d537648ad072c59/.github/workflows/probe-dollar-inside.yml
        // [dollar-inside-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48115337569
        // [dot-outside]: https://github.com/kjanat/actionlint-rs/blob/6ff81671e1f889d7e93da58d7d537648ad072c59/.github/workflows/probe-dot-outside.yml
        // [dot-outside-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48115334632
        // [dollar-outside]: https://github.com/kjanat/actionlint-rs/blob/6ff81671e1f889d7e93da58d7d537648ad072c59/.github/workflows/probe-dollar-outside.yml
        // [dollar-outside-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48115331376
        // [dot-nested-directory]: https://github.com/kjanat/action-ref-lab/blob/ab3db0e6e2f4a309fc7164fcb56e2634ff39feed/.github/workflows/probe-dot-nested-directory.yml
        // [dot-nested-directory-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48116197570
        // [dollar-nested-directory]: https://github.com/kjanat/action-ref-lab/blob/ab3db0e6e2f4a309fc7164fcb56e2634ff39feed/.github/workflows/probe-dollar-nested-directory.yml
        // [dollar-nested-directory-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48116199801
        if !(file.ends_with(".yml") || file.ends_with(".yaml")) {
            report.report(
                &REUSABLE_WORKFLOW_NOT_A_YAML_FILE,
                uses.span,
                format!(
                    "reusable workflow \"{}\" names no .yml or .yaml file, and a job can call \
                     only a workflow file",
                    uses.value
                ),
            );
            return;
        }
        if directory == WORKFLOWS_DIRECTORY {
            return;
        }
        let message = if directory.starts_with(WORKFLOWS_SUBDIRECTORY_PREFIX) {
            DiagnosticWording::stating(format!(
                "reusable workflow \"{}\" lies in a subdirectory of {WORKFLOWS_DIRECTORY}, and \
                 GitHub Actions calls a workflow only from directly in {WORKFLOWS_DIRECTORY}",
                uses.value
            ))
            .with_help(format!("move the file up to {WORKFLOWS_DIRECTORY}"))
        } else {
            match form {
                ReferenceForm::Local => DiagnosticWording::stating(format!(
                    "reusable workflow \"{}\" lies outside {WORKFLOWS_DIRECTORY}, so GitHub reads it \
                     as a remote reference and rejects the file with \"invalid value workflow \
                     reference: no version specified\"",
                    uses.value
                ))
                .with_help(format!(
                    "move the workflow file directly into {WORKFLOWS_DIRECTORY}"
                )),
                ReferenceForm::OtherRepository => DiagnosticWording::stating(format!(
                    "reusable workflow \"{}\" lies outside {WORKFLOWS_DIRECTORY}, and GitHub \
                     Actions calls a workflow only from directly in {WORKFLOWS_DIRECTORY}",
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
            "job uses \"{}\" {what_it_names}, and a job calls only a reusable workflow file",
            uses.value
        ))
        .with_help(WORKFLOW_CALL_FORMS),
    );
}
