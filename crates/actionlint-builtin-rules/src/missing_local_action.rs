use crate::source_text_edits::{editable_source_text, report_with_fix_when_available};
use crate::workspace_relative_uses::{repository_holds_no_action_there, self_repository_fix};
use actionlint_diagnostic::{DiagnosticWording, FixApplicability, GithubRejection, Severity};
use actionlint_project_model::{ReferenceUnavailability, UnavailableReference, WorkspaceCheckout};
use actionlint_rule_analysis::rule_interface::{
    ProposedEdit, ProposedFix, Reporter, Resolution, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_rule_analysis::subjects::{UsesStep, UsesStepView};
use actionlint_workflow_documents::model::{Spanned, UsesReference, UsesSpecification};
use actionlint_workflow_documents::model_queries::RunnerOperatingSystem;

pub struct MissingLocalAction;

pub const LOCAL_ACTION_NOT_FOUND: RuleCode =
    RuleCode::new("local-action-not-found", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const LOCAL_ACTION_BEFORE_CHECKOUT: RuleCode =
    RuleCode::new("local-action-before-checkout", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

/// A local action directory spelled in another case than the repository spells it fails the step
/// on Linux and runs on Windows.
///
/// ```yaml
/// runs-on: ubuntu-slim
/// steps:
///   - uses: actions/checkout@v4
///   - uses: ./Probe-Case-Action
/// ```
///
/// With the directory `probe-case-action`, the step failed, and GitHub said "Can't find
/// 'action.yml', 'action.yaml' or 'Dockerfile' under".
pub const LOCAL_ACTION_DIRECTORY_CASE_DIFFERS: RuleCode =
    RuleCode::new("local-action-directory-case-differs", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

/// A Windows runner finds a local action directory without case, so `./generated` runs whichever
/// of `generated` and `Generated` the workspace holds.
///
/// ```yaml
/// runs-on: windows-latest
/// steps:
///   - uses: actions/checkout@v4
///   - uses: ./Probe-Case-Action
/// ```
///
/// With the directory `probe-case-action`, the step ran.
pub const LOCAL_ACTIONS_MAPPING_AMBIGUOUS_ON_WINDOWS: RuleCode = RuleCode::new(
    "local-actions-mapping-ambiguous-on-windows",
    Severity::Warning,
);

/// The macOS runner is unmeasured, so a macOS job and a job of unknown platform get this code.
pub const LOCAL_ACTION_DIRECTORY_CASE_DIFFERS_ON_AN_UNDETERMINED_PLATFORM: RuleCode =
    RuleCode::new(
        "local-action-directory-case-differs-on-an-undetermined-platform",
        Severity::Warning,
    )
    .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

impl Rule for MissingLocalAction {
    type Subject = UsesStep;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "missing-local-action",
        "Report local action references that name no action",
        &[
            &LOCAL_ACTION_NOT_FOUND,
            &LOCAL_ACTION_BEFORE_CHECKOUT,
            &LOCAL_ACTION_DIRECTORY_CASE_DIFFERS,
            &LOCAL_ACTION_DIRECTORY_CASE_DIFFERS_ON_AN_UNDETERMINED_PLATFORM,
            &LOCAL_ACTIONS_MAPPING_AMBIGUOUS_ON_WINDOWS,
        ],
    );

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
        if let UsesReference::Workspace { path } = &subject.uses.reference
            && context.inherited().operating_system == RunnerOperatingSystem::Windows
        {
            report_mapping_ambiguous_on_windows(context, uses, path, report);
        }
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
            (UsesReference::Workspace { path }, WorkspaceCheckout::NothingCheckedOut) => {
                report_with_fix_when_available(
                    report,
                    &LOCAL_ACTION_BEFORE_CHECKOUT,
                    uses.span,
                    DiagnosticWording::stating(format!(
                        "\"{}\" runs from the runner workspace, and no earlier step checks out a repository, so the runner finds no action there",
                        uses.value
                    ))
                    .with_help(if repository_holds_no_action_there(context) {
                        "check out the repository first".to_owned()
                    } else {
                        format!(
                            "check out the repository first, or write \"$/{path}\" to run the action from this repository"
                        )
                    }),
                    self_repository_fix(context, subject.uses, FixApplicability::NeedsReview),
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

fn report_mapping_ambiguous_on_windows(
    context: &RuleContext<'_, UsesStep>,
    uses: &Spanned<String>,
    path: &str,
    report: &mut Reporter,
) {
    let matching = context
        .project()
        .local_action_directories_matching_without_case(&action_directory_of(path));
    if matching.len() < 2 {
        return;
    }
    let keys = matching
        .iter()
        .map(|directory| format!("\"./{directory}\""))
        .collect::<Vec<_>>()
        .join(", ");
    report.report(
        &LOCAL_ACTIONS_MAPPING_AMBIGUOUS_ON_WINDOWS,
        uses.span,
        DiagnosticWording::stating(format!(
            "local-actions maps {keys} apart, and a Windows runner reads \"{}\" as each of them",
            uses.value
        ))
        .with_help("keep one spelling of the directory in local-actions"),
    );
}

fn action_directory_of(path: &str) -> String {
    path.split('/')
        .filter(|segment| !segment.is_empty() && *segment != ".")
        .collect::<Vec<_>>()
        .join("/")
}

fn mapped_source<'project>(
    context: &RuleContext<'project, UsesStep>,
    path: &str,
) -> Option<&'project str> {
    context
        .project()
        .local_action_source(&action_directory_of(path))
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
