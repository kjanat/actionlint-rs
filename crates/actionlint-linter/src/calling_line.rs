use std::collections::BTreeMap;

use crate::report::Evidence;
use crate::report::Finding;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::DistinctValues;
use actionlint_diagnostics::GithubRejection;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::MergedDiagnostic;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::source_text::ValuesByKey;
use actionlint_semantic::CallChainOutcome;
use actionlint_semantic::CallChains;
use actionlint_semantic::DocumentId;
use actionlint_semantic::DocumentOrigin;
use actionlint_semantic::EvaluationPoint;
use actionlint_semantic::InvocationKind;
use actionlint_semantic::Project;
use actionlint_semantic::RemoteRepository;
use actionlint_semantic::UsesSite;
use actionlint_semantic::ValuesThatDecideConditions;
use actionlint_semantic::called_document;
use actionlint_semantic::caller_establishes_the_failure;
use actionlint_semantic::calls_at;
use actionlint_workflow::model::UsesReference;

use crate::completion::chain_starting_calls;
use crate::completion::document_of;
use crate::completion::evaluation_point_of;
use crate::declarations::RuleDeclaration;

pub(crate) struct FindingOnACallingLine {
    finding: Diagnostic,
    called_file: DocumentId,
    effect: CallEffect,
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
    let point = evaluation_point_of(project, diagnostic);
    let severity = match point {
        Some(_) => diagnostic.severity(),
        None => {
            rules
                .iter()
                .find(|rule| rule.id() == diagnostic.rule())?
                .codes()
                .iter()
                .find(|declared| declared.code == *diagnostic.code())?
                .severity_on_the_calling_line?
        }
    };
    let findings: Vec<FindingOnACallingLine> = diagnostic
        .reported_through()
        .iter()
        .flat_map(|line| {
            let mut calls_per_called_file: BTreeMap<DocumentId, Vec<UsesSite<'_>>> =
                BTreeMap::new();
            for site in calls_at(project, *line) {
                if calls_another_repository_from_project(project, &site)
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
            let (site, effect) = effect_through(call_chains, &calls, diagnostic, point)?;
            Some(FindingOnACallingLine {
                finding: finding_on_line_of(&site, repository, diagnostic, effect, severity),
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
pub(crate) fn suppression_deciding_calls(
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
                    .any(|site| calls_another_repository_from_project(project, site))
        })
        .collect();
    if calling_lines.is_empty() {
        chain_starting_calls(project, diagnostic)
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
pub(crate) fn join_findings_on_calling_lines(
    project: &Project,
    findings: Vec<Finding>,
    on_calling_lines: Vec<FindingOnACallingLine>,
) -> Vec<Finding> {
    let (repeating_on_a_line, naming_the_cause): (Vec<_>, Vec<_>) = on_calling_lines
        .into_iter()
        .partition(|on_a_line| repeated_rejection(&on_a_line.finding).is_some());
    let naming_the_cause = one_finding_for_each_line_called_file_and_code(naming_the_cause);
    let (mut repeating, findings): (Vec<Finding>, Vec<Finding>) = findings
        .into_iter()
        .partition(|finding| repeated_rejection(finding).is_some());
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
    let without_a_finding_at_the_rejection: Vec<Finding> = repeating
        .into_iter()
        .filter(|finding| {
            repeated_rejection(finding).is_none_or(|rejection| {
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
fn repeated_rejection(finding: &Diagnostic) -> Option<Location> {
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
) -> Vec<Finding> {
    let mut kept: Vec<(MergedDiagnostic, CallEffect)> = Vec::new();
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
        .map(|(merged, effect)| Finding::new(merged.into_diagnostic(), effect.evidence()))
        .collect()
}

#[derive(Debug, Clone, Copy)]
enum CallEffect {
    Failure {
        point: EvaluationPoint,
        outcome: CallChainOutcome,
        requires_inputs: bool,
    },
    Advisory,
}

impl CallEffect {
    fn evidence(self) -> Evidence {
        match self {
            Self::Failure { point, outcome, .. } => Evidence::CallingLine { point, outcome },
            Self::Advisory => Evidence::AdvisoryOnCallingLine,
        }
    }

    fn consequence(self) -> &'static str {
        match self {
            Self::Advisory => "has a mistake",
            Self::Failure { point, outcome, .. }
                if caller_establishes_the_failure(point, outcome) =>
            {
                "fails the run"
            }
            Self::Failure {
                outcome:
                    CallChainOutcome::FailureToleratedByContinueOnErrorOfStep
                    | CallChainOutcome::FailureToleratedByContinueOnErrorOfJob,
                ..
            } => "has a mistake, and continue-on-error keeps the run going",
            Self::Failure { .. } => "can fail the run",
        }
    }

    fn is_worse_than(self, other: Self) -> bool {
        match (self, other) {
            (
                Self::Failure {
                    outcome,
                    requires_inputs,
                    ..
                },
                Self::Failure {
                    outcome: previous,
                    requires_inputs: previous_inputs,
                    ..
                },
            ) => {
                outcome.is_worse_than(previous)
                    || outcome == previous && previous_inputs && !requires_inputs
            }
            (Self::Failure { .. }, Self::Advisory) => true,
            (Self::Advisory, _) => false,
        }
    }
}

fn effect_through<'project>(
    call_chains: &CallChains<'project>,
    calls: &[UsesSite<'project>],
    diagnostic: &Diagnostic,
    rejection: Option<EvaluationPoint>,
) -> Option<(UsesSite<'project>, CallEffect)> {
    let document = document_of(call_chains.project(), diagnostic.origin())?.id();
    let point = rejection.unwrap_or(EvaluationPoint::StepRun);
    let finding = call_chains.finding_behind_calls(
        document,
        diagnostic.origin(),
        point,
        diagnostic.reported_through(),
    );
    if rejection.is_none() {
        let can_run = |outcome| outcome != CallChainOutcome::CallSkippedByConstantCondition;
        return calls
            .iter()
            .find(|call| {
                call_chains
                    .call_chain_outcome(call, document, point)
                    .is_some_and(can_run)
                    && can_run(
                        call_chains.outcome_of_reaching_a_project_file(call.id.document, &finding),
                    )
            })
            .map(|call| (*call, CallEffect::Advisory));
    }
    let reaching = |deciding| call_chains.call_that_reaches_a_finding(calls, &finding, deciding);
    let known = reaching(ValuesThatDecideConditions::RunnerAndInputsOfTheCall)?;
    let before = call_chains.outcome_of_reaching_a_project_file(known.site.id.document, &finding);
    let outcome = before.then(known.outcome).at_evaluation(point);
    let requires_inputs = caller_establishes_the_failure(point, outcome)
        && !reaching(ValuesThatDecideConditions::RunnerOfTheCall).is_some_and(|reaching| {
            caller_establishes_the_failure(point, before.then(reaching.outcome))
        });
    Some((
        known.site,
        CallEffect::Failure {
            point,
            outcome,
            requires_inputs,
        },
    ))
}

fn calls_another_repository_from_project(project: &Project, site: &UsesSite<'_>) -> bool {
    let origin_of = |document| project.document(document).map(|document| document.origin());
    origin_of(site.id.document) == Some(DocumentOrigin::ProjectFile)
        && called_document(project, site).and_then(origin_of)
            == Some(DocumentOrigin::RemoteRepositoryFile)
}

fn finding_on_line_of(
    site: &UsesSite<'_>,
    repository: &RemoteRepository,
    diagnostic: &Diagnostic,
    effect: CallEffect,
    severity: Severity,
) -> Diagnostic {
    let line = Location {
        source: site.location.document.source(),
        span: site.specification.occurrence_span(),
    };
    let severity = match effect {
        CallEffect::Failure { point, outcome, .. }
            if !caller_establishes_the_failure(point, outcome) =>
        {
            Severity::Information
        }
        CallEffect::Failure { .. } | CallEffect::Advisory => severity,
    };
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

fn help(repository: &RemoteRepository, effect: CallEffect) -> String {
    let inputs = match effect {
        CallEffect::Failure {
            requires_inputs: true,
            ..
        } => "give it other inputs, ",
        CallEffect::Failure {
            requires_inputs: false,
            ..
        }
        | CallEffect::Advisory => "",
    };
    format!(
        "{inputs}use another version, or report it at {}",
        repository.issues_address()
    )
}
