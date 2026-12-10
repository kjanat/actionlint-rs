use crate::github_probe_runs;
use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_project_model::{
    RepositoryPathPresence, UnknownRepositoryPathPresence, action_execution_files,
    repository_path_in_action_directory,
};
use actionlint_rule_api::{
    ActionManifestFile, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
    RunEffectEvidence,
};
use actionlint_workflow_model::ActionManifest;

pub struct MissingFile;

pub const EXECUTION_FILE_MISSING: RuleCode = RuleCode {
    name: "execution-file-missing",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::EXECUTION_FILE_MISSING_PROBE],
        },
    ),
};

pub const EXECUTION_FILE_IS_UNBUILT_OUTPUT: RuleCode = RuleCode {
    name: "execution-file-is-unbuilt-output",
    default_severity: Severity::Information,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for MissingFile {
    type Subject = ActionManifestFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "missing-file",
        description: "Report files that runs.main, runs.pre, runs.post or a local runs.image names and the repository lacks",
        codes: &[&EXECUTION_FILE_MISSING, &EXECUTION_FILE_IS_UNBUILT_OUTPUT],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &&'project ActionManifest,
        context: &RuleContext<'project, ActionManifestFile>,
        report: &mut Reporter,
    ) {
        let project = context.project();
        let Some(manifest_path) = project.document_repository_path(context.scope().document.id())
        else {
            return;
        };
        for file in action_execution_files(subject) {
            let Some(path) = repository_path_in_action_directory(manifest_path, file.path) else {
                continue;
            };
            let key = file.key.key_name();
            match project.repository_path_presence(&path) {
                RepositoryPathPresence::Absent => report.report(
                    &EXECUTION_FILE_MISSING,
                    file.span,
                    DiagnosticWording::stating(format!(
                        "runs.{key} names \"{}\", and the repository has no file at \"{path}\"",
                        file.path
                    ))
                    .with_help("fix the path or add the file"),
                ),
                RepositoryPathPresence::AbsentAndMatchedByGitIgnoreFile => report.report(
                    &EXECUTION_FILE_IS_UNBUILT_OUTPUT,
                    file.span,
                    DiagnosticWording::stating(format!(
                        "runs.{key} names \"{}\", and \"{path}\" is absent and matched by a .gitignore file",
                        file.path
                    ))
                    .with_help(
                        "build it before a workflow runs the action from this checkout, and commit it to the refs that other repositories use",
                    ),
                ),
                RepositoryPathPresence::Present => {}
                RepositoryPathPresence::Unknown(unknown) => {
                    let named = format!("runs.{key} \"{}\"", file.path);
                    report.report_skipped_analysis(
                        file.span,
                        match unknown {
                            UnknownRepositoryPathPresence::NotInspected => format!(
                                "cannot check {named}, whose presence the check did not inspect"
                            ),
                            UnknownRepositoryPathPresence::OutsideSuppliedFiles => {
                                format!("cannot check {named}, a file outside the supplied files")
                            }
                            UnknownRepositoryPathPresence::EntryUnreadable { detail } => format!(
                                "cannot check {named}, whose file entry could not be read: {detail}"
                            ),
                            UnknownRepositoryPathPresence::GitIgnoreCheckFailed { detail } => format!(
                                "cannot check {named}, an absent file whose .gitignore match failed: {detail}"
                            ),
                        },
                    );
                }
            }
        }
    }
}
