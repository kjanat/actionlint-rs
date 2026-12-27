use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::ProjectDocument;
use actionlint_project_model::RepositoryFileMode;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::DocumentFile;
use actionlint_source_text::ByteOffset;
use actionlint_source_text::Span;

pub struct SymbolicLinkWorkflow;

pub const WORKFLOW_FILE_IS_SYMBOLIC_LINK: RuleCode =
    RuleCode::new("workflow-file-is-symbolic-link", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

impl Rule for SymbolicLinkWorkflow {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "symbolic-link-workflow",
        "Report workflow files in .github/workflows that are symbolic links, which GitHub rejects at load",
        &[&WORKFLOW_FILE_IS_SYMBOLIC_LINK],
    );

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
                "\"{repository_path}\" is a symbolic link, so GitHub never starts it"
            ))
            .with_help("replace the link with the file it points to"),
        );
    }
}
