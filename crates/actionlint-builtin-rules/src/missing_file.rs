use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_project_model::RepositoryPathPresence;
use actionlint_project_model::UnknownRepositoryPathPresence;
use actionlint_project_model::action_execution_files;
use actionlint_project_model::repository_path_in_action_directory;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::ActionManifestFile;
use actionlint_workflow_documents::model::ActionManifest;

pub struct MissingFile;

pub const EXECUTION_FILE_MISSING: RuleCode =
    RuleCode::new("execution-file-missing", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const EXECUTION_FILE_IS_UNBUILT_OUTPUT: RuleCode =
    RuleCode::new("execution-file-is-unbuilt-output", Severity::Information);

impl Rule for MissingFile {
    type Subject = ActionManifestFile;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "missing-file",
        "Report files that runs.main, runs.pre, runs.post or a local runs.image names and the repository lacks",
        &[&EXECUTION_FILE_MISSING, &EXECUTION_FILE_IS_UNBUILT_OUTPUT],
    );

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
                        "runs.{key} is \"{}\", but \"{path}\" doesn't exist",
                        file.path
                    )),
                ),
                RepositoryPathPresence::AbsentAndMatchedByGitIgnoreFile => report.report(
                    &EXECUTION_FILE_IS_UNBUILT_OUTPUT,
                    file.span,
                    DiagnosticWording::stating(format!(
                        "runs.{key} is \"{}\", but \"{path}\" is missing, and .gitignore keeps it out of the repository",
                        file.path
                    ))
                    .with_help("commit it, or build it in a step before the action runs"),
                ),
                RepositoryPathPresence::Present => {}
                RepositoryPathPresence::Unknown(unknown) => {
                    let named = format!("runs.{key} \"{}\"", file.path);
                    report.report_unevaluated_place(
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
