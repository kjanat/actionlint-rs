use crate::source_text_edits::editable_source_text;
use crate::source_text_edits::report_with_fix_when_available;
use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::GithubReading;
use actionlint_rule_analysis::rule_interface::ProposedEdit;
use actionlint_rule_analysis::rule_interface::ProposedFix;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_interface::ScopeOwner;
use actionlint_rule_analysis::subjects::UsesReference;
use actionlint_rule_analysis::subjects::UsesReferenceSite;
use actionlint_rule_analysis::subjects::UsesReferenceView;
use actionlint_source_text::ByteOffset;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::RepositoryReference;
use actionlint_workflow_documents::model::RepositoryReferenceDefect;
use actionlint_workflow_documents::model::Spanned;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model::UnresolvableRepositoryReference;
use actionlint_workflow_documents::model::UsesReference as UsesReferenceKind;

pub struct UsesReferenceCheck;

/// The runner downloads the action of every step, inside composite actions too, while it sets up
/// the job, before step conditions apply.
///
/// - [`JobExtension.cs`, line 301][prepare-actions]
/// - [`ActionManager.cs`, line 69][prepare-actions-async]
///
/// [prepare-actions]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/JobExtension.cs#L301
/// [prepare-actions-async]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/ActionManager.cs#L69
pub const UNRESOLVABLE_REPOSITORY_REFERENCE: RuleCode =
    RuleCode::new("unresolvable-repository-reference", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const UNRESOLVABLE_REUSABLE_WORKFLOW_REFERENCE: RuleCode =
    RuleCode::new("unresolvable-reusable-workflow-reference", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

/// A `docker://` image that Docker cannot pull fails the job before its first step.
///
/// ```yaml
/// - uses: 'docker://alpine:'
/// - uses: docker://alpine%zz
/// ```
///
/// GitHub failed the job before its steps ran with "Docker pull failed with exit code 1".
/// `docker://alpine:3` ran.
pub const EMPTY_DOCKER_IMAGE_TAG: RuleCode =
    RuleCode::new("empty-docker-image-tag", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

/// GitHub fails the job before its steps for `%` in the image name, as
/// [`EMPTY_DOCKER_IMAGE_TAG`] shows.
pub const CHARACTER_NOT_ALLOWED_IN_DOCKER_IMAGE: RuleCode =
    RuleCode::new("character-not-allowed-in-docker-image", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

/// GitHub rejects a workflow file with a step that names a workflow file.
///
/// ```yaml
/// steps:
///   - uses: octo-org/repo/.github/workflows/callee.yml@v1
/// ```
///
/// GitHub said "reusable workflows should be referenced at the top-level `jobs.*.uses' key, not
/// within steps". In a composite action, the runner looks for `action.yml`, `action.yaml` or
/// `Dockerfile` in the directory that the path names, and fails without one.
///
/// - [`ActionManager.cs`, line 1544][no-action]
///
/// [no-action]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionManager.cs#L1544
pub const STEP_USES_NAMES_A_WORKFLOW_FILE: RuleCode =
    RuleCode::new("step-uses-names-a-workflow-file", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

impl Rule for UsesReferenceCheck {
    type Subject = UsesReference;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "uses-reference",
        "Report uses values that name a repository GitHub cannot resolve",
        &[
            &UNRESOLVABLE_REPOSITORY_REFERENCE,
            &UNRESOLVABLE_REUSABLE_WORKFLOW_REFERENCE,
            &EMPTY_DOCKER_IMAGE_TAG,
            &CHARACTER_NOT_ALLOWED_IN_DOCKER_IMAGE,
            &STEP_USES_NAMES_A_WORKFLOW_FILE,
        ],
    );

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
                        if let Some((code, wording)) = docker_image_defect(image) {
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
                        report_workflow_file_at_step(report, subject, context, repository);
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
    context: &RuleContext<'_, UsesReference>,
    repository: &RepositoryReference,
) {
    let Some(subpath) = &repository.subpath else {
        return;
    };
    if !(subpath.ends_with(".yml") || subpath.ends_with(".yaml")) {
        return;
    }
    let rejection = match context.scope().owner {
        ScopeOwner::Steps(StepSequenceOwner::CompositeAction { .. }) => {
            GithubRejection::WhereGithubEvaluatesThePlace
        }
        ScopeOwner::Steps(StepSequenceOwner::Job { .. })
        | ScopeOwner::DocumentFile
        | ScopeOwner::Workflow { .. }
        | ScopeOwner::Job { .. }
        | ScopeOwner::ActionManifest { .. } => GithubRejection::WhenGithubLoadsTheFile,
    };
    report.report_github_reading(
        &STEP_USES_NAMES_A_WORKFLOW_FILE,
        subject.specification.text.span,
        GithubReading::Rejected(rejection),
        DiagnosticWording::stating(format!(
            "\"{subpath}\" is a workflow, a step can only use an action"
        ))
        .with_help("a workflow goes in jobs.<job_id>.uses"),
    );
}

fn docker_image_defect(image: &str) -> Option<(&'static RuleCode, DiagnosticWording)> {
    let shown = with_unusual_characters_by_code_point(image);
    if let Some(character) = image
        .chars()
        .find(|character| !is_docker_image_reference_character(*character))
    {
        let character = character_name(character);
        return Some((
            &CHARACTER_NOT_ALLOWED_IN_DOCKER_IMAGE,
            DiagnosticWording::stating(format!(
                "image \"{shown}\" contains {character}, so the job can't pull it"
            )),
        ));
    }
    let name = image.split_once('@').map_or(image, |(name, _)| name);
    let last_component = name.rsplit('/').next().unwrap_or(name);
    last_component.ends_with(':').then(|| {
        (
            &EMPTY_DOCKER_IMAGE_TAG,
            DiagnosticWording::stating(format!(
                "image \"{shown}\" ends in \":\" without a tag, so the job can't pull it"
            )),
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
                "repository \"{path}\" contains {character}, so GitHub can't find it"
            ))
        }
        RepositoryReferenceDefect::DotSegmentInRepositoryPath => DiagnosticWording::stating(
            format!("repository \"{path}\" has a \".\" or \"..\" part, so GitHub can't find it"),
        ),
        RepositoryReferenceDefect::WhitespaceInGitRef { character } => {
            let character = character_name(*character);
            let git_ref =
                with_unusual_characters_by_code_point(git_ref.as_deref().unwrap_or_default());
            DiagnosticWording::stating(format!(
                "ref \"{git_ref}\" contains {character}, so GitHub can't find that version"
            ))
        }
    }
}

fn character_name(character: char) -> String {
    if character == ' ' {
        "a space".to_owned()
    } else if character == '\t' {
        "a tab".to_owned()
    } else if character.is_whitespace() || is_unusual(character) {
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
