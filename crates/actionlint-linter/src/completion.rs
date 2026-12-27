use crate::report::Evidence;
use crate::report::Finding;
use crate::report::GithubFailure;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::DistinctValues;
use actionlint_diagnostics::Location;
use actionlint_semantic::CallChainOutcome;
use actionlint_semantic::CallChains;
use actionlint_semantic::DocumentOrigin;
use actionlint_semantic::EvaluationPoint;
use actionlint_semantic::OriginGuards;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectDocument;
use actionlint_semantic::ValuesThatDecideConditions;
use actionlint_semantic::calls_at;
use actionlint_semantic::evaluation_point;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RemoteFindingVisibility {
    #[default]
    OnlyRunFailingFindings,
    EveryFinding,
}

pub const REMOTE_FINDING_VISIBILITY_NAMES: &[&str] = &["failing", "all"];

impl RemoteFindingVisibility {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "failing" => Some(Self::OnlyRunFailingFindings),
            "all" => Some(Self::EveryFinding),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::OnlyRunFailingFindings => "failing",
            Self::EveryFinding => "all",
        }
    }
}

pub(crate) fn document_of(project: &Project, location: Location) -> Option<&ProjectDocument> {
    project
        .documents()
        .iter()
        .find(|document| document.source().id() == location.source)
}

/// The Go implementation keeps dependency findings visible and lets only errors that guarantee an
/// execution failure fail the check.
///
/// - [`docs/config.md`, lines 285 to 286][findings-in-dependencies]
///
/// [findings-in-dependencies]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/config.md#L285-L286
pub(crate) fn remote_origin<'project>(
    project: &'project Project,
    diagnostic: &Diagnostic,
) -> Option<&'project ProjectDocument> {
    project
        .documents()
        .iter()
        .find(|document| document.source().id() == diagnostic.origin().source)
        .filter(|document| document.origin() == DocumentOrigin::RemoteRepositoryFile)
}

/// Where GitHub reads the place of a finding that it rejects, or `None` when GitHub accepts the
/// text under the finding. A finding on a `uses:` line has the place of its problem in the called
/// file.
pub fn evaluation_point_of(project: &Project, diagnostic: &Diagnostic) -> Option<EvaluationPoint> {
    let rejection = diagnostic.github_rejection()?;
    let place = diagnostic
        .found_inside()
        .first()
        .copied()
        .unwrap_or(diagnostic.origin());
    let document = document_of(project, place)?;
    Some(evaluation_point(document, place.span, rejection))
}

/// A call in a file of another repository runs only behind a call of the project, so the calls of
/// the project decide for the finding when it names one.
pub(crate) fn chain_starting_calls(project: &Project, diagnostic: &Diagnostic) -> Vec<Location> {
    let (from_the_project, from_other_repositories): (Vec<Location>, Vec<Location>) =
        diagnostic.reported_through().iter().partition(|call| {
            document_of(project, **call)
                .is_some_and(|document| document.origin() == DocumentOrigin::ProjectFile)
        });
    if from_the_project.is_empty() {
        from_other_repositories
    } else {
        from_the_project
    }
}

/// GitHub skips a step or job whose `if` is constant false and each job that needs a skipped job,
/// and the run succeeds. A finding that fails such a step or job when it runs never happens, also
/// one that every call reaches only through such a step or job. A finding at workflow load still
/// does.
///
/// The project can change the runner and the inputs of its own calls, so they skip only what stands
/// in a file of another repository.
pub(crate) fn without_constant_false_skips(
    call_chains: &CallChains<'_>,
    diagnostic: Diagnostic,
) -> Option<Diagnostic> {
    let project = call_chains.project();
    let Some(point) = evaluation_point_of(project, &diagnostic) else {
        return Some(diagnostic);
    };
    if point == EvaluationPoint::WorkflowLoad {
        return Some(diagnostic);
    }
    let Some(document) = document_of(project, diagnostic.origin()) else {
        return Some(diagnostic);
    };
    let deciding = match document.origin() {
        DocumentOrigin::ProjectFile => ValuesThatDecideConditions::ConstantsAlone,
        DocumentOrigin::RemoteRepositoryFile => {
            ValuesThatDecideConditions::RunnerAndInputsOfTheCall
        }
    };
    let skipped = |outcome| outcome == CallChainOutcome::CallSkippedByConstantCondition;
    let skipped_where_it_stands = OriginGuards::of_a_finding_at(point).is_some_and(|guards| {
        skipped(call_chains.outcome_through_the_origin_step(
            CallChainOutcome::EveryCallInTheChainRuns,
            document.id(),
            diagnostic.origin(),
            guards,
            deciding,
        ))
    });
    if skipped_where_it_stands {
        return None;
    }
    let finding = call_chains.finding_behind_calls(
        document.id(),
        diagnostic.origin(),
        point,
        diagnostic.reported_through(),
    );
    let is_in_another_repository = document.origin() == DocumentOrigin::RemoteRepositoryFile;
    let skipped_calls: DistinctValues<Location> = diagnostic
        .reported_through()
        .iter()
        .copied()
        .filter(|call| {
            call_chains
                .call_that_reaches_a_finding(&calls_at(project, *call), &finding, deciding)
                .is_some_and(|reaching| {
                    skipped(reaching.outcome)
                        || is_in_another_repository
                            && skipped(call_chains.outcome_of_reaching_a_project_file(
                                reaching.site.id.document,
                                &finding,
                            ))
                })
        })
        .collect();
    let starting = chain_starting_calls(project, &diagnostic);
    if !starting.is_empty() && starting.iter().all(|call| skipped_calls.contains(call)) {
        return None;
    }
    Some(diagnostic.without_reported_through(skipped_calls.as_slice()))
}

pub(crate) fn finding_at_origin(call_chains: &CallChains<'_>, diagnostic: Diagnostic) -> Finding {
    let project = call_chains.project();
    let Some(origin) = document_of(project, diagnostic.origin()) else {
        return Finding::project(diagnostic);
    };
    let remote = origin.origin() == DocumentOrigin::RemoteRepositoryFile;
    let Some(point) = evaluation_point_of(project, &diagnostic) else {
        return if remote {
            Finding::unresolved_dependency(diagnostic)
        } else {
            Finding::project(diagnostic)
        };
    };
    let finding = call_chains.finding_behind_calls(
        origin.id(),
        diagnostic.origin(),
        point,
        diagnostic.reported_through(),
    );
    if !remote {
        let chain = call_chains.outcome_of_reaching_a_project_file(origin.id(), &finding);
        let outcome = OriginGuards::of_a_finding_at(point).map_or(chain, |guards| {
            call_chains.outcome_through_the_origin_step(
                chain,
                origin.id(),
                diagnostic.origin(),
                guards,
                ValuesThatDecideConditions::ConstantsAlone,
            )
        });
        let outcome = outcome.at_evaluation(point);
        return Finding::new(
            diagnostic,
            Evidence::Project(Some(GithubFailure {
                point,
                outcome: (outcome != CallChainOutcome::EveryCallInTheChainRuns).then_some(outcome),
            })),
        );
    }
    let calls = chain_starting_calls(project, &diagnostic)
        .into_iter()
        .filter_map(|call| {
            let reaching = call_chains.call_that_reaches_a_finding(
                &calls_at(project, call),
                &finding,
                ValuesThatDecideConditions::RunnerAndInputsOfTheCall,
            )?;
            let before =
                call_chains.outcome_of_reaching_a_project_file(reaching.site.id.document, &finding);
            Some((call, before.then(reaching.outcome).at_evaluation(point)))
        })
        .collect();
    Finding::new(
        diagnostic,
        Evidence::Dependency {
            point: Some(point),
            calls,
        },
    )
}
