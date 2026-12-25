use std::collections::{BTreeSet, VecDeque};

use actionlint_diagnostic::Location;
use actionlint_github_actions_expressions::constant_condition_truth::ConditionTruth;
use actionlint_github_actions_expressions::constant_evaluation::{
    ConstantValue, evaluate_constant,
};
use actionlint_github_actions_expressions::runner_values::{
    RunnerExpressionValue, equals_ordinal_ignore_case,
};
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::{
    AliasUseSite, Condition, Document, Job, JobKind, Step, StepExecution, StepSequenceOwner,
    Templated, UsesReference, UsesSpecification, Workflow, step_sequences_of, steps_in_sequence,
};
use actionlint_workflow_documents::model_queries::{
    StaticCondition, calls_a_status_function_that_can_be_true_after_a_skipped_need,
    static_condition_with_known_references,
};

use crate::actions::ActionDeclaration;
use crate::documents::{DocumentId, DocumentOrigin};
use crate::evaluation_points::EvaluationPoint;
use crate::project::Project;
use crate::uses_sites::{InvocationKind, UsesResolution, UsesSite, UsesSiteId};
use crate::values_given_by_caller::ValuesGivenByCaller;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CallChainOutcome {
    EveryCallInTheChainRuns,
    FailureToleratedByContinueOnErrorOfStep,
    FailureToleratedByContinueOnErrorOfJob,
    CallDependsOnConditionDecidedAtRuntime,
    CallSkippedByConstantCondition,
}

impl CallChainOutcome {
    fn certainty_that_the_call_fails_the_run(self) -> u8 {
        match self {
            Self::EveryCallInTheChainRuns => 3,
            Self::CallDependsOnConditionDecidedAtRuntime => 2,
            Self::FailureToleratedByContinueOnErrorOfStep
            | Self::FailureToleratedByContinueOnErrorOfJob => 1,
            Self::CallSkippedByConstantCondition => 0,
        }
    }

    fn is_worse_than(self, other: Self) -> bool {
        self.certainty_that_the_call_fails_the_run() > other.certainty_that_the_call_fails_the_run()
    }

    fn followed_by(self, next: Self) -> Self {
        if self.is_worse_than(next) { next } else { self }
    }
}

/// A finding that GitHub reads at workflow load fails every run of its workflow. A finding at any
/// other evaluation point fails the run only when every call in the chain that reaches it runs.
pub fn caller_establishes_the_failure(point: EvaluationPoint, outcome: CallChainOutcome) -> bool {
    match (point, outcome) {
        (EvaluationPoint::WorkflowLoad, _) | (_, CallChainOutcome::EveryCallInTheChainRuns) => true,
        (
            EvaluationPoint::ActionLoadAtTheUsingStep
            | EvaluationPoint::JobSetUp
            | EvaluationPoint::StepEnvironmentOrCondition
            | EvaluationPoint::StepRun,
            CallChainOutcome::FailureToleratedByContinueOnErrorOfStep
            | CallChainOutcome::FailureToleratedByContinueOnErrorOfJob
            | CallChainOutcome::CallDependsOnConditionDecidedAtRuntime
            | CallChainOutcome::CallSkippedByConstantCondition,
        ) => false,
    }
}

/// The runner loads the manifest of a `$/` or remote action when it sets up the job, before any
/// step `if` runs, and the manifest of a `./` action when its step runs. A step that calls a `$/`
/// or remote action guards no load of a manifest in the chain behind it.
///
/// - [`ActionManager.cs`, lines 272 to 280][prepare-actions]
/// - [`ActionManifestManager.cs`, lines 504 to 507][load-manifest]
///
/// [prepare-actions]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/ActionManager.cs#L272-L280
/// [load-manifest]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/ActionManifestManager.cs#L504-L507
pub fn call_chain_outcome(
    project: &Project,
    call: &UsesSite<'_>,
    origin: DocumentId,
    point: EvaluationPoint,
) -> Option<CallChainOutcome> {
    let sites = project.uses_sites();
    CallWalk {
        project,
        sites: &sites,
        calls_that_a_finding_names: &[],
        point,
        deciding: ValuesThatDecideConditions::RunnerAndInputsOfTheCall,
    }
    .readings_behind(call, &|_| true)
    .into_iter()
    .filter(|reading| reading.document == origin)
    .map(|reading| reading.outcome)
    .max_by_key(|outcome| outcome.certainty_that_the_call_fails_the_run())
}

/// The values that decide a condition before a run. Every other value leaves it to the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValuesThatDecideConditions {
    ConstantsAlone,
    RunnerOfTheCall,
    RunnerAndInputsOfTheCall,
}

impl ValuesThatDecideConditions {
    fn among(self, values: ValuesGivenByCaller) -> ValuesGivenByCaller {
        match self {
            Self::ConstantsAlone => ValuesGivenByCaller::default(),
            Self::RunnerOfTheCall => values.without_inputs(),
            Self::RunnerAndInputsOfTheCall => values,
        }
    }
}

/// A finding in a file that calls reach. It names the calls that lead to it when the caller decides
/// whether the problem exists, such as a shell that one operating system lacks.
#[derive(Debug, Clone, Copy)]
pub struct FindingBehindCalls<'finding> {
    pub document: DocumentId,
    pub place: Location,
    pub point: EvaluationPoint,
    pub reported_through: &'finding [Location],
}

/// A call from which a chain of calls reaches a finding, with the outcome of that chain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CallThatReachesAFinding<'project> {
    pub site: UsesSite<'project>,
    pub outcome: CallChainOutcome,
}

/// The calls that stand at one place. Behind a YAML alias of a step, a list of steps or a job, each
/// call of the anchored value stands at the alias, and an alias inside an anchored value holds the
/// calls of every job that repeats that value.
pub fn calls_at(project: &Project, place: Location) -> Vec<UsesSite<'_>> {
    project
        .uses_sites()
        .into_iter()
        .filter(|site| {
            site.location.document.source() == place.source
                && site.specification.occurrence_span() == place.span
        })
        .collect()
}

/// The first of the calls at one place that reaches the finding with the worst effect on the run.
/// Its outcome goes through the conditions that guard the finding. The finding can be about one of
/// several jobs that hold the place, so the outcome is known only when those jobs agree.
pub fn call_that_reaches_a_finding<'project>(
    project: &'project Project,
    calls: &[UsesSite<'project>],
    finding: FindingBehindCalls<'_>,
    deciding: ValuesThatDecideConditions,
) -> Option<CallThatReachesAFinding<'project>> {
    let mut worst_of_each_job: Vec<(Option<Span>, CallThatReachesAFinding<'project>)> = Vec::new();
    for site in calls {
        let Some(outcome) = outcome_of_a_finding_behind_a_call(project, site, finding, deciding)
        else {
            continue;
        };
        let reaching = CallThatReachesAFinding {
            site: *site,
            outcome,
        };
        let job = calling_step_or_job(project, site)
            .and_then(CallingStepOrJob::job)
            .map(|job| job.job.id.span);
        match worst_of_each_job
            .iter_mut()
            .find(|(known, _)| *known == job)
        {
            Some((_, worst)) if outcome.is_worse_than(worst.outcome) => *worst = reaching,
            Some(_) => {}
            None => worst_of_each_job.push((job, reaching)),
        }
    }
    let outcome = outcome_that_every_holder_shares(
        worst_of_each_job
            .iter()
            .map(|(_, reaching)| reaching.outcome),
    )?;
    let worst = worst_of_each_job
        .into_iter()
        .map(|(_, reaching)| reaching)
        .reduce(|worst, next| {
            if next.outcome.is_worse_than(worst.outcome) {
                next
            } else {
                worst
            }
        })?;
    Some(CallThatReachesAFinding { outcome, ..worst })
}

fn outcome_of_a_finding_behind_a_call(
    project: &Project,
    call: &UsesSite<'_>,
    finding: FindingBehindCalls<'_>,
    deciding: ValuesThatDecideConditions,
) -> Option<CallChainOutcome> {
    let sites = project.uses_sites();
    let guards = OriginGuards::of_a_finding_at(finding.point);
    CallWalk {
        project,
        sites: &sites,
        calls_that_a_finding_names: finding.reported_through,
        point: finding.point,
        deciding,
    }
    .readings_behind(call, &|_| true)
    .into_iter()
    .filter(|reading| reading.document == finding.document)
    .map(|reading| match guards {
        Some(guards) => outcome_through_the_guards_of_a_finding(
            project,
            reading.outcome,
            finding.document,
            finding.place,
            guards,
            &reading.given,
            deciding,
        ),
        None => reading.outcome,
    })
    .max_by_key(|outcome| outcome.certainty_that_the_call_fails_the_run())
}

/// `None` without a holder.
fn outcome_that_every_holder_shares(
    outcomes: impl IntoIterator<Item = CallChainOutcome>,
) -> Option<CallChainOutcome> {
    outcomes.into_iter().reduce(|shared, next| {
        if shared == next {
            shared
        } else {
            CallChainOutcome::CallDependsOnConditionDecidedAtRuntime
        }
    })
}

/// The calls among `calls_in_a_file` that lead to a finding: the ones that it names, and every one
/// when it names none of them.
fn calls_that_lead_to_a_finding<'sites, 'project>(
    calls_in_a_file: Vec<&'sites UsesSite<'project>>,
    named: &[Location],
) -> Vec<&'sites UsesSite<'project>> {
    let is_named = |site: &UsesSite<'_>| {
        named.contains(&Location {
            source: site.location.document.source(),
            span: site.specification.occurrence_span(),
        })
    };
    if !calls_in_a_file.iter().any(|site| is_named(site)) {
        return calls_in_a_file;
    }
    calls_in_a_file
        .into_iter()
        .filter(|site| is_named(site))
        .collect()
}

/// The outcome of the calls in the project that lead to `file`, the best one of several. An event
/// starts a workflow with another trigger than `workflow_call`, and nothing is known about the
/// callers of a file that no call in the project reaches, so both count as running.
pub fn outcome_of_reaching_a_project_file(
    project: &Project,
    file: DocumentId,
    reported_through: &[Location],
    point: EvaluationPoint,
) -> CallChainOutcome {
    let sites = project.uses_sites();
    let mut outcomes = Vec::new();
    let mut visited = BTreeSet::new();
    let mut pending = vec![(file, CallChainOutcome::EveryCallInTheChainRuns)];
    while let Some((file, outcome)) = pending.pop() {
        if !visited.insert((file, outcome)) {
            continue;
        }
        let callers: Vec<&UsesSite<'_>> = sites
            .iter()
            .filter(|site| called_document(project, site) == Some(file))
            .filter(|site| {
                project
                    .document(site.id.document)
                    .is_some_and(|document| document.origin() == DocumentOrigin::ProjectFile)
            })
            .collect();
        let starts_without_a_call = project
            .document(file)
            .and_then(|document| document.workflow())
            .is_some_and(Workflow::starts_from_an_event_other_than_workflow_call);
        if starts_without_a_call || callers.is_empty() {
            outcomes.push(outcome);
            continue;
        }
        let callers = calls_that_lead_to_a_finding(callers, reported_through);
        pending.extend(callers.into_iter().map(|site| {
            let outcome_of_the_caller = outcome_of_call(
                project,
                site,
                point,
                &ValuesGivenByCaller::default(),
                ValuesThatDecideConditions::RunnerOfTheCall,
            );
            (site.id.document, outcome.followed_by(outcome_of_the_caller))
        }));
    }
    outcomes
        .into_iter()
        .max_by_key(|outcome| outcome.certainty_that_the_call_fails_the_run())
        .unwrap_or(CallChainOutcome::EveryCallInTheChainRuns)
}

/// A chain of calls that comes back to a file of its own fails the run. The runner loads the files
/// of the chain before a step runs and stops past nine nested composite actions, and GitHub rejects
/// a loop of workflow calls.
///
/// - [`ActionManager.cs`, lines 184 to 187][composite-depth]
///
/// [composite-depth]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Runner.Worker/ActionManager.cs#L184-L187
struct CallWalk<'walk, 'project> {
    project: &'project Project,
    sites: &'walk [UsesSite<'project>],
    calls_that_a_finding_names: &'walk [Location],
    point: EvaluationPoint,
    deciding: ValuesThatDecideConditions,
}

/// The number of calls behind one call can grow with a power of the number of files. Past this many
/// readings of one file, the walk reads it with unknown inputs.
const MOST_READINGS_OF_ONE_FILE_WITH_KNOWN_INPUTS: usize = 64;

/// A called file with the values that one chain of calls gives it, and the outcome of that chain.
#[derive(Debug, Clone, PartialEq)]
struct ReadingOfACalledFile {
    document: DocumentId,
    given: ValuesGivenByCaller,
    outcome: CallChainOutcome,
}

struct PendingCall<'project> {
    site: UsesSite<'project>,
    values_of_the_caller: ValuesGivenByCaller,
    outcome_of_the_calls_before: CallChainOutcome,
    files_on_the_chain: Vec<DocumentId>,
}

impl<'project> CallWalk<'_, 'project> {
    fn readings_behind(
        &self,
        entry: &UsesSite<'project>,
        continues_into: &dyn Fn(&UsesSite<'project>) -> bool,
    ) -> Vec<ReadingOfACalledFile> {
        let mut readings: Vec<ReadingOfACalledFile> = Vec::new();
        let mut pending = VecDeque::from([PendingCall {
            site: *entry,
            values_of_the_caller: ValuesGivenByCaller::default(),
            outcome_of_the_calls_before: CallChainOutcome::EveryCallInTheChainRuns,
            files_on_the_chain: Vec::new(),
        }]);
        while let Some(call) = pending.pop_front() {
            let Some(document) = called_document(self.project, &call.site)
                .filter(|target| !call.files_on_the_chain.contains(target))
            else {
                continue;
            };
            let given = values_given_by_call(
                self.project,
                &call.site,
                &call.values_of_the_caller,
                self.deciding,
            );
            let readings_of_the_file = readings
                .iter()
                .filter(|reading| reading.document == document)
                .count();
            let reading = ReadingOfACalledFile {
                document,
                given: if readings_of_the_file < MOST_READINGS_OF_ONE_FILE_WITH_KNOWN_INPUTS {
                    given
                } else {
                    given.without_inputs()
                },
                outcome: call
                    .outcome_of_the_calls_before
                    .followed_by(self.outcome_of(&call.site, &call.values_of_the_caller)),
            };
            if readings.contains(&reading) {
                continue;
            }
            let mut files_on_the_chain = call.files_on_the_chain;
            files_on_the_chain.push(document);
            pending.extend(
                calls_that_lead_to_a_finding(
                    self.calls_in(document).collect(),
                    self.calls_that_a_finding_names,
                )
                .into_iter()
                .filter(|site| continues_into(site))
                .map(|site| PendingCall {
                    site: *site,
                    values_of_the_caller: reading.given.clone(),
                    outcome_of_the_calls_before: reading.outcome,
                    files_on_the_chain: files_on_the_chain.clone(),
                }),
            );
            readings.push(reading);
        }
        readings
    }

    fn calls_in(&self, document: DocumentId) -> impl Iterator<Item = &UsesSite<'project>> {
        self.sites
            .iter()
            .filter(move |site| site.id.document == document)
    }

    fn outcome_of(
        &self,
        site: &UsesSite<'project>,
        values_of_the_caller: &ValuesGivenByCaller,
    ) -> CallChainOutcome {
        outcome_of_call(
            self.project,
            site,
            self.point,
            values_of_the_caller,
            self.deciding,
        )
    }
}

/// A file behind a call, once for each different set of values and each outcome with which the
/// calls reach it.
#[derive(Debug, Clone, PartialEq)]
pub struct FileBehindACall<'project> {
    pub document: DocumentId,
    pub outcome: CallChainOutcome,
    pub calls: Vec<CallInsideACalledFile<'project>>,
}

/// A call in a file that another call reaches, with the outcome of the calls that lead to it.
#[derive(Debug, Clone, PartialEq)]
pub struct CallInsideACalledFile<'project> {
    pub site: UsesSite<'project>,
    pub outcome: CallChainOutcome,
}

/// The file that `entry` calls and the files behind it, the nearest first. The walk goes on into
/// the file that a call reaches when `continues_into` says so.
pub fn files_behind_call<'project>(
    project: &'project Project,
    entry: UsesSiteId,
    continues_into: &dyn Fn(&UsesSite<'project>) -> bool,
) -> Vec<FileBehindACall<'project>> {
    let sites = project.uses_sites();
    let Some(entry) = sites.iter().find(|site| site.id == entry) else {
        return Vec::new();
    };
    let walk = CallWalk {
        project,
        sites: &sites,
        calls_that_a_finding_names: &[],
        point: EvaluationPoint::StepRun,
        deciding: ValuesThatDecideConditions::RunnerAndInputsOfTheCall,
    };
    walk.readings_behind(entry, continues_into)
        .into_iter()
        .map(|reading| FileBehindACall {
            document: reading.document,
            outcome: reading.outcome,
            calls: walk
                .calls_in(reading.document)
                .map(|site| CallInsideACalledFile {
                    site: *site,
                    outcome: reading
                        .outcome
                        .followed_by(walk.outcome_of(site, &reading.given)),
                })
                .collect(),
        })
        .collect()
}

fn values_given_by_call(
    project: &Project,
    site: &UsesSite<'_>,
    values_of_the_caller: &ValuesGivenByCaller,
    deciding: ValuesThatDecideConditions,
) -> ValuesGivenByCaller {
    let unknown = ValuesGivenByCaller::default();
    let (Some(caller), Some(target)) = (
        calling_step_or_job(project, site),
        called_document(project, site).and_then(|target| project.document(target)),
    ) else {
        return unknown;
    };
    let values_of_the_caller = caller.values_known_there(values_of_the_caller);
    deciding.among(match caller {
        CallingStepOrJob::Step { step, .. } => match (&step.execution, target.action_manifest()) {
            (StepExecution::UsesAction(uses), Some(manifest)) => {
                values_of_the_caller.given_to_an_action(uses.inputs.as_ref(), manifest)
            }
            _ => unknown,
        },
        CallingStepOrJob::Job(job) => match (&job.job.kind, target.workflow()) {
            (JobKind::ReusableWorkflowCall(call), Some(workflow)) => {
                values_of_the_caller.given_to_a_workflow(call.inputs.as_ref(), workflow)
            }
            _ => unknown,
        },
    })
}

/// The file in this project that a call reaches.
pub fn called_document(project: &Project, site: &UsesSite<'_>) -> Option<DocumentId> {
    match project.uses_resolution(site.id)? {
        UsesResolution::ReusableWorkflow(document) => Some(document),
        UsesResolution::Action(action) => match project.action(action)?.declaration {
            ActionDeclaration::ManifestFile { manifest } => Some(manifest),
            ActionDeclaration::DockerfileWithoutManifest { .. }
            | ActionDeclaration::ContainerImageInUses { .. } => None,
        },
        UsesResolution::LocalWorkflowFileMissing | UsesResolution::DependsOnCallerCheckout => None,
    }
}

fn condition_truth(condition: Option<&Condition>, values: &ValuesGivenByCaller) -> ConditionTruth {
    match static_condition_with_known_references(condition, &|path| values.known_value(path)) {
        StaticCondition::Absent | StaticCondition::ConstantTrue => ConditionTruth::AlwaysTrue,
        StaticCondition::ConstantFalse => ConditionTruth::AlwaysFalse,
        StaticCondition::DependsOnRuntime => ConditionTruth::DecidedAtRuntime,
    }
}

/// The runner reads a `continue-on-error` expression result that is no boolean as false.
fn continue_on_error_truth(continue_on_error: Option<&Templated<bool>>) -> ConditionTruth {
    match continue_on_error {
        None => ConditionTruth::AlwaysFalse,
        Some(Templated::Literal(value)) if value.value => ConditionTruth::AlwaysTrue,
        Some(Templated::Literal(_)) => ConditionTruth::AlwaysFalse,
        Some(Templated::SingleExpression(expression)) if !expression.syntax_errors.is_empty() => {
            ConditionTruth::DecidedAtRuntime
        }
        Some(Templated::SingleExpression(expression)) => {
            match evaluate_constant(&expression.expression) {
                ConstantValue::Known(RunnerExpressionValue::Boolean(true)) => {
                    ConditionTruth::AlwaysTrue
                }
                ConstantValue::Known(_) => ConditionTruth::AlwaysFalse,
                ConstantValue::DependsOnRuntime => ConditionTruth::DecidedAtRuntime,
            }
        }
        Some(Templated::Interpolated(_)) => ConditionTruth::DecidedAtRuntime,
    }
}

struct CallConditions<'project> {
    step_condition: Option<&'project Condition>,
    step_continue_on_error: Option<&'project Templated<bool>>,
    job: Option<JobInItsWorkflow<'project>>,
}

#[derive(Clone, Copy)]
struct JobInItsWorkflow<'project> {
    document: DocumentId,
    workflow: &'project Workflow,
    job: &'project Job,
}

impl<'project> JobInItsWorkflow<'project> {
    /// Each needed job, and `None` for a name that no job of the workflow has.
    fn needed_jobs(self) -> impl Iterator<Item = Option<Self>> {
        let needs = self.job.needs.iter().flat_map(|needs| &needs.job_ids);
        needs.map(move |name| {
            let job = self
                .workflow
                .jobs
                .iter()
                .flat_map(|jobs| &jobs.jobs)
                .find(|job| equals_ordinal_ignore_case(&job.id.value, &name.value))?;
            Some(Self { job, ..self })
        })
    }

    /// The jobs of the workflow that the job calls, and `None` when that workflow is unknown.
    fn jobs_of_the_called_workflow(self, project: &'project Project) -> Option<Vec<Self>> {
        let JobKind::ReusableWorkflowCall(call) = &self.job.kind else {
            return Some(Vec::new());
        };
        let site = UsesSiteId::job(self.document, call.uses.as_ref()?);
        let UsesResolution::ReusableWorkflow(document) = project.uses_resolution(site)? else {
            return None;
        };
        let workflow = project.document(document)?.workflow()?;
        let jobs = workflow.jobs.iter().flat_map(|jobs| &jobs.jobs);
        Some(
            jobs.map(|job| Self {
                document,
                workflow,
                job,
            })
            .collect(),
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum EffectOfASkippedNeed {
    SkipsTheJob,
    CanSkipTheJob,
}

/// Whether GitHub runs a job of a workflow that runs.
///
/// GitHub skips a job after a skipped need, with `success()` as its `if` and without one:
/// [run 51732406241][skipped-need]. `always()`, `failure()` and `cancelled()` replace that check.
///
/// A skip reaches [every job in the chain of needs][needs]. No run shows what it does past a job
/// with `always()` that ran after it, or when a workflow that a needed job calls skips a job of its
/// own.
///
/// [skipped-need]: https://github.com/kjanat/action-ref-lab/actions/runs/51732406241
/// [needs]: https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#jobsjob_idneeds
fn truth_that_a_job_runs(
    project: &Project,
    job: JobInItsWorkflow<'_>,
    values: &ValuesGivenByCaller,
) -> ConditionTruth {
    let ignores_a_skipped_need = |job: &Job| {
        job.condition
            .as_ref()
            .is_some_and(calls_a_status_function_that_can_be_true_after_a_skipped_need)
    };
    let own_truth = condition_truth(job.job.condition.as_ref(), values);
    if own_truth == ConditionTruth::AlwaysFalse || ignores_a_skipped_need(job.job) {
        return own_truth;
    }
    let mut truth = own_truth;
    let mut visited = BTreeSet::new();
    let mut pending: Vec<(Option<JobInItsWorkflow<'_>>, EffectOfASkippedNeed)> = job
        .needed_jobs()
        .map(|needed| (needed, EffectOfASkippedNeed::SkipsTheJob))
        .collect();
    while let Some((needed, effect)) = pending.pop() {
        let Some(needed) = needed else {
            truth = ConditionTruth::DecidedAtRuntime;
            continue;
        };
        if !visited.insert((needed.document, needed.job.span, effect)) {
            continue;
        }
        let truth_of_the_need = if needed.document == job.document {
            condition_truth(needed.job.condition.as_ref(), values)
        } else {
            condition_truth(
                needed.job.condition.as_ref(),
                &ValuesGivenByCaller::default(),
            )
        };
        match (truth_of_the_need, effect) {
            (ConditionTruth::AlwaysTrue, _) => {}
            (ConditionTruth::AlwaysFalse, EffectOfASkippedNeed::SkipsTheJob) => {
                return ConditionTruth::AlwaysFalse;
            }
            (ConditionTruth::AlwaysFalse, EffectOfASkippedNeed::CanSkipTheJob)
            | (ConditionTruth::DecidedAtRuntime, _) => truth = ConditionTruth::DecidedAtRuntime,
        }
        let effect_of_its_needs = if ignores_a_skipped_need(needed.job) {
            EffectOfASkippedNeed::CanSkipTheJob
        } else {
            effect
        };
        pending.extend(
            needed
                .needed_jobs()
                .map(|further| (further, effect_of_its_needs)),
        );
        match needed.jobs_of_the_called_workflow(project) {
            Some(jobs) => pending.extend(
                jobs.into_iter()
                    .map(|job| (Some(job), EffectOfASkippedNeed::CanSkipTheJob)),
            ),
            None => truth = ConditionTruth::DecidedAtRuntime,
        }
    }
    truth
}

#[derive(Clone, Copy)]
enum CallingStepOrJob<'project> {
    Step {
        step: &'project Step,
        job: Option<JobInItsWorkflow<'project>>,
    },
    Job(JobInItsWorkflow<'project>),
}

impl<'project> CallingStepOrJob<'project> {
    fn conditions(self) -> CallConditions<'project> {
        match self {
            Self::Step { step, job } => CallConditions {
                step_condition: step_condition(step),
                step_continue_on_error: step.continue_on_error.as_ref(),
                job,
            },
            Self::Job(job) => CallConditions {
                step_condition: None,
                step_continue_on_error: None,
                job: Some(job),
            },
        }
    }

    fn job(self) -> Option<JobInItsWorkflow<'project>> {
        match self {
            Self::Step { job, .. } => job,
            Self::Job(job) => Some(job),
        }
    }

    fn values_known_there(self, given_to_the_file: &ValuesGivenByCaller) -> ValuesGivenByCaller {
        let values = given_to_the_file.clone();
        match self {
            Self::Step { job: Some(job), .. } => values.on_the_runner_of(job.job),
            Self::Step { job: None, .. } | Self::Job(_) => values,
        }
    }
}

/// A step behind a YAML alias has the span of its anchor, so only the index of its `uses` tells the
/// jobs apart that repeat it.
fn calling_step_or_job<'project>(
    project: &'project Project,
    site: &UsesSite<'_>,
) -> Option<CallingStepOrJob<'project>> {
    let document = site.id.document;
    let is_the_call = |uses: Option<&UsesSpecification>| {
        uses.is_some_and(|uses| uses.occurrence == site.id.occurrence)
    };
    match site.id.invocation {
        InvocationKind::StepCallsAction => {
            let model = project.document(document)?.model()?;
            step_sequences_of(model).into_iter().find_map(|sequence| {
                let step =
                    steps_in_sequence(sequence.items).into_iter().find(|step| {
                        match &step.execution {
                            StepExecution::UsesAction(uses) => is_the_call(uses.uses.as_ref()),
                            StepExecution::RunScript(_)
                            | StepExecution::WaitForBackgroundSteps(_)
                            | StepExecution::WaitForAllBackgroundSteps(_)
                            | StepExecution::CancelBackgroundStep(_)
                            | StepExecution::Ambiguous(_)
                            | StepExecution::Undetermined => false,
                        }
                    })?;
                Some(CallingStepOrJob::Step {
                    step,
                    job: job_of_a_step_sequence(document, sequence.owner),
                })
            })
        }
        InvocationKind::JobCallsReusableWorkflow => {
            let workflow = project.document(document)?.workflow()?;
            let job = workflow
                .jobs
                .iter()
                .flat_map(|jobs| &jobs.jobs)
                .find(|job| match &job.kind {
                    JobKind::ReusableWorkflowCall(call) => is_the_call(call.uses.as_ref()),
                    JobKind::StepRunning(_) => false,
                })?;
            Some(CallingStepOrJob::Job(JobInItsWorkflow {
                document,
                workflow,
                job,
            }))
        }
    }
}

fn job_of_a_step_sequence(
    document: DocumentId,
    owner: StepSequenceOwner<'_>,
) -> Option<JobInItsWorkflow<'_>> {
    match owner {
        StepSequenceOwner::Job { workflow, job } => Some(JobInItsWorkflow {
            document,
            workflow,
            job,
        }),
        StepSequenceOwner::CompositeAction { .. } => None,
    }
}

fn outcome_of_call(
    project: &Project,
    site: &UsesSite<'_>,
    point: EvaluationPoint,
    values_of_the_caller: &ValuesGivenByCaller,
    deciding: ValuesThatDecideConditions,
) -> CallChainOutcome {
    let Some(caller) = calling_step_or_job(project, site) else {
        return CallChainOutcome::CallDependsOnConditionDecidedAtRuntime;
    };
    let mut conditions = caller.conditions();
    let loaded_at_job_set_up = matches!(
        site.specification.reference,
        UsesReference::Repository(_) | UsesReference::SelfRepository { .. }
    );
    if point == EvaluationPoint::ActionLoadAtTheUsingStep && loaded_at_job_set_up {
        conditions.step_condition = None;
        conditions.step_continue_on_error = None;
    }
    outcome_of_conditions(
        project,
        &conditions,
        &deciding.among(caller.values_known_there(values_of_the_caller)),
    )
}

fn step_condition(step: &Step) -> Option<&Condition> {
    match &step.execution {
        StepExecution::UsesAction(uses) => uses.condition.as_ref(),
        StepExecution::RunScript(run) => run.condition.as_ref(),
        StepExecution::WaitForBackgroundSteps(_)
        | StepExecution::WaitForAllBackgroundSteps(_)
        | StepExecution::CancelBackgroundStep(_)
        | StepExecution::Ambiguous(_)
        | StepExecution::Undetermined => None,
    }
}

/// Which conditions of the code that holds a finding decide whether its failure happens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OriginGuards {
    StepAndJob,
    JobOnly,
}

impl OriginGuards {
    /// No condition guards a finding that GitHub reads when it loads the file.
    pub fn of_a_finding_at(point: EvaluationPoint) -> Option<Self> {
        match point {
            EvaluationPoint::WorkflowLoad | EvaluationPoint::ActionLoadAtTheUsingStep => None,
            EvaluationPoint::JobSetUp | EvaluationPoint::StepEnvironmentOrCondition => {
                Some(Self::JobOnly)
            }
            EvaluationPoint::StepRun => Some(Self::StepAndJob),
        }
    }
}

fn aliases_that_repeat(
    place: Span,
    alias_uses: &[AliasUseSite],
) -> impl Iterator<Item = &AliasUseSite> {
    alias_uses
        .iter()
        .filter(move |alias_use| alias_use.anchored_node.contains_span(place))
}

fn holds_outside_its_steps(job: &Job, workflow: &Workflow, place: Span) -> bool {
    let steps = StepSequenceOwner::Job { workflow, job }
        .step_sequence()
        .map(|sequence| steps_in_sequence(sequence.items))
        .unwrap_or_default();
    let is_in_a_step = |span| steps.iter().any(|step| step.span.contains_span(span));
    !is_in_a_step(place)
        && (job.span.contains_span(place)
            || aliases_that_repeat(place, &job.alias_uses)
                .any(|alias_use| !is_in_a_step(alias_use.alias)))
}

/// The outcome of a call chain through the step or job that holds the finding. Several steps or
/// jobs hold a place that a YAML alias repeats, and the finding can be about one of them, so the
/// outcome is known only when they agree.
///
/// The runner evaluates the `env` of a step before its `if` and fails the step on an error
/// there without applying its `continue-on-error`. An error while it evaluates the `if` fails the
/// step the same way. Only the job guards a finding whose evaluation point is a step `env` or `if`.
/// The runner evaluates the `if` of a job whatever it yields, so nothing guards a finding in it.
/// A finding in the workflow `env` or `defaults` fails the run when any job of the workflow that
/// runs steps runs. A job that calls a reusable workflow passes it no `env`. No condition guards a
/// finding at any other place outside every job.
///
/// - [`StepsRunner.cs`, lines 113 to 135][steps-runner]
/// - [`StepsRunner.cs`, lines 217 to 242][steps-runner-condition]
/// - [`CompositeActionHandler.cs`, line 293][composite-action-handler]
///
/// [steps-runner]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/StepsRunner.cs#L113-L135
/// [steps-runner-condition]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/StepsRunner.cs#L217-L242
/// [composite-action-handler]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/Handlers/CompositeActionHandler.cs#L293
pub fn outcome_through_the_origin_step(
    project: &Project,
    chain: CallChainOutcome,
    origin_document: DocumentId,
    origin: Location,
    guards: OriginGuards,
    deciding: ValuesThatDecideConditions,
) -> CallChainOutcome {
    outcome_through_the_guards_of_a_finding(
        project,
        chain,
        origin_document,
        origin,
        guards,
        &ValuesGivenByCaller::default(),
        deciding,
    )
}

fn outcome_through_the_guards_of_a_finding(
    project: &Project,
    chain: CallChainOutcome,
    origin_document: DocumentId,
    origin: Location,
    guards: OriginGuards,
    given: &ValuesGivenByCaller,
    deciding: ValuesThatDecideConditions,
) -> CallChainOutcome {
    let on_the_runner_of = |job: Option<JobInItsWorkflow<'_>>| {
        deciding.among(match job {
            Some(job) => given.clone().on_the_runner_of(job.job),
            None => given.clone(),
        })
    };
    let Some(model) = project
        .document(origin_document)
        .and_then(|document| document.model())
    else {
        return chain;
    };
    let holding_steps = step_sequences_of(model).into_iter().flat_map(|sequence| {
        let job = job_of_a_step_sequence(origin_document, sequence.owner);
        steps_in_sequence(sequence.items)
            .into_iter()
            .filter(|step| {
                step.span.contains_span(origin.span)
                    || aliases_that_repeat(origin.span, &step.alias_uses)
                        .next()
                        .is_some()
            })
            .map(move |step| match guards {
                OriginGuards::StepAndJob => CallConditions {
                    step_condition: step_condition(step),
                    step_continue_on_error: step.continue_on_error.as_ref(),
                    job,
                },
                OriginGuards::JobOnly => CallConditions {
                    step_condition: None,
                    step_continue_on_error: None,
                    job,
                },
            })
    });
    let workflow = match model {
        Document::WorkflowFile(workflow) => Some(workflow),
        Document::ActionManifestFile(_) => None,
    };
    let holding_jobs = workflow.into_iter().flat_map(|workflow| {
        let jobs = workflow.jobs.iter().flat_map(|jobs| &jobs.jobs);
        jobs.filter(|job| holds_outside_its_steps(job, workflow, origin.span))
            .map(move |job| CallConditions {
                step_condition: None,
                step_continue_on_error: None,
                job: (!job
                    .condition
                    .as_ref()
                    .is_some_and(|condition| condition.span().contains_span(origin.span)))
                .then_some(JobInItsWorkflow {
                    document: origin_document,
                    workflow,
                    job,
                }),
            })
    });
    let shared_by_steps_and_jobs =
        outcome_that_every_holder_shares(holding_steps.chain(holding_jobs).map(|conditions| {
            outcome_of_conditions(project, &conditions, &on_the_runner_of(conditions.job))
        }));
    if let Some(outcome) = shared_by_steps_and_jobs {
        return chain.followed_by(outcome);
    }
    let Some(workflow) = workflow else {
        return chain;
    };
    let read_by_the_jobs_that_run_steps = [
        workflow.environment_variables.as_ref().map(Templated::span),
        workflow.defaults.as_ref().map(|defaults| defaults.span),
    ]
    .into_iter()
    .flatten()
    .any(|place| place.contains_span(origin.span));
    if !read_by_the_jobs_that_run_steps {
        return chain;
    }
    workflow
        .jobs
        .iter()
        .flat_map(|jobs| &jobs.jobs)
        .filter(|job| matches!(job.kind, JobKind::StepRunning(_)))
        .map(|job| {
            outcome_of_conditions(
                project,
                &CallConditions {
                    step_condition: None,
                    step_continue_on_error: None,
                    job: Some(JobInItsWorkflow {
                        document: origin_document,
                        workflow,
                        job,
                    }),
                },
                given,
            )
        })
        .max_by_key(|outcome| outcome.certainty_that_the_call_fails_the_run())
        .map_or(
            CallChainOutcome::CallSkippedByConstantCondition,
            |outcome| chain.followed_by(outcome),
        )
}

fn outcome_of_conditions(
    project: &Project,
    conditions: &CallConditions<'_>,
    values: &ValuesGivenByCaller,
) -> CallChainOutcome {
    let job_continue_on_error = conditions.job.and_then(|job| match &job.job.kind {
        JobKind::StepRunning(step_running) => step_running.continue_on_error.as_ref(),
        JobKind::ReusableWorkflowCall(_) => None,
    });
    let condition_truths = [
        condition_truth(conditions.step_condition, values),
        conditions.job.map_or(ConditionTruth::AlwaysTrue, |job| {
            truth_that_a_job_runs(project, job, values)
        }),
    ];
    if condition_truths.contains(&ConditionTruth::AlwaysFalse) {
        return CallChainOutcome::CallSkippedByConstantCondition;
    }
    let tolerated_by_the_step = continue_on_error_truth(conditions.step_continue_on_error);
    let tolerated_by_the_job = continue_on_error_truth(job_continue_on_error);
    if tolerated_by_the_step == ConditionTruth::AlwaysTrue {
        CallChainOutcome::FailureToleratedByContinueOnErrorOfStep
    } else if tolerated_by_the_job == ConditionTruth::AlwaysTrue {
        CallChainOutcome::FailureToleratedByContinueOnErrorOfJob
    } else if condition_truths
        .into_iter()
        .chain([tolerated_by_the_step, tolerated_by_the_job])
        .any(|truth| truth == ConditionTruth::DecidedAtRuntime)
    {
        CallChainOutcome::CallDependsOnConditionDecidedAtRuntime
    } else {
        CallChainOutcome::EveryCallInTheChainRuns
    }
}
