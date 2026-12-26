use std::cell::OnceCell;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::HashSet;
use std::collections::VecDeque;
use std::rc::Rc;

use actionlint_diagnostic::Location;
use actionlint_github_actions_expressions::constant_condition_truth::ConditionTruth;
use actionlint_github_actions_expressions::constant_evaluation::ConstantValue;
use actionlint_github_actions_expressions::constant_evaluation::evaluate_constant;
use actionlint_github_actions_expressions::runner_values::RunnerExpressionValue;
use actionlint_source_text::Span;
use actionlint_source_text::ValuesByKey;
use actionlint_workflow_documents::model::Condition;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::UsesReference;
use actionlint_workflow_documents::model::Workflow;

use crate::actions::ActionDeclaration;
use crate::documents::DocumentId;
use crate::documents::DocumentOrigin;
use crate::documents::ProjectDocument;
use crate::evaluation_points::EvaluationPoint;
use crate::project::Project;
use crate::readings_by_key::ReadingsByKey;
use crate::step_sites::StepSite;
use crate::uses_sites::InvocationKind;
use crate::uses_sites::UsesResolution;
use crate::uses_sites::UsesSite;
use crate::uses_sites::UsesSiteId;
use crate::uses_sites::uses_sites_of;
use crate::values_given_by_caller::ValuesGivenByCaller;
use crate::which_jobs_run::JobInItsWorkflow;
use crate::which_jobs_run::condition_truth;
use crate::which_jobs_run::jobs_in_their_workflow;
use crate::which_jobs_run::truth_that_each_job_runs;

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

/// The values that decide a condition before a run. Every other value leaves it to the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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

/// The calls that a finding names, or none of them.
#[derive(Debug, PartialEq, Eq)]
struct NamedCalls {
    /// Two lists of calls are the same list when their numbers are equal.
    number: usize,
    places: HashSet<Location>,
}

/// A finding in a file that calls reach. It names the calls that lead to it when the caller decides
/// whether the problem exists, such as a shell that one operating system lacks.
#[derive(Debug, Clone)]
pub struct FindingBehindCalls {
    document: DocumentId,
    place: Location,
    point: EvaluationPoint,
    named_calls: Rc<NamedCalls>,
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
        .documents()
        .iter()
        .find(|document| document.id().source() == place.source)
        .map(|document| document.uses_sites_standing_at(place.span))
        .unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct WalkFromACall {
    entry: UsesSiteId,
    point: EvaluationPoint,
    deciding: ValuesThatDecideConditions,
    number_of_the_named_calls: usize,
}

/// The jobs of one workflow, read with the values that one kind of call gives it.
struct JobsReadWithValues {
    values: ValuesGivenByCaller,
    truth_that_each_runs: HashMap<Span, ConditionTruth>,
    best_outcome_of_the_jobs_that_run_steps: OnceCell<Option<CallChainOutcome>>,
}

/// Tells what the calls of a project do to the findings behind them.
///
/// Many findings of a file stand behind the same calls and jobs, so it reads each chain of calls
/// and the jobs of each workflow once.
pub struct CallChains<'project> {
    project: &'project Project,
    calls_of_project_files: OnceCell<ValuesByKey<DocumentId, UsesSite<'project>>>,
    named_calls: RefCell<HashMap<Vec<Location>, Rc<NamedCalls>>>,
    readings: ReadingsByKey<WalkFromACall, Vec<ReadingOfACalledFile>>,
    jobs: RefCell<HashMap<DocumentId, Vec<Rc<JobsReadWithValues>>>>,
}

impl<'project> CallChains<'project> {
    pub fn new(project: &'project Project) -> Self {
        Self {
            project,
            calls_of_project_files: OnceCell::new(),
            named_calls: RefCell::default(),
            readings: ReadingsByKey::default(),
            jobs: RefCell::default(),
        }
    }

    pub fn project(&self) -> &'project Project {
        self.project
    }

    fn named_calls(&self, places: &[Location]) -> Rc<NamedCalls> {
        if let Some(known) = self.named_calls.borrow().get(places) {
            return Rc::clone(known);
        }
        let mut lists = self.named_calls.borrow_mut();
        let named = Rc::new(NamedCalls {
            number: lists.len(),
            places: places.iter().copied().collect(),
        });
        lists.insert(places.to_vec(), Rc::clone(&named));
        named
    }

    /// The finding at `place` of `document`, which names the calls at `reported_through`.
    pub fn finding_behind_calls(
        &self,
        document: DocumentId,
        place: Location,
        point: EvaluationPoint,
        reported_through: &[Location],
    ) -> FindingBehindCalls {
        FindingBehindCalls {
            document,
            place,
            point,
            named_calls: self.named_calls(reported_through),
        }
    }

    fn readings_behind(
        &self,
        entry: &UsesSite<'project>,
        point: EvaluationPoint,
        named_calls: &NamedCalls,
        deciding: ValuesThatDecideConditions,
    ) -> Rc<Vec<ReadingOfACalledFile>> {
        let key = WalkFromACall {
            entry: entry.id,
            point,
            deciding,
            number_of_the_named_calls: named_calls.number,
        };
        self.readings.get_or_read(key, || {
            let walk = CallWalk {
                chains: self,
                named_calls,
                point,
                deciding,
            };
            walk.readings_behind(entry, &|_| true)
        })
    }

    fn jobs_read_with(
        &self,
        document: &'project ProjectDocument,
        values: &ValuesGivenByCaller,
    ) -> Rc<JobsReadWithValues> {
        let known = self.jobs.borrow().get(&document.id()).and_then(|readings| {
            readings
                .iter()
                .find(|reading| reading.values == *values)
                .map(Rc::clone)
        });
        if let Some(known) = known {
            return known;
        }
        let reading = Rc::new(JobsReadWithValues {
            values: values.clone(),
            truth_that_each_runs: truth_that_each_job_runs(self.project, document, values),
            best_outcome_of_the_jobs_that_run_steps: OnceCell::new(),
        });
        self.jobs
            .borrow_mut()
            .entry(document.id())
            .or_default()
            .push(Rc::clone(&reading));
        reading
    }

    fn truth_that_a_job_runs(
        &self,
        job: JobInItsWorkflow<'project>,
        values: &ValuesGivenByCaller,
    ) -> ConditionTruth {
        self.jobs_read_with(job.document, values)
            .truth_that_each_runs
            .get(&job.job.id.span)
            .copied()
            .unwrap_or(ConditionTruth::DecidedAtRuntime)
    }

    fn calls_of_project_files_to(&self, file: DocumentId) -> &[UsesSite<'project>] {
        self.calls_of_project_files
            .get_or_init(|| {
                self.project
                    .documents()
                    .iter()
                    .filter(|document| document.origin() == DocumentOrigin::ProjectFile)
                    .flat_map(uses_sites_of)
                    .filter_map(|site| Some((called_document(self.project, &site)?, site)))
                    .collect()
            })
            .all(&file)
    }

    /// The runner loads the manifest of a `$/` or remote action when it sets up the job, before any
    /// step `if` runs, and the manifest of a `./` action when its step runs. A step that calls a
    /// `$/` or remote action guards no load of a manifest in the chain behind it.
    ///
    /// - [`ActionManager.cs`, lines 272 to 280][prepare-actions]
    /// - [`ActionManifestManager.cs`, lines 504 to 507][load-manifest]
    ///
    /// [prepare-actions]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/ActionManager.cs#L272-L280
    /// [load-manifest]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/ActionManifestManager.cs#L504-L507
    pub fn call_chain_outcome(
        &self,
        call: &UsesSite<'project>,
        origin: DocumentId,
        point: EvaluationPoint,
    ) -> Option<CallChainOutcome> {
        self.readings_behind(
            call,
            point,
            &self.named_calls(&[]),
            ValuesThatDecideConditions::RunnerAndInputsOfTheCall,
        )
        .iter()
        .filter(|reading| reading.document == origin)
        .map(|reading| reading.outcome)
        .max_by_key(|outcome| outcome.certainty_that_the_call_fails_the_run())
    }

    /// The first of the calls at one place that reaches the finding with the worst effect on the
    /// run. Its outcome goes through the conditions that guard the finding. The finding can be
    /// about one of several jobs that hold the place, so the outcome is known only when those jobs
    /// agree.
    pub fn call_that_reaches_a_finding(
        &self,
        calls: &[UsesSite<'project>],
        finding: &FindingBehindCalls,
        deciding: ValuesThatDecideConditions,
    ) -> Option<CallThatReachesAFinding<'project>> {
        let mut worst_of_each_job: Vec<CallThatReachesAFinding<'project>> = Vec::new();
        let mut positions_of_jobs: HashMap<Option<Span>, usize> = HashMap::new();
        for site in calls {
            let Some(outcome) = self.outcome_of_a_finding_behind_a_call(site, finding, deciding)
            else {
                continue;
            };
            let reaching = CallThatReachesAFinding {
                site: *site,
                outcome,
            };
            let job = calling_step_or_job(self.project, site)
                .and_then(CallingStepOrJob::job)
                .map(|job| job.job.id.span);
            let position = *positions_of_jobs
                .entry(job)
                .or_insert(worst_of_each_job.len());
            match worst_of_each_job.get_mut(position) {
                Some(worst) if outcome.is_worse_than(worst.outcome) => *worst = reaching,
                Some(_) => {}
                None => worst_of_each_job.push(reaching),
            }
        }
        let outcome = outcome_that_every_holder_shares(
            worst_of_each_job.iter().map(|reaching| reaching.outcome),
        )?;
        let worst = worst_of_each_job.into_iter().reduce(|worst, next| {
            if next.outcome.is_worse_than(worst.outcome) {
                next
            } else {
                worst
            }
        })?;
        Some(CallThatReachesAFinding { outcome, ..worst })
    }

    fn outcome_of_a_finding_behind_a_call(
        &self,
        call: &UsesSite<'project>,
        finding: &FindingBehindCalls,
        deciding: ValuesThatDecideConditions,
    ) -> Option<CallChainOutcome> {
        let guards = OriginGuards::of_a_finding_at(finding.point);
        self.readings_behind(call, finding.point, &finding.named_calls, deciding)
            .iter()
            .filter(|reading| reading.document == finding.document)
            .map(|reading| match guards {
                Some(guards) => self.outcome_through_the_guards_of_a_finding(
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

    /// The outcome of the calls in the project that lead to `file`, the best one of several. The
    /// finding names the calls that count. An event starts a workflow with another trigger than
    /// `workflow_call`, and nothing is known about the callers of a file that no call in the
    /// project reaches, so both count as running.
    pub fn outcome_of_reaching_a_project_file(
        &self,
        file: DocumentId,
        finding: &FindingBehindCalls,
    ) -> CallChainOutcome {
        let mut outcomes = Vec::new();
        let mut visited = BTreeSet::new();
        let mut pending = vec![(file, CallChainOutcome::EveryCallInTheChainRuns)];
        while let Some((file, outcome)) = pending.pop() {
            if !visited.insert((file, outcome)) {
                continue;
            }
            let starts_without_a_call = self
                .project
                .document(file)
                .and_then(|document| document.workflow())
                .is_some_and(Workflow::starts_from_an_event_other_than_workflow_call);
            let callers = self.calls_of_project_files_to(file);
            if starts_without_a_call || callers.is_empty() {
                outcomes.push(outcome);
                continue;
            }
            let callers = calls_that_lead_to_a_finding(callers, &finding.named_calls);
            pending.extend(callers.into_iter().map(|site| {
                let outcome_of_the_caller = self.outcome_of_call(
                    &site,
                    finding.point,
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

    /// The file that `entry` calls and the files behind it, the nearest first. The walk goes on
    /// into the file that a call reaches when `continues_into` says so.
    pub fn files_behind_call(
        &self,
        entry: UsesSiteId,
        continues_into: &dyn Fn(&UsesSite<'project>) -> bool,
    ) -> Vec<FileBehindACall<'project>> {
        let Some(entry) = self.project.uses_site(entry) else {
            return Vec::new();
        };
        let named_calls = self.named_calls(&[]);
        let walk = CallWalk {
            chains: self,
            named_calls: &named_calls,
            point: EvaluationPoint::StepRun,
            deciding: ValuesThatDecideConditions::RunnerAndInputsOfTheCall,
        };
        walk.readings_behind(&entry, continues_into)
            .into_iter()
            .map(|reading| FileBehindACall {
                document: reading.document,
                outcome: reading.outcome,
                calls: walk
                    .calls_in(reading.document)
                    .into_iter()
                    .map(|site| CallInsideACalledFile {
                        site,
                        outcome: reading
                            .outcome
                            .followed_by(walk.outcome_of(&site, &reading.given)),
                    })
                    .collect(),
            })
            .collect()
    }

    fn outcome_of_call(
        &self,
        site: &UsesSite<'project>,
        point: EvaluationPoint,
        values_of_the_caller: &ValuesGivenByCaller,
        deciding: ValuesThatDecideConditions,
    ) -> CallChainOutcome {
        let Some(caller) = calling_step_or_job(self.project, site) else {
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
        self.outcome_of_conditions(
            &conditions,
            &deciding.among(caller.values_known_there(values_of_the_caller)),
        )
    }

    /// The outcome of a call chain through the step or job that holds the finding. Several steps or
    /// jobs hold a place that a YAML alias repeats, and the finding can be about one of them, so
    /// the outcome is known only when they agree.
    ///
    /// The runner evaluates the `env` of a step before its `if` and fails the step on an error
    /// there without applying its `continue-on-error`. An error while it evaluates the `if` fails
    /// the step the same way. Only the job guards a finding whose evaluation point is a step `env`
    /// or `if`. The runner evaluates the `if` of a job whatever it yields, so nothing guards a
    /// finding in it. A finding in the workflow `env` or `defaults` fails the run when any job of
    /// the workflow that runs steps runs. A job that calls a reusable workflow passes it no `env`.
    /// No condition guards a finding at any other place outside every job.
    ///
    /// - [`StepsRunner.cs`, lines 113 to 135][steps-runner]
    /// - [`StepsRunner.cs`, lines 217 to 242][steps-runner-condition]
    /// - [`CompositeActionHandler.cs`, line 293][composite-action-handler]
    ///
    /// [steps-runner]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/StepsRunner.cs#L113-L135
    /// [steps-runner-condition]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/StepsRunner.cs#L217-L242
    /// [composite-action-handler]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/Handlers/CompositeActionHandler.cs#L293
    pub fn outcome_through_the_origin_step(
        &self,
        chain: CallChainOutcome,
        origin_document: DocumentId,
        origin: Location,
        guards: OriginGuards,
        deciding: ValuesThatDecideConditions,
    ) -> CallChainOutcome {
        self.outcome_through_the_guards_of_a_finding(
            chain,
            origin_document,
            origin,
            guards,
            &ValuesGivenByCaller::default(),
            deciding,
        )
    }

    fn outcome_through_the_guards_of_a_finding(
        &self,
        chain: CallChainOutcome,
        origin_document: DocumentId,
        origin: Location,
        guards: OriginGuards,
        given: &ValuesGivenByCaller,
        deciding: ValuesThatDecideConditions,
    ) -> CallChainOutcome {
        let Some(document) = self.project.document(origin_document) else {
            return chain;
        };
        let on_the_runner_of = |job: Option<JobInItsWorkflow<'_>>| {
            deciding.among(match job {
                Some(job) => given.clone().on_the_runner_of(job.job),
                None => given.clone(),
            })
        };
        let holding_steps = document
            .step_sites_that_hold(origin.span)
            .into_iter()
            .map(|site| {
                let job = job_of_a_step(&site);
                match guards {
                    OriginGuards::StepAndJob => CallConditions {
                        step_condition: step_condition(site.step),
                        step_continue_on_error: site.step.continue_on_error.as_ref(),
                        job,
                    },
                    OriginGuards::JobOnly => CallConditions {
                        step_condition: None,
                        step_continue_on_error: None,
                        job,
                    },
                }
            });
        let holding_jobs = document
            .jobs_that_hold_outside_their_steps(origin.span)
            .into_iter()
            .map(|job| CallConditions {
                step_condition: None,
                step_continue_on_error: None,
                job: (!job
                    .condition
                    .as_ref()
                    .is_some_and(|condition| condition.span().contains_span(origin.span)))
                .then_some(JobInItsWorkflow { document, job }),
            });
        let shared_by_steps_and_jobs =
            outcome_that_every_holder_shares(holding_steps.chain(holding_jobs).map(|conditions| {
                self.outcome_of_conditions(&conditions, &on_the_runner_of(conditions.job))
            }));
        if let Some(outcome) = shared_by_steps_and_jobs {
            return chain.followed_by(outcome);
        }
        let Some(workflow) = document.workflow() else {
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
        self.best_outcome_of_the_jobs_that_run_steps(document, given)
            .map_or(
                CallChainOutcome::CallSkippedByConstantCondition,
                |outcome| chain.followed_by(outcome),
            )
    }

    fn best_outcome_of_the_jobs_that_run_steps(
        &self,
        document: &'project ProjectDocument,
        given: &ValuesGivenByCaller,
    ) -> Option<CallChainOutcome> {
        *self
            .jobs_read_with(document, given)
            .best_outcome_of_the_jobs_that_run_steps
            .get_or_init(|| {
                jobs_in_their_workflow(document)?
                    .filter(|job| matches!(job.job.kind, JobKind::StepRunning(_)))
                    .map(|job| {
                        self.outcome_of_conditions(
                            &CallConditions {
                                step_condition: None,
                                step_continue_on_error: None,
                                job: Some(job),
                            },
                            given,
                        )
                    })
                    .max_by_key(|outcome| outcome.certainty_that_the_call_fails_the_run())
            })
    }

    fn outcome_of_conditions(
        &self,
        conditions: &CallConditions<'project>,
        values: &ValuesGivenByCaller,
    ) -> CallChainOutcome {
        let job_continue_on_error = conditions.job.and_then(|job| match &job.job.kind {
            JobKind::StepRunning(step_running) => step_running.continue_on_error.as_ref(),
            JobKind::ReusableWorkflowCall(_) => None,
        });
        let condition_truths = [
            condition_truth(conditions.step_condition, values),
            conditions.job.map_or(ConditionTruth::AlwaysTrue, |job| {
                self.truth_that_a_job_runs(job, values)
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
fn calls_that_lead_to_a_finding<'project>(
    calls_in_a_file: &[UsesSite<'project>],
    named: &NamedCalls,
) -> Vec<UsesSite<'project>> {
    let named_ones: Vec<UsesSite<'project>> = calls_in_a_file
        .iter()
        .copied()
        .filter(|site| {
            named.places.contains(&Location {
                source: site.location.document.source(),
                span: site.specification.occurrence_span(),
            })
        })
        .collect();
    if named_ones.is_empty() {
        calls_in_a_file.to_vec()
    } else {
        named_ones
    }
}

/// A chain of calls that comes back to a file of its own fails the run. The runner loads the files
/// of the chain before a step runs and stops past nine nested composite actions, and GitHub rejects
/// a loop of workflow calls.
///
/// - [`ActionManager.cs`, lines 184 to 187][composite-depth]
///
/// [composite-depth]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Runner.Worker/ActionManager.cs#L184-L187
struct CallWalk<'walk, 'project> {
    chains: &'walk CallChains<'project>,
    named_calls: &'walk NamedCalls,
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
        let project = self.chains.project;
        let mut readings: Vec<ReadingOfACalledFile> = Vec::new();
        let mut positions_of_file: HashMap<DocumentId, Vec<usize>> = HashMap::new();
        let mut pending = VecDeque::from([PendingCall {
            site: *entry,
            values_of_the_caller: ValuesGivenByCaller::default(),
            outcome_of_the_calls_before: CallChainOutcome::EveryCallInTheChainRuns,
            files_on_the_chain: Vec::new(),
        }]);
        while let Some(call) = pending.pop_front() {
            let Some(document) = called_document(project, &call.site)
                .filter(|target| !call.files_on_the_chain.contains(target))
            else {
                continue;
            };
            let given = values_given_by_call(
                project,
                &call.site,
                &call.values_of_the_caller,
                self.deciding,
            );
            let readings_of_the_file = positions_of_file.entry(document).or_default();
            let reading = ReadingOfACalledFile {
                document,
                given: if readings_of_the_file.len() < MOST_READINGS_OF_ONE_FILE_WITH_KNOWN_INPUTS {
                    given
                } else {
                    given.without_inputs()
                },
                outcome: call
                    .outcome_of_the_calls_before
                    .followed_by(self.outcome_of(&call.site, &call.values_of_the_caller)),
            };
            if readings_of_the_file
                .iter()
                .any(|known| readings[*known] == reading)
            {
                continue;
            }
            let mut files_on_the_chain = call.files_on_the_chain;
            files_on_the_chain.push(document);
            pending.extend(
                calls_that_lead_to_a_finding(&self.calls_in(document), self.named_calls)
                    .into_iter()
                    .filter(|site| continues_into(site))
                    .map(|site| PendingCall {
                        site,
                        values_of_the_caller: reading.given.clone(),
                        outcome_of_the_calls_before: reading.outcome,
                        files_on_the_chain: files_on_the_chain.clone(),
                    }),
            );
            readings_of_the_file.push(readings.len());
            readings.push(reading);
        }
        readings
    }

    fn calls_in(&self, document: DocumentId) -> Vec<UsesSite<'project>> {
        self.chains
            .project
            .document(document)
            .map(uses_sites_of)
            .unwrap_or_default()
    }

    fn outcome_of(
        &self,
        site: &UsesSite<'project>,
        values_of_the_caller: &ValuesGivenByCaller,
    ) -> CallChainOutcome {
        self.chains
            .outcome_of_call(site, self.point, values_of_the_caller, self.deciding)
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
    let document = project.document(site.id.document)?;
    match site.id.invocation {
        InvocationKind::StepCallsAction => {
            document
                .calling_step(site.id)
                .map(|calling| CallingStepOrJob::Step {
                    step: calling.step,
                    job: job_of_a_step(&calling),
                })
        }
        InvocationKind::JobCallsReusableWorkflow => Some(CallingStepOrJob::Job(JobInItsWorkflow {
            document,
            job: document.calling_job(site.id)?,
        })),
    }
}

fn job_of_a_step<'project>(site: &StepSite<'project>) -> Option<JobInItsWorkflow<'project>> {
    match site.owner {
        StepSequenceOwner::Job { job, .. } => Some(JobInItsWorkflow {
            document: site.document,
            job,
        }),
        StepSequenceOwner::CompositeAction { .. } => None,
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Action;
    use crate::ActionIdentity;
    use crate::DocumentRole;
    use crate::ProjectBuilder;
    use crate::StepSequenceInvocation;
    use crate::project_call_graph::ProjectCallGraph;
    use actionlint_workflow_documents::model::DocumentKind;

    fn project_with_a_local_action() -> (Project, DocumentId, DocumentId) {
        let mut builder = ProjectBuilder::new();
        let workflow = builder
            .add_document(
                ".github/workflows/ci.yml",
                include_str!("fixtures/caller-of-a-local-action-workflow.yml"),
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        let manifest = builder
            .add_document(
                "tool/action.yml",
                include_str!("fixtures/local-action-with-two-scripts-action.yml"),
                DocumentKind::ActionManifest,
                DocumentRole::ActionReferencedByUses,
            )
            .unwrap();
        let action = builder
            .add_action(Action {
                identity: ActionIdentity::DirectoryInProject {
                    path: "tool".to_owned(),
                },
                declaration: ActionDeclaration::ManifestFile { manifest },
            })
            .unwrap();
        let call = builder.uses_sites()[0].id;
        builder
            .resolve_uses(call, UsesResolution::Action(action))
            .unwrap();
        (builder.build(), workflow, manifest)
    }

    fn place_of(project: &Project, document: DocumentId, text: &str) -> Location {
        let source = project.document(document).unwrap().source();
        let start = source.text().find(text).unwrap();
        Location {
            source: source.id(),
            span: Span::between_offsets_saturating(start, start + text.len()),
        }
    }

    #[test]
    fn two_findings_behind_the_same_calls_share_the_reading_of_those_calls() {
        let (project, workflow, manifest) = project_with_a_local_action();
        let chains = CallChains::new(&project);
        let call = project.uses_sites()[0];
        let named = [place_of(&project, workflow, "./tool")];
        let readings_for = |script: &str, named: &[Location]| {
            let finding = chains.finding_behind_calls(
                manifest,
                place_of(&project, manifest, script),
                EvaluationPoint::StepRun,
                named,
            );
            chains.readings_behind(
                &call,
                finding.point,
                &finding.named_calls,
                ValuesThatDecideConditions::RunnerOfTheCall,
            )
        };
        let of_the_first = readings_for("echo first", &named);
        similar_asserts::assert_eq!(
            actual: [
                Rc::ptr_eq(&of_the_first, &readings_for("echo second", &named)),
                Rc::ptr_eq(&of_the_first, &readings_for("echo second", &[])),
            ],
            expected: [true, false]
        );
    }

    #[test]
    fn the_jobs_of_a_workflow_are_read_once_for_each_kind_of_values() {
        let (project, workflow, _) = project_with_a_local_action();
        let chains = CallChains::new(&project);
        let document = project.document(workflow).unwrap();
        let without_values = ValuesGivenByCaller::default();
        let jobs = chains.jobs_read_with(document, &without_values);
        let on_linux = without_values
            .clone()
            .on_the_runner_of(&document.workflow().unwrap().jobs.as_ref().unwrap().jobs[0]);
        similar_asserts::assert_eq!(
            actual: [&without_values, &on_linux]
                .map(|values| Rc::ptr_eq(&jobs, &chains.jobs_read_with(document, values))),
            expected: [true, false]
        );
    }

    #[test]
    fn the_steps_of_a_job_share_the_reading_of_its_environment() {
        let (project, workflow, _) = project_with_a_local_action();
        let graph = ProjectCallGraph::new(&project);
        let document = project.document(workflow).unwrap();
        let invocations: Vec<StepSequenceInvocation<'_>> = graph
            .step_sites()
            .iter()
            .filter(|site| site.document.id() == workflow)
            .flat_map(|site| graph.step_sequence_invocations(document, site.owner))
            .collect();
        let shared: Vec<bool> = invocations[0]
            .environment
            .blocks()
            .iter()
            .zip(invocations[1].environment.blocks())
            .map(|(left, right)| Rc::ptr_eq(left, right))
            .collect();
        similar_asserts::assert_eq!(actual: shared, expected: [true, true]);
    }
}
