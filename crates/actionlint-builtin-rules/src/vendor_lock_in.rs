use crate::pinned_sources;
use actionlint_diagnostic::{DiagnosticWording, FixApplicability, Severity};
use actionlint_rule_api::{
    GithubRunEffect, ProposedEdit, ProposedFix, Reporter, Rule, RuleCode, RuleContext,
    RuleMetadata, UsesReference, UsesReferenceView,
};
use actionlint_workflow_model::{
    ActionHost, HostScheme, RepositoryReference, UsesReference as UsesReferenceDeclaration,
    UsesSpecification,
};

pub struct VendorLockIn;

pub const REPOSITORY_URL_IN_USES: RuleCode = RuleCode {
    name: "repository-url-in-uses",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        pinned_sources::actions_runner_line("src/Runner.Worker/ActionManager.cs", 1698),
    ),
};

impl Rule for VendorLockIn {
    type Subject = UsesReference;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "vendor-lock-in",
        description: "Report uses references that name a repository by URL",
        codes: &[&REPOSITORY_URL_IN_USES],
        code_families: &[],
    };

    /// The runner reads `{owner}/{repo}[/path]@ref` without a host, so a URL names a repository
    /// that does not exist.
    ///
    /// - [`PipelineTemplateConverter.cs`, lines 629 to 644][uses-segments]
    ///
    /// [uses-segments]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTPipelines/Pipelines/ObjectTemplating/PipelineTemplateConverter.cs#L629-L644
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
            Some(shorthand) => {
                let message = DiagnosticWording::stating(
                    "uses names the repository by its github.com URL, and GitHub Actions reads only owner/repo[/path]@ref",
                )
                .with_help(format!("write \"{shorthand}\""));
                match shorthand_edit(subject.specification, &shorthand) {
                    Some(edit) => report.report_with_fix(
                        &REPOSITORY_URL_IN_USES,
                        uses.span,
                        message,
                        ProposedFix {
                            title: format!("Write \"{shorthand}\""),
                            applicability: FixApplicability::Safe,
                            edits: vec![edit],
                        },
                    ),
                    None => report.report(&REPOSITORY_URL_IN_USES, uses.span, message),
                }
            }
            None => report.report(
                &REPOSITORY_URL_IN_USES,
                uses.span,
                DiagnosticWording::stating(format!(
                    "uses names a repository on host \"{authority}\" by URL, and GitHub Actions reads only owner/repo[/path]@ref from github.com"
                ))
                .with_help(
                    "mirror the action on GitHub, or check out its source and run it as a local action",
                ),
            ),
        }
    }
}

fn shorthand_edit(specification: &UsesSpecification, shorthand: &str) -> Option<ProposedEdit> {
    let span = specification.verbatim_text_span?;
    let starts_like_an_owner = shorthand
        .chars()
        .next()
        .is_some_and(|character| character.is_ascii_alphanumeric());
    starts_like_an_owner.then(|| ProposedEdit {
        span,
        replacement: shorthand.to_owned(),
    })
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
