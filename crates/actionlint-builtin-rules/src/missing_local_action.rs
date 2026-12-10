use crate::source_text_edits::{editable_source_text, report_with_fix_when_available};
use crate::{github_probe_runs, pinned_sources};
use actionlint_diagnostic::{DiagnosticWording, FixApplicability, Severity};
use actionlint_project_model::{ReferenceUnavailability, UnavailableReference};
use actionlint_rule_api::{
    GithubRunEffect, ProposedEdit, ProposedFix, Reporter, Resolution, Rule, RuleCode, RuleContext,
    RuleMetadata, RunEffectEvidence, UsesStep, UsesStepView,
};
use actionlint_semantic_facts::{RunnerOperatingSystem, WorkspaceCheckout};
use actionlint_workflow_model::{UsesReference, UsesSpecification};

pub struct MissingLocalAction;

pub const LOCAL_ACTION_NOT_FOUND: RuleCode = RuleCode {
    name: "local-action-not-found",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        pinned_sources::actions_runner_line("src/Runner.Worker/ActionManager.cs", 912),
    ),
};

pub const LOCAL_ACTION_BEFORE_CHECKOUT: RuleCode = RuleCode {
    name: "local-action-before-checkout",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        pinned_sources::actions_runner_line("src/Runner.Worker/ActionManager.cs", 912),
    ),
};

/// A local action directory spelled in another case than the repository spells it fails the step
/// on Linux and runs on Windows.
///
/// - `./Probe-Case-Action` on `ubuntu-slim`: the step failed, and GitHub said
///   "Can't find 'action.yml', 'action.yaml' or 'Dockerfile' under"
///   ([probe file][differs-on-ubuntu], [run][differs-on-ubuntu-run])
/// - `./Probe-Case-Action` on `windows-latest`: the workflow ran
///   ([probe file][differs-on-windows], [run][differs-on-windows-run])
/// - `./probe-case-action` on `ubuntu-slim`: the workflow ran
///   ([probe file][matches-on-ubuntu], [run][matches-on-ubuntu-run])
/// - `./probe-case-action` on `windows-latest`: the workflow ran
///   ([probe file][matches-on-windows], [run][matches-on-windows-run])
///
/// [differs-on-ubuntu]: https://github.com/kjanat/action-ref-lab/blob/faab2cac367d8848c4d95cc92d84ba42b08d2fdf/.github/workflows/probe-local-action-case-differs-on-ubuntu.yml
/// [differs-on-ubuntu-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48324342250
/// [differs-on-windows]: https://github.com/kjanat/action-ref-lab/blob/faab2cac367d8848c4d95cc92d84ba42b08d2fdf/.github/workflows/probe-local-action-case-differs-on-windows.yml
/// [differs-on-windows-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48324341975
/// [matches-on-ubuntu]: https://github.com/kjanat/action-ref-lab/blob/faab2cac367d8848c4d95cc92d84ba42b08d2fdf/.github/workflows/probe-local-action-case-matches-on-ubuntu.yml
/// [matches-on-ubuntu-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48324342242
/// [matches-on-windows]: https://github.com/kjanat/action-ref-lab/blob/faab2cac367d8848c4d95cc92d84ba42b08d2fdf/.github/workflows/probe-local-action-case-matches-on-windows.yml
/// [matches-on-windows-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48324342254
pub const LOCAL_ACTION_DIRECTORY_CASE_DIFFERS: RuleCode = RuleCode {
    name: "local-action-directory-case-differs",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::LOCAL_ACTION_CASE_DIFFERS_ON_UBUNTU_PROBE],
        },
    ),
};

/// The macOS runner is unmeasured, so a macOS job and a job of unknown platform get this code.
pub const LOCAL_ACTION_DIRECTORY_CASE_DIFFERS_ON_AN_UNDETERMINED_PLATFORM: RuleCode = RuleCode {
    name: "local-action-directory-case-differs-on-an-undetermined-platform",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::LOCAL_ACTION_CASE_DIFFERS_ON_UBUNTU_PROBE],
        },
    ),
};

impl Rule for MissingLocalAction {
    type Subject = UsesStep;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "missing-local-action",
        description: "Report local action references that name no action",
        codes: &[
            &LOCAL_ACTION_NOT_FOUND,
            &LOCAL_ACTION_BEFORE_CHECKOUT,
            &LOCAL_ACTION_DIRECTORY_CASE_DIFFERS,
            &LOCAL_ACTION_DIRECTORY_CASE_DIFFERS_ON_AN_UNDETERMINED_PLATFORM,
        ],
        code_families: &[],
    };

    /// The runner fails with "Can't find 'action.yml', 'action.yaml' or 'Dockerfile'".
    ///
    /// - [`ActionManager.cs`, line 912][action-manager]
    ///
    /// [action-manager]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionManager.cs#L912
    fn check<'project>(
        &self,
        subject: &UsesStepView<'project>,
        context: &RuleContext<'project, UsesStep>,
        report: &mut Reporter,
    ) {
        let uses = &subject.uses.text;
        let nothing_found = matches!(
            context.callee(),
            Resolution::Unavailable(UnavailableReference {
                reason: ReferenceUnavailability::NothingFoundAtReference,
                ..
            })
        );
        let directory_in_repository = match context.callee() {
            Resolution::Unavailable(UnavailableReference {
                reason:
                    ReferenceUnavailability::LocalDirectoryMatchesOnlyWithoutCase {
                        directory_in_repository,
                    },
                ..
            }) => Some(directory_in_repository.as_str()),
            Resolution::Unavailable(_)
            | Resolution::Resolved(_)
            | Resolution::DependsOnCallerCheckout
            | Resolution::Unresolved => None,
        };
        match (&subject.uses.reference, context.preceding().workspace) {
            (UsesReference::Workspace { .. }, WorkspaceCheckout::NothingCheckedOut) => {
                report.report(
                    &LOCAL_ACTION_BEFORE_CHECKOUT,
                    uses.span,
                    DiagnosticWording::stating(format!(
                        "\"{}\" runs from the runner workspace, and no earlier step checks out a repository, so the runner finds no action there",
                        uses.value
                    ))
                    .with_help("check out the repository first"),
                );
            }
            (
                UsesReference::Workspace { path } | UsesReference::SelfRepository { path },
                _,
            ) if let Some(directory_in_repository) = directory_in_repository => {
                report_directory_case_difference(
                    context,
                    subject.uses,
                    path,
                    directory_in_repository,
                    report,
                );
            }
            (
                UsesReference::Workspace { path } | UsesReference::SelfRepository { path },
                _,
            ) if nothing_found
                && let Some(source) = mapped_source(context, path) =>
            {
                report.report(
                    &LOCAL_ACTION_NOT_FOUND,
                    uses.span,
                    DiagnosticWording::stating(format!(
                        "local-actions maps \"{}\" to directory \"{source}\", which has no action.yml, action.yaml or Dockerfile in this repository",
                        uses.value
                    ))
                    .with_help("map it to the checked-in directory that holds the action.yml"),
                );
            }
            (
                UsesReference::Workspace { path },
                WorkspaceCheckout::UnmodifiedCheckoutOfProjectRepository,
            ) if nothing_found => report.report(
                &LOCAL_ACTION_NOT_FOUND,
                uses.span,
                format!(
                    "\"{}\" names {}, which has no action.yml, action.yaml or Dockerfile in this repository, and the step runs on a checkout of this repository",
                    uses.value,
                    directory_description(path)
                ),
            ),
            (UsesReference::SelfRepository { path }, _) if nothing_found => report.report(
                &LOCAL_ACTION_NOT_FOUND,
                uses.span,
                format!(
                    "\"{}\" names {}, which has no action.yml, action.yaml or Dockerfile in this repository",
                    uses.value,
                    directory_description(path)
                ),
            ),
            _ => {}
        }
    }
}

fn report_directory_case_difference(
    context: &RuleContext<'_, UsesStep>,
    specification: &UsesSpecification,
    path: &str,
    directory_in_repository: &str,
    report: &mut Reporter,
) {
    let uses = specification.text.value.as_str();
    let written = path
        .split('/')
        .filter(|segment| !segment.is_empty() && *segment != ".")
        .collect::<Vec<_>>()
        .join("/");
    let (code, consequence) = match context.inherited().operating_system {
        RunnerOperatingSystem::Linux | RunnerOperatingSystem::LinuxWithoutDockerDaemon => (
            &LOCAL_ACTION_DIRECTORY_CASE_DIFFERS,
            "and a Linux runner finds no action there",
        ),
        RunnerOperatingSystem::MacOs | RunnerOperatingSystem::Undetermined => (
            &LOCAL_ACTION_DIRECTORY_CASE_DIFFERS_ON_AN_UNDETERMINED_PLATFORM,
            "so a Linux runner finds no action there and a Windows runner runs it",
        ),
        RunnerOperatingSystem::Windows => return,
    };
    report_with_fix_when_available(
        report,
        code,
        specification.text.span,
        DiagnosticWording::stating(format!(
            "\"{uses}\" names directory \"{written}\", which this repository spells \"{directory_in_repository}\", {consequence}"
        ))
        .with_help(format!(
            "spell the directory \"{directory_in_repository}\" as the repository does"
        )),
        respelled_directory_fix(context, specification, directory_in_repository),
    );
}

/// The fix keeps the written prefix and separators and takes each directory name from the
/// repository, when the written names match the repository's names one to one without case.
fn respelled_directory_fix(
    context: &RuleContext<'_, UsesStep>,
    specification: &UsesSpecification,
    directory_in_repository: &str,
) -> Option<ProposedFix> {
    let span = specification.verbatim_text_span?;
    let uses = specification.text.value.as_str();
    if editable_source_text(context, span)? != uses {
        return None;
    }
    let mut repository_names = directory_in_repository.split('/');
    let mut respelled = Vec::new();
    for (index, segment) in uses.split('/').enumerate() {
        let is_prefix = index == 0 && matches!(segment, "." | "$");
        if is_prefix || segment.is_empty() || segment == "." {
            respelled.push(segment);
            continue;
        }
        let repository_name = repository_names.next()?;
        if segment == ".." || !segment.eq_ignore_ascii_case(repository_name) {
            return None;
        }
        respelled.push(repository_name);
    }
    if repository_names.next().is_some() {
        return None;
    }
    let replacement = respelled.join("/");
    Some(ProposedFix {
        title: format!("Write \"{replacement}\""),
        applicability: FixApplicability::Safe,
        edits: vec![ProposedEdit { span, replacement }],
    })
}

fn mapped_source<'project>(
    context: &RuleContext<'project, UsesStep>,
    path: &str,
) -> Option<&'project str> {
    let directory = path
        .split('/')
        .filter(|segment| !segment.is_empty() && *segment != ".")
        .collect::<Vec<_>>()
        .join("/");
    context.project().local_action_source(&directory)
}

fn directory_description(path: &str) -> String {
    if path
        .split('/')
        .all(|segment| segment.is_empty() || segment == ".")
    {
        "the repository root".to_owned()
    } else {
        format!("directory \"{path}\"")
    }
}
