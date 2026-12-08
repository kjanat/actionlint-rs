use actionlint_diagnostic::{FixApplicability, Severity};
use actionlint_rule_api::{
    ProposedEdit, ProposedFix, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, UsesReference,
    UsesReferenceView,
};
use actionlint_workflow_model::{
    ActionHost, HostScheme, RepositoryReference, UsesReference as UsesReferenceDeclaration,
};

pub struct VendorLockIn;

pub const REPOSITORY_URL_IN_USES: RuleCode = RuleCode {
    name: "repository-url-in-uses",
    default_severity: Severity::Error,
};

impl Rule for VendorLockIn {
    type Subject = UsesReference;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "vendor-lock-in",
        description: "Report uses references that name a repository by URL",
        codes: &[&REPOSITORY_URL_IN_USES],
    };

    // The runner reads `{owner}/{repo}[/path]@ref` without a host at upstream/actions-runner src/Sdk/DTPipelines/Pipelines/ObjectTemplating/PipelineTemplateConverter.cs:629, so a URL names a repository that does not exist.
    fn check<'project>(
        &self,
        subject: &UsesReferenceView<'project>,
        _context: &RuleContext<'project, UsesReference>,
        report: &mut Reporter,
    ) {
        let UsesReferenceDeclaration::Repository(reference) = &subject.specification.reference
        else {
            return;
        };
        let ActionHost::ExplicitHost { scheme, authority } = &reference.host else {
            return;
        };
        let uses = &subject.specification.text;
        match github_shorthand(*scheme, authority, reference) {
            Some(shorthand) => report.report_with_fix(
                &REPOSITORY_URL_IN_USES,
                uses.span,
                format!(
                    "uses names the repository by its github.com URL, and GitHub Actions reads only owner/repo[/path]@ref; write \"{shorthand}\""
                ),
                ProposedFix {
                    title: format!("Write \"{shorthand}\""),
                    applicability: FixApplicability::Safe,
                    edits: vec![ProposedEdit {
                        span: uses.span,
                        replacement: shorthand,
                    }],
                },
            ),
            None => report.report(
                &REPOSITORY_URL_IN_USES,
                uses.span,
                format!(
                    "uses names a repository on host \"{authority}\" by URL, and GitHub Actions reads only owner/repo[/path]@ref from github.com; mirror the action on GitHub, or check out its source and run it as a local action"
                ),
            ),
        }
    }
}

fn github_shorthand(
    scheme: HostScheme,
    authority: &str,
    reference: &RepositoryReference,
) -> Option<String> {
    if scheme != HostScheme::Https || !authority.eq_ignore_ascii_case("github.com") {
        return None;
    }
    let git_ref = reference.git_ref.as_deref()?;
    let subpath = reference
        .subpath
        .as_deref()
        .map(|subpath| format!("/{subpath}"))
        .unwrap_or_default();
    Some(format!(
        "{}/{}{subpath}@{git_ref}",
        reference.owner, reference.repository
    ))
}
