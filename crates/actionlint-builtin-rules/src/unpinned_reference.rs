use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::Severity;
use actionlint_project_model::UsesSiteId;
use actionlint_rule_analysis::rule_interface::ProposedEdit;
use actionlint_rule_analysis::rule_interface::ProposedFix;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::UsesReference;
use actionlint_rule_analysis::subjects::UsesReferenceSite;
use actionlint_rule_analysis::subjects::UsesReferenceView;
use actionlint_source_text::ByteOffset;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::ActionHost;
use actionlint_workflow_documents::model::RepositoryReference;
use actionlint_workflow_documents::model::UsesReference as UsesReferenceKind;
use actionlint_workflow_documents::model::is_full_commit_object_id;

/// The Go implementation ships this rule disabled.
///
/// - [`rules.md`, line 1272][unpinned-reference-disabled]
///
/// [unpinned-reference-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L1272
pub struct UnpinnedReference;

pub const ACTION_NOT_PINNED_TO_COMMIT: RuleCode =
    RuleCode::new("action-not-pinned-to-commit", Severity::Warning);

pub const REUSABLE_WORKFLOW_NOT_PINNED_TO_COMMIT: RuleCode =
    RuleCode::new("reusable-workflow-not-pinned-to-commit", Severity::Warning);

pub const CONTAINER_IMAGE_NOT_PINNED_TO_DIGEST: RuleCode =
    RuleCode::new("container-image-not-pinned-to-digest", Severity::Warning);

const PIN_TO_FULL_COMMIT: &str = "use the full commit SHA";

impl Rule for UnpinnedReference {
    type Subject = UsesReference;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "unpinned-reference",
        "Require full commit SHAs for actions and reusable workflows, and digests for container images",
        &[
            &ACTION_NOT_PINNED_TO_COMMIT,
            &REUSABLE_WORKFLOW_NOT_PINNED_TO_COMMIT,
            &CONTAINER_IMAGE_NOT_PINNED_TO_DIGEST,
        ],
    )
    .disabled_until_the_configuration_enables_it();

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
                let statement = format!(
                    "{kind} \"{}\" uses \"{git_ref}\", and that can point to different code tomorrow",
                    text.value
                );
                let Some(commit) = context.project().resolved_commit(site) else {
                    report.report(
                        code,
                        text.span,
                        DiagnosticWording::stating(statement).with_help(PIN_TO_FULL_COMMIT),
                    );
                    return;
                };
                let wording = DiagnosticWording::stating(statement);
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
                    None => report.report(
                        code,
                        text.span,
                        wording.with_help(format!("\"{git_ref}\" is commit {commit} now")),
                    ),
                }
            }
            UsesReferenceKind::ContainerImage { image } => {
                if !can_change_under_its_name(image) {
                    return;
                }
                report.report(
                    &CONTAINER_IMAGE_NOT_PINNED_TO_DIGEST,
                    text.span,
                    DiagnosticWording::stating(format!(
                        "container image \"{}\" has no digest, so it can change later",
                        text.value
                    ))
                    .with_help("pin it with @ and the digest"),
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

pub(crate) fn can_change_under_its_name(image: &str) -> bool {
    !(image.is_empty() || image.ends_with(':') || is_pinned_to_digest(image))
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
