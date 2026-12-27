use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::ProposedEdit;
use actionlint_rule_analysis::rule_interface::ProposedFix;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::UsesReference;
use actionlint_rule_analysis::subjects::UsesReferenceView;
use actionlint_workflow_documents::model::ActionHost;
use actionlint_workflow_documents::model::RepositoryReference;
use actionlint_workflow_documents::model::UsesReference as UsesReferenceDeclaration;
use actionlint_workflow_documents::model::UsesSpecification;

pub struct VendorLockIn;

pub const REPOSITORY_URL_IN_USES: RuleCode =
    RuleCode::new("repository-url-in-uses", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

impl Rule for VendorLockIn {
    type Subject = UsesReference;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "vendor-lock-in",
        "Report uses references that name a repository by URL",
        &[&REPOSITORY_URL_IN_USES],
    );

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
        let ActionHost::ExplicitHost { authority, .. } = &reference.host else {
            return;
        };
        let uses = &subject.specification.text;
        match github_shorthand(authority, reference) {
            Some(shorthand) => {
                let message = DiagnosticWording::stating(format!(
                    "\"{}\" is a URL, write it as owner/repo@ref",
                    uses.value
                ));
                let edit = shorthand_edit(subject.specification, &shorthand);
                let message = if edit.is_none() {
                    message.with_help(format!("write \"{shorthand}\""))
                } else {
                    message
                };
                match edit {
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
            None if is_github(authority) => report.report(
                &REPOSITORY_URL_IN_USES,
                uses.span,
                format!("\"{}\" is a URL, write it as owner/repo@ref", uses.value),
            ),
            None => report.report(
                &REPOSITORY_URL_IN_USES,
                uses.span,
                DiagnosticWording::stating(format!(
                    "uses can only load from GitHub, \"{}\" is somewhere else",
                    uses.value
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

fn is_github(authority: &str) -> bool {
    authority.eq_ignore_ascii_case("github.com")
}

fn github_shorthand(authority: &str, reference: &RepositoryReference) -> Option<String> {
    if !is_github(authority) {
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
