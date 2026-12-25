use actionlint_diagnostic::{Blocking, Diagnostic, Location};
use actionlint_project_model::{
    CallChainOutcome, DocumentOrigin, EvaluationPoint, OriginGuards, Project, ProjectDocument,
    call_chain_outcome, caller_establishes_the_failure, evaluation_point,
    outcome_through_the_origin_step,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RemoteFindingVisibility {
    #[default]
    OnlyFindingsThatFailTheRun,
    EveryFinding,
}

pub const REMOTE_FINDING_VISIBILITY_NAMES: &[&str] = &["failing", "all"];

impl RemoteFindingVisibility {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "failing" => Some(Self::OnlyFindingsThatFailTheRun),
            "all" => Some(Self::EveryFinding),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::OnlyFindingsThatFailTheRun => "failing",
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
/// text under the finding.
pub fn evaluation_point_of(project: &Project, diagnostic: &Diagnostic) -> Option<EvaluationPoint> {
    let rejection = diagnostic.github_rejection()?;
    let document = document_of(project, diagnostic.origin())?;
    Some(evaluation_point(
        document,
        diagnostic.origin().span,
        rejection,
    ))
}

/// GitHub skips a step or job whose `if` is constant false, and the run succeeds. A finding that
/// fails such a step or job when it runs never happens, also one that every call reaches only
/// through such a step or job. A finding at workflow load still does.
pub(crate) fn without_what_a_constant_false_condition_skips(
    project: &Project,
    diagnostic: Diagnostic,
) -> Option<Diagnostic> {
    let Some(point) = evaluation_point_of(project, &diagnostic) else {
        return Some(diagnostic);
    };
    let origin_guards = match point {
        EvaluationPoint::WorkflowLoad => return Some(diagnostic),
        EvaluationPoint::ActionLoadAtTheUsingStep => None,
        EvaluationPoint::StepRun => Some(OriginGuards::StepAndJob),
        EvaluationPoint::JobSetUp | EvaluationPoint::StepEnvironmentOrCondition => {
            Some(OriginGuards::JobOnly)
        }
    };
    let Some(document) = document_of(project, diagnostic.origin()) else {
        return Some(diagnostic);
    };
    let skipped = |chain: CallChainOutcome| {
        let outcome = match origin_guards {
            Some(guards) => outcome_through_the_origin_step(
                project,
                chain,
                document.id(),
                diagnostic.origin(),
                guards,
            ),
            None => chain,
        };
        outcome == CallChainOutcome::CallSkippedByConstantCondition
    };
    if skipped(CallChainOutcome::EveryCallInTheChainRuns) {
        return None;
    }
    let skipped_calls: Vec<Location> = diagnostic
        .reported_through()
        .iter()
        .copied()
        .filter(|call| {
            call_chain_outcome(project, *call, document.id(), point).is_some_and(skipped)
        })
        .collect();
    if !skipped_calls.is_empty() && skipped_calls.len() == diagnostic.reported_through().len() {
        return None;
    }
    Some(diagnostic.without_reported_through(&skipped_calls))
}

pub(crate) fn with_dependency_blocking(project: &Project, diagnostic: Diagnostic) -> Diagnostic {
    let Some(origin) = remote_origin(project, &diagnostic) else {
        return diagnostic;
    };
    let Some(point) = evaluation_point_of(project, &diagnostic) else {
        return diagnostic.with_blocking(Blocking::ReportedWithoutBlocking);
    };
    let established = diagnostic.reported_through().iter().any(|call| {
        call_chain_outcome(project, *call, origin.id(), point)
            .map(|outcome| {
                let guards = match point {
                    EvaluationPoint::WorkflowLoad | EvaluationPoint::ActionLoadAtTheUsingStep => {
                        return outcome;
                    }
                    EvaluationPoint::JobSetUp | EvaluationPoint::StepEnvironmentOrCondition => {
                        OriginGuards::JobOnly
                    }
                    EvaluationPoint::StepRun => OriginGuards::StepAndJob,
                };
                outcome_through_the_origin_step(
                    project,
                    outcome,
                    origin.id(),
                    diagnostic.origin(),
                    guards,
                )
            })
            .is_some_and(|outcome| caller_establishes_the_failure(point, outcome))
    });
    if established {
        diagnostic
    } else {
        diagnostic.with_blocking(Blocking::ReportedWithoutBlocking)
    }
}
