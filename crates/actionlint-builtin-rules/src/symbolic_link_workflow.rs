use crate::github_probe_runs;
use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_project_model::{DocumentRole, ProjectDocument, RepositoryFileMode};
use actionlint_rule_api::{
    DocumentFile, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
    RunEffectEvidence,
};
use actionlint_source_text::{ByteOffset, Span};

pub struct SymbolicLinkWorkflow;

pub const WORKFLOW_FILE_IS_SYMBOLIC_LINK: RuleCode = RuleCode {
    name: "workflow-file-is-symbolic-link",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::SYMBOLIC_LINK_IN_THE_WORKFLOWS_DIRECTORY_PROBE],
        },
    ),
};

impl Rule for SymbolicLinkWorkflow {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "symbolic-link-workflow",
        description: "Report workflow files in .github/workflows that are symbolic links, which GitHub rejects at load",
        codes: &[&WORKFLOW_FILE_IS_SYMBOLIC_LINK],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        if subject.role() != DocumentRole::WorkflowInWorkflowsDirectory {
            return;
        }
        let project = context.project();
        let Some(repository_path) = project.document_repository_path(subject.id()) else {
            return;
        };
        if project.repository_file_mode(repository_path) != Some(RepositoryFileMode::SymbolicLink) {
            return;
        }
        report.report(
            &WORKFLOW_FILE_IS_SYMBOLIC_LINK,
            Span::empty_at(ByteOffset::ZERO),
            DiagnosticWording::stating(format!(
                "\"{repository_path}\" is a symbolic link, and GitHub loads no workflow through a link"
            ))
            .with_help("replace the link with the file it points to"),
        );
    }
}
