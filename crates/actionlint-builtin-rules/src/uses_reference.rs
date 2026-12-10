use crate::source_text_edits::{editable_source_text, report_with_fix_when_available};
use crate::{github_probe_runs, pinned_sources};
use actionlint_diagnostic::{DiagnosticWording, FixApplicability, Severity};
use actionlint_rule_api::{
    GithubRunEffect, ProposedEdit, ProposedFix, Reporter, Rule, RuleCode, RuleContext,
    RuleMetadata, RunEffectEvidence, ScopeOwner, UsesReference, UsesReferenceSite,
    UsesReferenceView,
};
use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_model::{
    RepositoryReference, RepositoryReferenceDefect, Spanned, StepSequenceOwner,
    UnresolvableRepositoryReference, UsesReference as UsesReferenceKind,
};

pub struct UsesReferenceCheck;

pub const UNRESOLVABLE_REPOSITORY_REFERENCE: RuleCode = RuleCode {
    name: "unresolvable-repository-reference",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::USES_WITH_SPACES_PROBE,
                github_probe_runs::COLON_IN_REPOSITORY_PATH_PROBE,
                github_probe_runs::DOT_SEGMENT_IN_REPOSITORY_PATH_PROBE,
                github_probe_runs::WHITESPACE_IN_GIT_REF_PROBE,
                github_probe_runs::STEP_USES_BUILTIN_NAME_WITH_REF_PROBE,
            ],
        },
    ),
};

pub const UNRESOLVABLE_REUSABLE_WORKFLOW_REFERENCE: RuleCode = RuleCode {
    name: "unresolvable-reusable-workflow-reference",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::JOB_USES_WHITESPACE_IN_REPOSITORY_PATH_PROBE],
        },
    ),
};

/// A `docker://` image that Docker cannot pull fails the job before its first step.
///
/// - `docker://alpine:`: the job failed before its steps ran, and GitHub said
///   "Docker pull failed with exit code 1" ([probe file][empty-tag], [run][empty-tag-run])
/// - `docker://alpine%zz`: the job failed before its steps ran, and GitHub said
///   "Docker pull failed with exit code 1" ([probe file][percent], [run][percent-run])
/// - `docker://alpine:3`: the workflow ran ([probe file][control], [run][control-run])
///
/// [empty-tag]: https://github.com/kjanat/action-ref-lab/blob/5b3e95cf8e2794a32a10706d42bd858991668fa6/.github/workflows/probe-empty-tag.yml
/// [empty-tag-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326236515
/// [percent]: https://github.com/kjanat/action-ref-lab/blob/5b3e95cf8e2794a32a10706d42bd858991668fa6/.github/workflows/probe-percent-in-image-name.yml
/// [percent-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326236505
/// [control]: https://github.com/kjanat/action-ref-lab/blob/5b3e95cf8e2794a32a10706d42bd858991668fa6/.github/workflows/probe-control.yml
/// [control-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326236496
pub const EMPTY_DOCKER_IMAGE_TAG: RuleCode = RuleCode {
    name: "empty-docker-image-tag",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::DOCKER_IMAGE_EMPTY_TAG_PROBE],
        },
    ),
};

/// Measured with `%` in the image name; see [`EMPTY_DOCKER_IMAGE_TAG`] for the runs.
pub const CHARACTER_NOT_ALLOWED_IN_DOCKER_IMAGE: RuleCode = RuleCode {
    name: "character-not-allowed-in-docker-image",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::DOCKER_IMAGE_PERCENT_IN_NAME_PROBE],
        },
    ),
};

/// The runner looks for `action.yml`, `action.yaml` or `Dockerfile` in the directory that the
/// path names, and fails the step without one.
///
/// - [`ActionManager.cs`, line 1544][no-action]
///
/// [no-action]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionManager.cs#L1544
pub const STEP_USES_NAMES_A_WORKFLOW_FILE: RuleCode = RuleCode {
    name: "step-uses-names-a-workflow-file",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        pinned_sources::actions_runner_line("src/Runner.Worker/ActionManager.cs", 1544),
    ),
};

impl Rule for UsesReferenceCheck {
    type Subject = UsesReference;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "uses-reference",
        description: "Report uses values that name a repository GitHub cannot resolve",
        codes: &[
            &UNRESOLVABLE_REPOSITORY_REFERENCE,
            &UNRESOLVABLE_REUSABLE_WORKFLOW_REFERENCE,
            &EMPTY_DOCKER_IMAGE_TAG,
            &CHARACTER_NOT_ALLOWED_IN_DOCKER_IMAGE,
            &STEP_USES_NAMES_A_WORKFLOW_FILE,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &UsesReferenceView<'project>,
        context: &RuleContext<'project, UsesReference>,
        report: &mut Reporter,
    ) {
        let unresolvable = match &subject.specification.reference {
            UsesReferenceKind::UnresolvableRepository(unresolvable) => unresolvable,
            UsesReferenceKind::ContainerImage { image } => {
                match subject.site {
                    UsesReferenceSite::Step { .. } => {
                        let consequence = match context.scope().owner {
                            ScopeOwner::Steps(StepSequenceOwner::Job { .. }) => {
                                "the job fails while it pulls the image, before its first step"
                            }
                            ScopeOwner::Steps(StepSequenceOwner::CompositeAction { .. })
                            | ScopeOwner::DocumentFile
                            | ScopeOwner::Workflow { .. }
                            | ScopeOwner::Job { .. }
                            | ScopeOwner::ActionManifest { .. } => {
                                "the job fails while it pulls the image"
                            }
                        };
                        if let Some((code, wording)) = docker_image_defect(image, consequence) {
                            let fix = if code == &EMPTY_DOCKER_IMAGE_TAG {
                                empty_tag_deletion(context, &subject.specification.text)
                            } else {
                                None
                            };
                            report_with_fix_when_available(
                                report,
                                code,
                                subject.specification.text.span,
                                wording,
                                fix,
                            );
                        }
                    }
                    UsesReferenceSite::ReusableWorkflowCall { .. } => {}
                }
                return;
            }
            UsesReferenceKind::Repository(repository) => {
                match subject.site {
                    UsesReferenceSite::Step { .. } => {
                        report_workflow_file_at_step(report, subject, repository);
                    }
                    UsesReferenceSite::ReusableWorkflowCall { .. } => {}
                }
                return;
            }
            UsesReferenceKind::Workspace { .. }
            | UsesReferenceKind::SelfRepository { .. }
            | UsesReferenceKind::Unknown(_) => return,
        };
        let code =
            match subject.site {
                UsesReferenceSite::Step { .. } => &UNRESOLVABLE_REPOSITORY_REFERENCE,
                UsesReferenceSite::ReusableWorkflowCall { .. } => match unresolvable.defect {
                    RepositoryReferenceDefect::CharacterNotAllowedInRepositoryPath {
                        character,
                    } if character.is_whitespace() => &UNRESOLVABLE_REUSABLE_WORKFLOW_REFERENCE,
                    RepositoryReferenceDefect::CharacterNotAllowedInRepositoryPath { .. }
                    | RepositoryReferenceDefect::DotSegmentInRepositoryPath
                    | RepositoryReferenceDefect::WhitespaceInGitRef { .. } => return,
                },
            };
        report.report(
            code,
            subject.specification.text.span,
            unresolvable_reference_wording(unresolvable),
        );
    }
}

fn report_workflow_file_at_step(
    report: &mut Reporter,
    subject: &UsesReferenceView<'_>,
    repository: &RepositoryReference,
) {
    let Some(subpath) = &repository.subpath else {
        return;
    };
    if !(subpath.ends_with(".yml") || subpath.ends_with(".yaml")) {
        return;
    }
    report.report(
        &STEP_USES_NAMES_A_WORKFLOW_FILE,
        subject.specification.text.span,
        DiagnosticWording::stating(format!(
            "path \"{subpath}\" names a workflow file, and a step runs only an action"
        ))
        .with_help("call the reusable workflow from jobs.<job_id>.uses"),
    );
}

fn docker_image_defect(
    image: &str,
    consequence: &str,
) -> Option<(&'static RuleCode, DiagnosticWording)> {
    let shown = with_unusual_characters_by_code_point(image);
    if let Some(character) = image
        .chars()
        .find(|character| !is_docker_image_reference_character(*character))
    {
        let character = character_name(character);
        return Some((
            &CHARACTER_NOT_ALLOWED_IN_DOCKER_IMAGE,
            DiagnosticWording::stating(format!(
                "image \"{shown}\" holds {character}, and {consequence}"
            ))
            .with_help(format!("write the image name without {character}")),
        ));
    }
    let name = image.split_once('@').map_or(image, |(name, _)| name);
    let last_component = name.rsplit('/').next().unwrap_or(name);
    last_component.ends_with(':').then(|| {
        (
            &EMPTY_DOCKER_IMAGE_TAG,
            DiagnosticWording::stating(format!(
                "image \"{shown}\" ends in \":\" without a tag, and {consequence}"
            ))
            .with_help("write the tag after \":\", or remove \":\""),
        )
    })
}

fn empty_tag_deletion(
    context: &RuleContext<'_, UsesReference>,
    uses: &Spanned<String>,
) -> Option<ProposedFix> {
    let written = editable_source_text(context, uses.span)?;
    let closing_quote = match written.chars().next()? {
        quote @ ('\'' | '"') => {
            let inside = written.strip_prefix(quote)?.strip_suffix(quote)?;
            (inside == uses.value).then_some(1)?
        }
        _ => (written == uses.value).then_some(0)?,
    };
    if !uses.value.ends_with(':') || uses.value.contains(['\\', '\n', '\'', '"']) {
        return None;
    }
    let colon_end = uses.span.end().to_usize() - closing_quote;
    let colon = Span::new(
        ByteOffset::from_usize(colon_end - 1)?,
        ByteOffset::from_usize(colon_end)?,
    )?;
    Some(ProposedFix {
        title: "Delete \":\"".to_owned(),
        applicability: FixApplicability::NeedsReview,
        edits: vec![ProposedEdit {
            span: colon,
            replacement: String::new(),
        }],
    })
}

fn is_docker_image_reference_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-' | '/' | ':' | '@')
}

fn unresolvable_reference_wording(
    unresolvable: &UnresolvableRepositoryReference,
) -> DiagnosticWording {
    let UnresolvableRepositoryReference {
        path,
        git_ref,
        defect,
        ..
    } = unresolvable;
    let path = with_unusual_characters_by_code_point(path);
    match defect {
        RepositoryReferenceDefect::CharacterNotAllowedInRepositoryPath { character } => {
            let character = character_name(*character);
            DiagnosticWording::stating(format!(
                "repository path \"{path}\" holds {character}, and GitHub resolves no repository with it"
            ))
            .with_help(format!("write the owner and repository name without {character}"))
        }
        RepositoryReferenceDefect::DotSegmentInRepositoryPath => DiagnosticWording::stating(format!(
            "repository path \"{path}\" holds a \".\" or \"..\" segment, and GitHub resolves no repository with it"
        ))
        .with_help("write the owner and repository name without \".\" and \"..\" segments"),
        RepositoryReferenceDefect::WhitespaceInGitRef { character } => {
            let character = character_name(*character);
            let git_ref = with_unusual_characters_by_code_point(git_ref.as_deref().unwrap_or_default());
            DiagnosticWording::stating(format!(
                "ref \"{git_ref}\" holds {character}, and GitHub finds no version with it"
            ))
            .with_help(format!("write the ref without {character}"))
        }
    }
}

fn character_name(character: char) -> String {
    if character.is_whitespace() || is_unusual(character) {
        format!("U+{:04X}", u32::from(character))
    } else {
        format!("\"{character}\"")
    }
}

fn is_unusual(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}'
        )
}

fn with_unusual_characters_by_code_point(text: &str) -> String {
    text.chars()
        .map(|character| {
            if is_unusual(character) {
                format!("U+{:04X}", u32::from(character))
            } else {
                character.to_string()
            }
        })
        .collect()
}
