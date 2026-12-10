use actionlint_diagnostic::{DiagnosticWording, FixApplicability, Severity};
use actionlint_project_model::UsesSiteId;
use actionlint_rule_api::{
    GithubRunEffect, ProposedEdit, ProposedFix, Reporter, Rule, RuleCode, RuleContext,
    RuleMetadata, UsesReference, UsesReferenceSite, UsesReferenceView,
};
use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_model::{
    ActionHost, RepositoryReference, UsesReference as UsesReferenceKind,
};

pub struct UnpinnedReference;

pub const ACTION_NOT_PINNED_TO_COMMIT: RuleCode = RuleCode {
    name: "action-not-pinned-to-commit",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const REUSABLE_WORKFLOW_NOT_PINNED_TO_COMMIT: RuleCode = RuleCode {
    name: "reusable-workflow-not-pinned-to-commit",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const CONTAINER_IMAGE_NOT_PINNED_TO_DIGEST: RuleCode = RuleCode {
    name: "container-image-not-pinned-to-digest",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

const PIN_TO_FULL_COMMIT: &str = "pin it to a full commit SHA of 40 or 64 hexadecimal digits";

impl Rule for UnpinnedReference {
    type Subject = UsesReference;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "unpinned-reference",
        description: "Require full commit SHAs for actions and reusable workflows, and digests for container images",
        codes: &[
            &ACTION_NOT_PINNED_TO_COMMIT,
            &REUSABLE_WORKFLOW_NOT_PINNED_TO_COMMIT,
            &CONTAINER_IMAGE_NOT_PINNED_TO_DIGEST,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &UsesReferenceView<'project>,
        context: &RuleContext<'project, UsesReference>,
        report: &mut Reporter,
    ) {
        let text = &subject.specification.text;
        match &subject.specification.reference {
            UsesReferenceKind::Repository(RepositoryReference {
                host: ActionHost::DefaultHost | ActionHost::SelfHost,
                git_ref: Some(git_ref),
                ..
            }) => {
                if is_full_commit_object_id(git_ref) {
                    return;
                }
                let document = context.scope().document;
                let (code, kind, site) = match subject.site {
                    UsesReferenceSite::Step { .. } => (
                        &ACTION_NOT_PINNED_TO_COMMIT,
                        "action",
                        UsesSiteId::step(document.id(), subject.specification),
                    ),
                    UsesReferenceSite::ReusableWorkflowCall { .. } => (
                        &REUSABLE_WORKFLOW_NOT_PINNED_TO_COMMIT,
                        "reusable workflow",
                        UsesSiteId::job(document.id(), subject.specification),
                    ),
                };
                let statement = format!("{kind} \"{}\" uses ref \"{git_ref}\"", text.value);
                let Some(commit) = context.project().resolved_commit(site) else {
                    report.report(
                        code,
                        text.span,
                        DiagnosticWording::stating(statement).with_help(PIN_TO_FULL_COMMIT),
                    );
                    return;
                };
                let wording = DiagnosticWording::stating(statement).with_help(format!(
                    "pin it to commit {commit}, which \"{git_ref}\" resolved to when the check ran"
                ));
                match written_ref_span(document.source().slice(text.span), text.span, git_ref) {
                    Some(ref_span) => report.report_with_fix(
                        code,
                        text.span,
                        wording,
                        ProposedFix {
                            title: format!("Pin \"{git_ref}\" to commit {commit}"),
                            applicability: FixApplicability::NeedsReview,
                            edits: vec![ProposedEdit {
                                span: ref_span,
                                replacement: commit.to_owned(),
                            }],
                        },
                    ),
                    None => report.report(code, text.span, wording),
                }
            }
            UsesReferenceKind::ContainerImage { image } => {
                if image.is_empty() || image.ends_with(':') || is_pinned_to_digest(image) {
                    return;
                }
                report.report(
                    &CONTAINER_IMAGE_NOT_PINNED_TO_DIGEST,
                    text.span,
                    DiagnosticWording::stating(format!(
                        "container image \"{}\" has no digest",
                        text.value
                    ))
                    .with_help("pin it as docker://IMAGE@ALGORITHM:HEX"),
                );
            }
            UsesReferenceKind::Repository(_)
            | UsesReferenceKind::UnresolvableRepository(_)
            | UsesReferenceKind::Workspace { .. }
            | UsesReferenceKind::SelfRepository { .. }
            | UsesReferenceKind::Unknown(_) => {}
        }
    }
}

fn written_ref_span(written: Option<&str>, value_span: Span, git_ref: &str) -> Option<Span> {
    let written = written?;
    let closing_quote_length = ['"', '\'']
        .into_iter()
        .find(|quote| {
            written.len() >= 2 && written.starts_with(*quote) && written.ends_with(*quote)
        })
        .map_or(0, char::len_utf8);
    let content = &written[..written.len() - closing_quote_length];
    let ref_start = content.strip_suffix(git_ref)?.strip_suffix('@')?.len() + 1;
    let start = value_span.start().to_usize() + ref_start;
    Span::new(
        ByteOffset::from_usize(start)?,
        ByteOffset::from_usize(start + git_ref.len())?,
    )
}

/// Git object ids are 40 hexadecimal digits for SHA-1 and 64 for SHA-256:
/// https://git-scm.com/docs/hash-function-transition
fn is_full_commit_object_id(git_ref: &str) -> bool {
    matches!(git_ref.len(), 40 | 64) && git_ref.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The OCI digest grammar is algorithm ":" encoded, with algorithm components [a-z0-9]+ joined by
/// [+._-]: https://github.com/opencontainers/image-spec/blob/main/descriptor.md#digests
fn is_pinned_to_digest(image: &str) -> bool {
    let Some((_, digest)) = image.split_once('@') else {
        return false;
    };
    let Some((algorithm, encoded)) = digest.split_once(':') else {
        return false;
    };
    let algorithm_is_valid = algorithm.split(['+', '.', '_', '-']).all(|component| {
        !component.is_empty()
            && component
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
    });
    algorithm_is_valid
        && encoded.len() >= 32
        && encoded.bytes().all(|byte| byte.is_ascii_hexdigit())
}
