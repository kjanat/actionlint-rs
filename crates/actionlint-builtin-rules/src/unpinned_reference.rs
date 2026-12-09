use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, UsesReference,
    UsesReferenceSite, UsesReferenceView,
};
use actionlint_workflow_model::{
    ActionHost, RepositoryReference, UsesReference as UsesReferenceKind,
};

pub struct UnpinnedReference;

pub const ACTION_NOT_PINNED_TO_COMMIT: RuleCode = RuleCode {
    name: "action-not-pinned-to-commit",
    default_severity: Severity::Warning,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const REUSABLE_WORKFLOW_NOT_PINNED_TO_COMMIT: RuleCode = RuleCode {
    name: "reusable-workflow-not-pinned-to-commit",
    default_severity: Severity::Warning,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const CONTAINER_IMAGE_NOT_PINNED_TO_DIGEST: RuleCode = RuleCode {
    name: "container-image-not-pinned-to-digest",
    default_severity: Severity::Warning,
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
    };

    fn check<'project>(
        &self,
        subject: &UsesReferenceView<'project>,
        _context: &RuleContext<'project, UsesReference>,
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
                match subject.site {
                    UsesReferenceSite::Step { .. } => report.report(
                        &ACTION_NOT_PINNED_TO_COMMIT,
                        text.span,
                        DiagnosticWording::stating(format!(
                            "action \"{}\" uses ref \"{git_ref}\"",
                            text.value
                        ))
                        .with_help(PIN_TO_FULL_COMMIT),
                    ),
                    UsesReferenceSite::ReusableWorkflowCall { .. } => report.report(
                        &REUSABLE_WORKFLOW_NOT_PINNED_TO_COMMIT,
                        text.span,
                        DiagnosticWording::stating(format!(
                            "reusable workflow \"{}\" uses ref \"{git_ref}\"",
                            text.value
                        ))
                        .with_help(PIN_TO_FULL_COMMIT),
                    ),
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
            | UsesReferenceKind::Builtin { .. }
            | UsesReferenceKind::Unknown(_) => {}
        }
    }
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
