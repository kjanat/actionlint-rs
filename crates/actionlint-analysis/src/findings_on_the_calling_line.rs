use std::collections::BTreeMap;

use actionlint_diagnostics::Blocking;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::DistinctValues;
use actionlint_diagnostics::GithubRejection;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::MergedDiagnostic;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::source_text::ValuesByKey;
use actionlint_project_model::CallChainOutcome;
use actionlint_project_model::CallChains;
use actionlint_project_model::DocumentId;
use actionlint_project_model::DocumentOrigin;
use actionlint_project_model::EvaluationPoint;
use actionlint_project_model::InvocationKind;
use actionlint_project_model::Project;
use actionlint_project_model::RemoteRepository;
use actionlint_project_model::UsesSite;
use actionlint_project_model::ValuesThatDecideConditions;
use actionlint_project_model::called_document;
use actionlint_project_model::caller_establishes_the_failure;
use actionlint_project_model::calls_at;
use actionlint_workflow_documents::model::UsesReference;

use crate::finding_completion::calls_that_start_a_chain;
use crate::finding_completion::document_of;
use crate::finding_completion::evaluation_point_of;
use crate::rule_declarations::RuleDeclaration;

pub(crate) struct FindingOnACallingLine {
    finding: Diagnostic,
    called_file: DocumentId,
    effect: EffectOnTheCall,
}

/// A finding in an action or a reusable workflow of another repository, once for each `uses:` line
/// of the project and each file called there that leads to it.
///
/// `None` keeps the finding where it stands: its code fails no run and declares no severity for the
/// calling line, or no line of the project calls into the other repository.
pub(crate) fn finding_on_each_calling_line(
    call_chains: &CallChains<'_>,
    rules: &[RuleDeclaration],
    diagnostic: &Diagnostic,
) -> Option<Vec<FindingOnACallingLine>> {
    let project = call_chains.project();
    let origin = document_of(project, diagnostic.origin())?.id();
    let repository = &project.remote_document_revision(origin)?.repository;
    let problem = ProblemInTheCalledFile::of(project, rules, diagnostic)?;
    let findings: Vec<FindingOnACallingLine> = diagnostic
        .reported_through()
        .iter()
        .flat_map(|line| {
            let mut calls_per_called_file: BTreeMap<DocumentId, Vec<UsesSite<'_>>> =
                BTreeMap::new();
            for site in calls_at(project, *line) {
                if calls_another_repository_from_the_project(project, &site)
                    && let Some(called_file) = called_document(project, &site)
                {
                    calls_per_called_file
                        .entry(called_file)
                        .or_default()
                        .push(site);
                }
            }
            calls_per_called_file
        })
        .filter_map(|(called_file, calls)| {
            let (site, effect) = problem.effect_through(call_chains, &calls, diagnostic)?;
            Some(FindingOnACallingLine {
                finding: finding_on_the_line_of(&site, repository, diagnostic, effect),
                called_file,
                effect,
            })
        })
        .collect();
    (!findings.is_empty()).then_some(findings)
}

/// The calls that directives and configured ignores must cover to suppress a finding. A finding in
/// another repository stands on the lines of the project that call into other repositories. Those
/// lines decide.
pub(crate) fn calls_that_decide_the_suppression(
    project: &Project,
    diagnostic: &Diagnostic,
) -> Vec<Location> {
    let is_in_another_repository = document_of(project, diagnostic.origin())
        .is_some_and(|document| document.origin() == DocumentOrigin::RemoteRepositoryFile);
    let calling_lines: Vec<Location> = diagnostic
        .reported_through()
        .iter()
        .copied()
        .filter(|line| {
            is_in_another_repository
                && calls_at(project, *line)
                    .iter()
                    .any(|site| calls_another_repository_from_the_project(project, site))
        })
        .collect();
    if calling_lines.is_empty() {
        calls_that_start_a_chain(project, diagnostic)
    } else {
        calling_lines
    }
}

/// Joins the findings of the project files with the ones that stand on calling lines, one for each
/// line, called file and problem.
///
/// A finding such as "the called workflow can't start" repeats what a finding at the rejection
/// says. It goes when that one stands in the report, and of several calls that lead to the same
/// rejection one keeps it, in a file that the check names before one that only calls reach.
pub(crate) fn joined_with_findings_on_calling_lines(
    project: &Project,
    findings: Vec<Diagnostic>,
    on_calling_lines: Vec<FindingOnACallingLine>,
) -> Vec<Diagnostic> {
    let (repeating_on_a_line, naming_the_cause): (Vec<_>, Vec<_>) = on_calling_lines
        .into_iter()
        .partition(|on_a_line| rejection_that_a_call_repeats(&on_a_line.finding).is_some());
    let naming_the_cause = one_finding_for_each_line_called_file_and_code(naming_the_cause);
    let (mut repeating, findings): (Vec<Diagnostic>, Vec<Diagnostic>) = findings
        .into_iter()
        .partition(|finding| rejection_that_a_call_repeats(finding).is_some());
    repeating.extend(one_finding_for_each_line_called_file_and_code(
        repeating_on_a_line,
    ));
    let mut reported_rejections: DistinctValues<Location> = findings
        .iter()
        .chain(&naming_the_cause)
        .filter(|finding| {
            finding.github_rejection() == Some(GithubRejection::WhenGithubLoadsTheFile)
        })
        .flat_map(|finding| {
            std::iter::once(finding.origin()).chain(finding.found_inside().iter().copied())
        })
        .collect();
    repeating.sort_by_key(|finding| {
        document_of(project, finding.origin())
            .is_some_and(|document| project.is_reached_only_through_calls(document.id()))
    });
    let without_a_finding_at_the_rejection: Vec<Diagnostic> = repeating
        .into_iter()
        .filter(|finding| {
            rejection_that_a_call_repeats(finding).is_none_or(|rejection| {
                let is_new = !reported_rejections.contains(&rejection);
                reported_rejections.add(rejection);
                is_new
            })
        })
        .collect();
    findings
        .into_iter()
        .chain(without_a_finding_at_the_rejection)
        .chain(naming_the_cause)
        .collect()
}

/// The place in another file that a finding about its call repeats.
fn rejection_that_a_call_repeats(finding: &Diagnostic) -> Option<Location> {
    if finding.github_rejection() != Some(GithubRejection::WhenGithubLoadsTheFile) {
        return None;
    }
    finding
        .related_locations()
        .first()
        .copied()
        .filter(|rejection| rejection.source != finding.origin().source)
}

/// The first place of a finding is the one that its wording is about, so the place with the worst
/// effect on the run comes first. An alias of a list of steps is one line that calls several files.
fn one_finding_for_each_line_called_file_and_code(
    findings: Vec<FindingOnACallingLine>,
) -> Vec<Diagnostic> {
    let mut kept: Vec<(MergedDiagnostic, EffectOnTheCall)> = Vec::new();
    let mut positions = ValuesByKey::default();
    for later in findings {
        let problem = (
            later.finding.origin(),
            later.called_file,
            later.finding.rule().clone(),
            later.finding.code().clone(),
        );
        let position = positions.first(&problem).copied().unwrap_or(kept.len());
        match kept.get_mut(position) {
            Some((merged, effect)) if later.effect.is_worse_than(*effect) => {
                let earlier = std::mem::replace(merged, MergedDiagnostic::new(later.finding))
                    .into_diagnostic();
                merged.add(&earlier);
                *effect = later.effect;
            }
            Some((merged, _)) => merged.add(&later.finding),
            None => {
                positions.add(problem, position);
                kept.push((MergedDiagnostic::new(later.finding), later.effect));
            }
        }
    }
    kept.into_iter()
        .map(|(merged, _)| merged.into_diagnostic())
        .collect()
}

#[derive(Debug, Clone, Copy)]
enum ProblemInTheCalledFile {
    FailsTheRun { point: EvaluationPoint },
    RunsWithTheProblem { severity: Severity },
}

#[derive(Debug, Clone, Copy)]
enum EffectOnTheCall {
    Fails { inputs: DecisionByInputs },
    CanFail,
    FailsWithoutFailingTheRun,
    RunsWithTheProblem { severity: Severity },
}

impl EffectOnTheCall {
    /// An error says that the run fails, so a failure that the run decides, or that
    /// `continue-on-error` tolerates, is information.
    fn severity_and_blocking(self, severity_of_the_failure: Severity) -> (Severity, Blocking) {
        match self {
            Self::Fails { .. } => (severity_of_the_failure, Blocking::BlocksTheCheck),
            Self::CanFail | Self::FailsWithoutFailingTheRun => {
                (Severity::Information, Blocking::ReportedWithoutBlocking)
            }
            Self::RunsWithTheProblem { severity } => (severity, Blocking::BlocksTheCheck),
        }
    }

    fn consequence(self) -> &'static str {
        match self {
            Self::Fails { .. } => "fails the run",
            Self::CanFail => "can fail the run",
            Self::FailsWithoutFailingTheRun => {
                "has a mistake, and continue-on-error keeps the run going"
            }
            Self::RunsWithTheProblem { .. } => "has a mistake",
        }
    }

    fn is_worse_than(self, other: Self) -> bool {
        let rank = |effect| match effect {
            Self::Fails {
                inputs: DecisionByInputs::ItHappensWithEveryInput,
            } => 4,
            Self::Fails {
                inputs: DecisionByInputs::TheInputsOfTheCallTurnItOn,
            } => 3,
            Self::CanFail => 2,
            Self::FailsWithoutFailingTheRun => 1,
            Self::RunsWithTheProblem { .. } => 0,
        };
        rank(self) > rank(other)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DecisionByInputs {
    TheInputsOfTheCallTurnItOn,
    ItHappensWithEveryInput,
}

impl ProblemInTheCalledFile {
    fn of(project: &Project, rules: &[RuleDeclaration], diagnostic: &Diagnostic) -> Option<Self> {
        if let Some(point) = evaluation_point_of(project, diagnostic) {
            return Some(Self::FailsTheRun { point });
        }
        rules
            .iter()
            .find(|rule| rule.id() == diagnostic.rule())?
            .codes()
            .iter()
            .find(|declared| declared.code == *diagnostic.code())?
            .severity_on_the_calling_line
            .map(|severity| Self::RunsWithTheProblem { severity })
    }

    /// The one of these calls that the finding is about, and what the problem does to it. The calls
    /// stand at one place of a project file.
    fn effect_through<'project>(
        self,
        call_chains: &CallChains<'project>,
        calls: &[UsesSite<'project>],
        diagnostic: &Diagnostic,
    ) -> Option<(UsesSite<'project>, EffectOnTheCall)> {
        let document = document_of(call_chains.project(), diagnostic.origin())?.id();
        let finding_at = |point| {
            call_chains.finding_behind_calls(
                document,
                diagnostic.origin(),
                point,
                diagnostic.reported_through(),
            )
        };
        match self {
            Self::FailsTheRun { point } => {
                let finding = finding_at(point);
                let reaching =
                    |deciding| call_chains.call_that_reaches_a_finding(calls, &finding, deciding);
                let known = reaching(ValuesThatDecideConditions::RunnerAndInputsOfTheCall)?;
                let outcome_before_the_call = call_chains
                    .outcome_of_reaching_a_project_file(known.site.id.document, &finding);
                let establishes = |outcome: CallChainOutcome| {
                    [outcome_before_the_call, outcome]
                        .into_iter()
                        .all(|outcome| caller_establishes_the_failure(point, outcome))
                };
                let effect = if establishes(known.outcome) {
                    EffectOnTheCall::Fails {
                        inputs: if reaching(ValuesThatDecideConditions::RunnerOfTheCall)
                            .is_some_and(|reaching| establishes(reaching.outcome))
                        {
                            DecisionByInputs::ItHappensWithEveryInput
                        } else {
                            DecisionByInputs::TheInputsOfTheCallTurnItOn
                        },
                    }
                } else if [outcome_before_the_call, known.outcome]
                    .iter()
                    .any(is_tolerated_by_continue_on_error)
                {
                    EffectOnTheCall::FailsWithoutFailingTheRun
                } else {
                    EffectOnTheCall::CanFail
                };
                Some((known.site, effect))
            }
            Self::RunsWithTheProblem { severity } => {
                let point = EvaluationPoint::StepRun;
                let finding = finding_at(point);
                let can_run = |outcome| outcome != CallChainOutcome::CallSkippedByConstantCondition;
                calls
                    .iter()
                    .find(|call| {
                        call_chains
                            .call_chain_outcome(call, document, point)
                            .is_some_and(can_run)
                            && can_run(
                                call_chains
                                    .outcome_of_reaching_a_project_file(call.id.document, &finding),
                            )
                    })
                    .map(|call| (*call, EffectOnTheCall::RunsWithTheProblem { severity }))
            }
        }
    }
}

fn is_tolerated_by_continue_on_error(outcome: &CallChainOutcome) -> bool {
    match outcome {
        CallChainOutcome::FailureToleratedByContinueOnErrorOfStep
        | CallChainOutcome::FailureToleratedByContinueOnErrorOfJob => true,
        CallChainOutcome::EveryCallInTheChainRuns
        | CallChainOutcome::CallDependsOnConditionDecidedAtRuntime
        | CallChainOutcome::CallSkippedByConstantCondition => false,
    }
}

fn calls_another_repository_from_the_project(project: &Project, site: &UsesSite<'_>) -> bool {
    let origin_of = |document| project.document(document).map(|document| document.origin());
    origin_of(site.id.document) == Some(DocumentOrigin::ProjectFile)
        && called_document(project, site).and_then(origin_of)
            == Some(DocumentOrigin::RemoteRepositoryFile)
}

fn finding_on_the_line_of(
    site: &UsesSite<'_>,
    repository: &RemoteRepository,
    diagnostic: &Diagnostic,
    effect: EffectOnTheCall,
) -> Diagnostic {
    let line = Location {
        source: site.location.document.source(),
        span: site.specification.occurrence_span(),
    };
    let (severity, blocking) = effect.severity_and_blocking(diagnostic.severity());
    let kind = match site.id.invocation {
        InvocationKind::StepCallsAction => "action",
        InvocationKind::JobCallsReusableWorkflow => "reusable workflow",
    };
    let statement = format!("{kind} \"{}\" {}", called_name(site), effect.consequence());
    let finding = Diagnostic::new(
        diagnostic.rule().clone(),
        diagnostic.code().clone(),
        severity,
        line,
        DiagnosticWording::stating(statement)
            .with_cause(diagnostic.message())
            .with_help(help(repository, effect)),
    )
    .with_github_rejection(diagnostic.github_rejection())
    .with_blocking(blocking)
    .with_place_found_inside(diagnostic.origin());
    diagnostic
        .related_locations()
        .iter()
        .copied()
        .fold(finding, Diagnostic::with_related_location)
}

fn called_name(site: &UsesSite<'_>) -> String {
    match &site.specification.reference {
        UsesReference::Repository(repository) => repository.name_with_a_readable_ref(),
        UsesReference::UnresolvableRepository(_)
        | UsesReference::Workspace { .. }
        | UsesReference::SelfRepository { .. }
        | UsesReference::ContainerImage { .. }
        | UsesReference::Unknown(_) => site.specification.text.value.clone(),
    }
}

fn help(repository: &RemoteRepository, effect: EffectOnTheCall) -> String {
    let inputs = match effect {
        EffectOnTheCall::Fails {
            inputs: DecisionByInputs::TheInputsOfTheCallTurnItOn,
        } => "give it other inputs, ",
        EffectOnTheCall::Fails {
            inputs: DecisionByInputs::ItHappensWithEveryInput,
        }
        | EffectOnTheCall::CanFail
        | EffectOnTheCall::FailsWithoutFailingTheRun
        | EffectOnTheCall::RunsWithTheProblem { .. } => "",
    };
    format!(
        "{inputs}use another version, or report it at {}",
        repository.issues_address()
    )
}
