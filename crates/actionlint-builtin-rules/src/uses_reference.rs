use crate::github_probe_runs;
use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RunEffectEvidence,
    UsesReference, UsesReferenceSite, UsesReferenceView,
};
use actionlint_workflow_model::{
    RepositoryReferenceDefect, UnresolvableRepositoryReference, UsesReference as UsesReferenceKind,
};

pub struct UsesReferenceCheck;

pub const UNRESOLVABLE_REPOSITORY_REFERENCE: RuleCode = RuleCode {
    name: "unresolvable-repository-reference",
    default_severity: Severity::Error,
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
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::JOB_USES_WHITESPACE_IN_REPOSITORY_PATH_PROBE],
        },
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
        ],
    };

    fn check<'project>(
        &self,
        subject: &UsesReferenceView<'project>,
        _context: &RuleContext<'project, UsesReference>,
        report: &mut Reporter,
    ) {
        let unresolvable = match &subject.specification.reference {
            UsesReferenceKind::UnresolvableRepository(unresolvable) => unresolvable,
            UsesReferenceKind::Repository(_)
            | UsesReferenceKind::Workspace { .. }
            | UsesReferenceKind::SelfRepository { .. }
            | UsesReferenceKind::ContainerImage { .. }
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
