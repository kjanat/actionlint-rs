//! Ordering is local to one job attempt. Starts and publications are separate
//! events. Queries borrow the shared history instead of copying each prefix.
use crate::*;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    Pre,
    Main,
    Post,
}

/// Composite callers distinguish uses of the same inner declaration.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OperationId {
    pub job: JobRunId,
    pub callers: Vec<StepId>,
    pub step: StepId,
    pub stage: Stage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Queued,
    Running,
    Cancelling,
    Finished,
    /// Launch is possible, but progress at the point of observation is unknown.
    Unobserved,
}

/// The boundary that can release deferred changes to observers. An operation may have several
/// conditional publication paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Publication {
    Completion,
    Wait(StepId),
    Cancel(StepId),
    WaitAll(StepId),
    GroupEnd(StepId),
    ImplicitWait,
}

#[derive(Clone, Copy, Debug)]
pub enum Target<'a> {
    Background(&'a Step),
    AlreadySynchronized(&'a Step),
    Skipped(&'a Step),
    Foreground(&'a Step),
    ParallelMember(&'a Step),
    Later(&'a Step),
    WrongCase(&'a Step),
    SelfReference,
    Reserved,
    Missing,
    Computed(&'a Expression),
    Template(&'a Located<Text>),
}

/// Whether the runner publishes an effect to the job, exposes it to other
/// processes as it happens, or restricts it to the originating action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    JobEnvironment,
    StepContext,
    ActionState,
    Workspace,
    RunSummary,
    JobArtifacts,
    JobProcesses,
    RunnerLog,
    External,
}

impl Effect {
    pub fn visibility(&self) -> Visibility {
        match self {
            Self::Legacy(LegacyCommand::SetEnv { .. } | LegacyCommand::AddPath { .. })
            | Self::Environment(_)
            | Self::UnknownEnvironment
            | Self::AddPath(_) => Visibility::JobEnvironment,
            Self::Legacy(LegacyCommand::SetOutput(_)) | Self::Output(_) | Self::UnknownOutputs => {
                Visibility::StepContext
            }
            Self::Legacy(LegacyCommand::SaveState(_)) | Self::SaveState(_) => {
                Visibility::ActionState
            }
            Self::WriteFile { .. }
            | Self::Checkout(_)
            | Self::RemoveFile(_)
            | Self::Install(_)
            | Self::Restore { .. }
            | Self::Download { .. } => Visibility::Workspace,
            Self::Process { .. } | Self::Service { .. } => Visibility::JobProcesses,
            Self::Command(_) => Visibility::RunnerLog,
            Self::CreateArtifact(_) => Visibility::JobArtifacts,
            Self::Upload(_) | Self::SaveCache(_) | Self::External(_) => Visibility::External,
            Self::Summary(_) => Visibility::RunSummary,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Pending<'s, 'a> {
    pub producer: &'s Site<'a>,
    pub progress: Progress,
    pub applies: Match,
}

#[derive(Debug, Clone, Copy)]
pub enum Guard<'a> {
    Always,
    Success,
    Expression {
        expression: &'a Expression,
        implicit_success: bool,
    },
}

impl<'a> Site<'a> {
    fn new(
        scenario: &'a Scenario<'a>,
        job: JobRunId,
        step: &'a Step,
        callers: Vec<&'a Step>,
    ) -> Self {
        let mut path = OperationId {
            job,
            stage: Stage::Main,
            step: step.key(),
            callers: vec![],
        };
        let resolve = |step: &'a Step, path: &OperationId| {
            let StepKind::Uses { action, .. } = &step.kind else {
                return None;
            };
            Some(
                scenario
                    .attempt(job.instance.job)
                    .actions
                    .get(path)
                    .unwrap_or(&action.resolution),
            )
        };
        let mut ancestors = vec![];
        for caller in &callers {
            path.step = caller.key();
            if let Some(action) = resolve(caller, &path).and_then(Resolution::target) {
                ancestors.push(action.key())
            }
            path.callers.push(path.step);
        }
        path.step = step.key();
        let selection = resolve(step, &path).map(|r| match r.target() {
            Some(action) if ancestors.contains(&action.key()) => ActionSelection::Recursive(action),
            _ => ActionSelection::Selected(r),
        });
        Self {
            selection,
            job,
            step,
            callers,
            stage: Stage::Main,
            success: Match::Yes,
            parent_applies: Match::Yes,
            control: None,
        }
    }

    /// The success predicate on entry before evaluating this operation's guard.
    pub fn success_on_entry(&self) -> Match {
        self.success
    }

    pub fn id(&self) -> OperationId {
        OperationId {
            job: self.job,
            callers: self.callers.iter().map(|s| s.key()).collect(),
            step: self.step.key(),
            stage: self.stage,
        }
    }

    pub fn guard(&self) -> Guard<'a> {
        if let Some(hook) = self.hook() {
            return hook
                .condition
                .as_ref()
                .map_or(Guard::Always, |expression| Guard::Expression {
                    expression,
                    implicit_success: false,
                });
        }
        if self.step.options().is_none() {
            return Guard::Always;
        }
        self.step.condition().map_or(Guard::Success, |expression| {
            let implicit_success = !expression.walk().any(|e| {
                matches!(
                    e.node(),
                    Expr::Call {
                        function: Function::Success
                            | Function::Failure
                            | Function::Always
                            | Function::Cancelled,
                        ..
                    }
                )
            });
            Guard::Expression {
                expression,
                implicit_success,
            }
        })
    }

    pub fn hook(&self) -> Option<&'a Hook> {
        let (ActionKind::JavaScript { pre, post, .. } | ActionKind::Docker { pre, post, .. }) =
            &self.action()?.runs
        else {
            return None;
        };
        match self.stage {
            Stage::Pre => pre.as_ref(),
            Stage::Post => post.as_ref(),
            Stage::Main => None,
        }
    }

    pub fn outcome(&self, scenario: &Scenario<'_>) -> Option<Outcome> {
        scenario
            .attempt(self.job.instance.job)
            .outcomes
            .get(&self.id())
            .copied()
            .or(self.control)
    }
}

#[derive(Debug)]
struct Operation<'a> {
    index: usize,
    site: Site<'a>,
    /// Prefix of the publication log visible on entry.
    before: usize,
    /// Closing boundary for this operation. Children of a group share it.
    after: usize,
    background: bool,
    group: Option<StepId>,
    /// Inner completions of a background composite live in its private
    /// prefix until the surrounding action reaches its publication point.
    deferred_by: Option<usize>,
    nested_releases: std::ops::Range<usize>,
    /// An earlier computed control could have joined this producer
    /// without failing the job (cancel or continue-on-error).
    may_ignore_failure: bool,
    targets: Vec<Target<'a>>,
}

#[derive(Debug, Clone, Copy)]
struct Release {
    producer: usize,
    at: Publication,
    certainty: Match,
}

/// All embedded writes and their enclosing producer share one dictionary.
/// A conditional publication can be part of a guaranteed join.
pub(crate) struct DeferredPublication {
    pub owner: usize,
    pub last: bool,
    pub certainty: Match,
    pub joined: bool,
}

#[derive(Debug)]
struct Order<'a> {
    scenario: &'a Scenario<'a>,
    success: Match,
    operations: Vec<Operation<'a>>,
    releases: Vec<Release>,
    observed_order: Vec<(usize, usize)>,
}

#[derive(Debug, Clone)]
pub struct Timeline<'a> {
    execution: Execution<'a>,
    order: Arc<Order<'a>>,
}

impl<'a> Execution<'a> {
    /// Includes the pre-hooks, explicit controls, parallel and composite
    /// children, the final background drain and post-hooks in reverse order.
    pub fn timeline(self) -> Timeline<'a> {
        let mut order = Order {
            scenario: self.scenario(),
            success: Match::Yes,
            operations: vec![],
            releases: vec![],
            observed_order: vec![],
        };
        let mut hooks = vec![];
        collect_actions(
            self.scenario(),
            &self.body().steps,
            self.id(),
            &[],
            &mut hooks,
        );
        for site in &hooks {
            let mut pre = site.clone();
            pre.stage = Stage::Pre;
            let local = matches!(&pre.step.kind, StepKind::Uses { action, .. } if matches!(action.uses.value, ActionRef::Workspace(_)));
            if !local && pre.hook().is_some() {
                order.immediate(pre);
            }
        }
        order.main(self);
        for mut post in hooks.into_iter().rev() {
            post.stage = Stage::Post;
            if post.hook().is_some() {
                order.immediate(post);
            }
        }
        let observations = &self.instance().attempt().observations;
        if !observations.is_empty() {
            let indices = order
                .operations
                .iter()
                .enumerate()
                .map(|(i, op)| (op.site.id(), i))
                .collect::<BTreeMap<_, _>>();
            for ((producer, observer), progress) in observations {
                if *progress == Progress::Finished
                    && let (Some(&from), Some(&to)) = (indices.get(producer), indices.get(observer))
                {
                    order.observed_order.push((from, to));
                }
            }
        }
        Timeline {
            execution: self,
            order: Arc::new(order),
        }
    }
}

fn collect_actions<'a>(
    scenario: &'a Scenario<'a>,
    steps: &'a [Step],
    job: JobRunId,
    callers: &[&'a Step],
    out: &mut Vec<Site<'a>>,
) {
    for step in steps {
        if let StepKind::Parallel(g) = &step.kind {
            collect_actions(scenario, g.steps(), job, callers, out);
            continue;
        }
        let site = Site::new(scenario, job, step, callers.to_vec());
        if let Some(children) = site.composite() {
            let mut nested = callers.to_vec();
            nested.push(step);
            collect_actions(scenario, children, job, &nested, out);
        } else if matches!(step.kind, StepKind::Uses { .. }) {
            out.push(site);
        }
    }
}

impl<'a> Order<'a> {
    fn enter(&mut self, mut site: Site<'a>, background: bool, group: Option<StepId>) -> usize {
        site.success = self.success;
        if site.stage == Stage::Post
            && let Some(main) = self.operations.iter().find(|o| {
                o.site.stage == Stage::Main
                    && o.site.step.key() == site.step.key()
                    && o.site.id().callers == site.id().callers
            })
        {
            site.parent_applies = main.site.applies(self.scenario);
        }
        let index = self.operations.len();
        self.operations.push(Operation {
            index,
            site,
            before: self.releases.len(),
            after: usize::MAX,
            background,
            group,
            targets: vec![],
            may_ignore_failure: false,
            deferred_by: None,
            nested_releases: 0..0,
        });
        index
    }

    fn release(&mut self, producer: usize, at: Publication, certainty: Match) {
        // Embedded updates are visible to later inner steps immediately.
        // This is the deferred model for cross-boundary visibility. The exact
        // hosted behavior of a background composite still needs a probe.
        for position in self.operations[producer].nested_releases.clone() {
            let nested = self.releases[position].producer;
            self.releases.push(Release {
                producer: nested,
                at,
                certainty,
            });
        }
        self.releases.push(Release {
            producer,
            at,
            certainty,
        });
        if certainty == Match::Yes {
            let op = &mut self.operations[producer];
            op.after = op.after.min(self.releases.len());
        }
    }

    fn observe(&mut self, index: usize) {
        let site = &self.operations[index].site;
        let applies = site.applies(self.scenario);
        if applies != Match::No
            && let Some(result) = site.outcome(self.scenario)
            && matches!(result.conclusion, Status::Failure | Status::Cancelled)
        {
            self.success = self.success.and(if applies == Match::Yes {
                Match::No
            } else {
                Match::Maybe
            });
        }
    }

    fn continues(&self, site: &Site<'_>) -> Match {
        match site
            .step
            .continue_on_error
            .as_ref()
            .map(|setting| &setting.value)
        {
            None | Some(Setting::Literal(false)) => Match::No,
            Some(Setting::Literal(true)) => Match::Yes,
            Some(Setting::Expression(condition)) => {
                self.scenario.condition_at(condition, &site.id())
            }
        }
    }

    fn control_result(&mut self, index: usize) {
        let op = &self.operations[index];
        if op.site.outcome(self.scenario).is_some() {
            return;
        }
        let continued = self.continues(&op.site);
        let cancel = matches!(op.site.step.kind, StepKind::Cancel(_));
        let mut result = Match::Yes;
        if !cancel {
            for release in &self.releases[op.before..] {
                let operation = &self.operations[release.producer];
                let producer = &operation.site;
                if !producer.callers.is_empty() || release.at == Publication::Completion {
                    continue;
                }
                let applies = release.certainty.and(producer.applies(self.scenario));
                if applies == Match::No {
                    continue;
                }
                let observed = match producer.outcome(self.scenario).map(|o| o.conclusion) {
                    Some(Status::Failure) if applies == Match::Yes => Match::No,
                    Some(Status::Failure) => {
                        // A failed producer must reach either an earlier conditional
                        // wait or this drain. Individual control outcomes stay open.
                        if matches!(release.at, Publication::WaitAll(_))
                            && producer.applies(self.scenario) == Match::Yes
                            && continued == Match::No
                            && !operation.may_ignore_failure
                        {
                            self.success = Match::No;
                        }
                        Match::Maybe
                    }
                    None => Match::Maybe,
                    Some(Status::Success | Status::Skipped | Status::Cancelled) => Match::Yes,
                };
                result = result.and(observed);
            }
        }
        let status = match (result, continued) {
            (Match::Yes, _) => Status::Success,
            (Match::No, Match::No) => Status::Failure,
            (Match::No, Match::Yes) => {
                self.operations[index].site.control = Some(Outcome::continued_failure());
                return;
            }
            (Match::Maybe, _) | (Match::No, Match::Maybe) => {
                if continued != Match::Yes {
                    self.success = self.success.and(Match::Maybe);
                }
                return;
            }
        };
        self.operations[index].site.control = Some(Outcome {
            outcome: status,
            conclusion: status,
        });
    }

    fn immediate(&mut self, site: Site<'a>) {
        let index = self.enter(site, false, None);
        self.observe(index);
        self.release(index, Publication::Completion, Match::Yes);
    }

    fn children(&mut self, index: usize) {
        let site = &self.operations[index].site;
        let Some(children) = site.composite() else {
            return;
        };
        let parent = &self.operations[index];
        let parent_applies = parent.site.applies(self.scenario);
        let incoming = self.success;
        self.success = Match::Yes;
        let deferred_by = if parent.background {
            Some(index)
        } else {
            parent.deferred_by
        };
        let group = parent.group;
        let start = self.releases.len();
        let mut callers = site.callers.clone();
        callers.push(site.step);
        let job = site.job;
        for step in children {
            let child = self.enter(
                Site::new(self.scenario, job, step, callers.clone()),
                false,
                group,
            );
            self.operations[child].deferred_by = deferred_by;
            self.operations[child].site.parent_applies = parent_applies;
            self.children(child);
            self.observe(child);
            self.release(child, Publication::Completion, Match::Yes);
        }
        self.success = incoming;
        if self.operations[index].background {
            self.operations[index].nested_releases = start..self.releases.len();
        }
    }

    fn main(&mut self, execution: Execution<'a>) {
        let steps = &execution.body().steps;
        let scenario = execution.scenario();
        let mut backgrounds = vec![];
        for (position, step) in steps.iter().enumerate() {
            let site = Site::new(scenario, execution.id(), step, vec![]);
            let background = step
                .options()
                .is_some_and(|o| o.background.as_ref().is_some_and(|v| v.value));
            let index = self.enter(site, background, None);
            if background {
                self.children(index);
                backgrounds.push(index);
                continue;
            }
            let applies = self.operations[index].site.applies(scenario);
            match &step.kind {
                StepKind::Parallel(group) => {
                    let mut children = vec![];
                    for member in group.steps() {
                        let child = self.enter(
                            Site::new(scenario, execution.id(), member, vec![]),
                            true,
                            Some(step.key()),
                        );
                        self.operations[child].site.parent_applies = applies;
                        self.children(child);
                        children.push(child);
                    }
                    for child in children {
                        self.release(child, Publication::GroupEnd(step.key()), Match::Yes);
                    }
                }
                StepKind::WaitAll(_) | StepKind::Wait(_) | StepKind::Cancel(_)
                    if applies == Match::No => {}
                StepKind::WaitAll(_) => {
                    self.drain(&backgrounds, Publication::WaitAll(step.key()), scenario)
                }
                StepKind::Wait(_) | StepKind::Cancel(_) => {
                    let at = if matches!(step.kind, StepKind::Wait(_)) {
                        Publication::Wait(step.key())
                    } else {
                        Publication::Cancel(step.key())
                    };
                    let targets = targets(step, scenario, &self.operations[index].site.id());
                    for target in targets {
                        match target {
                            Ok(name) => {
                                let target =
                                    self.resolve(steps, position, &backgrounds, name, scenario);
                                self.operations[index].targets.push(target);
                                if let Target::Background(producer)
                                | Target::AlreadySynchronized(producer) = target
                                {
                                    let id = backgrounds
                                        .iter()
                                        .copied()
                                        .find(|&i| {
                                            self.operations[i].site.step.key() == producer.key()
                                        })
                                        .unwrap();
                                    self.release(id, at, Match::Yes);
                                }
                            }
                            Err(target) => {
                                self.operations[index].targets.push(target);
                                let site = &self.operations[index].site;
                                let may_ignore_failure = matches!(at, Publication::Cancel(_))
                                    || self.continues(site) != Match::No
                                    || site.outcome(scenario) == Some(Outcome::continued_failure());
                                // Unlike wait-all, explicit waits can replay a deferred map.
                                for &id in &backgrounds {
                                    if self.operations[id].site.applies(scenario) != Match::No {
                                        self.operations[id].may_ignore_failure |=
                                            may_ignore_failure;
                                        self.release(id, at, Match::Maybe);
                                    }
                                }
                            }
                        }
                    }
                }
                StepKind::Uses { .. } => self.children(index),
                StepKind::Run { .. } | StepKind::Docker { .. } | StepKind::Invalid(_) => {}
            }
            if matches!(
                step.kind,
                StepKind::Wait(_)
                    | StepKind::WaitAll(_)
                    | StepKind::Cancel(_)
                    | StepKind::Parallel(_)
            ) {
                self.control_result(index);
            }
            self.observe(index);
            self.release(index, Publication::Completion, Match::Yes);
        }
        self.drain(&backgrounds, Publication::ImplicitWait, scenario);
    }

    fn drain(&mut self, items: &[usize], at: Publication, scenario: &Scenario<'_>) {
        for &index in items {
            if self.operations[index].after == usize::MAX
                && self.operations[index].site.applies(scenario) != Match::No
            {
                // A computed target and the fallback drain are complementary.
                // Either way the producer has been joined by this barrier.
                let already_possible = self.releases.iter().any(|r| r.producer == index);
                self.release(
                    index,
                    at,
                    if already_possible {
                        Match::Maybe
                    } else {
                        Match::Yes
                    },
                );
                self.operations[index].after = self.releases.len();
            }
        }
    }

    fn resolve(
        &self,
        steps: &'a [Step],
        position: usize,
        backgrounds: &[usize],
        name: &str,
        scenario: &Scenario<'_>,
    ) -> Target<'a> {
        if name.starts_with("__") {
            return Target::Reserved;
        }
        for (i, declaration) in steps.iter().enumerate() {
            let candidates = if let StepKind::Parallel(group) = &declaration.kind {
                group.steps()
            } else {
                std::slice::from_ref(declaration)
            };
            for candidate in candidates {
                let Some(id) = &candidate.id else { continue };
                if !id.value.eq_ignore_ascii_case(name) {
                    continue;
                }
                if i == position {
                    return Target::SelfReference;
                }
                if i > position {
                    return Target::Later(candidate);
                }
                if matches!(declaration.kind, StepKind::Parallel(_)) {
                    return Target::ParallelMember(candidate);
                }
                let Some(producer) = backgrounds
                    .iter()
                    .map(|&id| &self.operations[id])
                    .find(|op| op.site.step.key() == candidate.key())
                else {
                    return Target::Foreground(candidate);
                };
                if name != id.value {
                    return Target::WrongCase(candidate);
                }
                if producer.site.applies(scenario) == Match::No {
                    return Target::Skipped(candidate);
                }
                if producer.after != usize::MAX {
                    return Target::AlreadySynchronized(candidate);
                }
                return Target::Background(candidate);
            }
        }
        Target::Missing
    }
}

fn targets<'a>(
    step: &'a Step,
    scenario: &'a Scenario<'_>,
    id: &OperationId,
) -> Vec<Result<&'a str, Target<'a>>> {
    let targets = if let StepKind::Wait(w) = &step.kind {
        w.entries()
    } else if let StepKind::Cancel(c) = &step.kind {
        std::slice::from_ref(c)
    } else {
        unreachable!()
    };
    if targets.iter().any(|t| !matches!(t.value, Text::Literal(_)))
        && let Some(names) = scenario.attempt(id.job.instance.job).targets.get(id)
    {
        return names.iter().map(|name| Ok(name.as_str())).collect();
    }
    targets
        .iter()
        .map(|target| match &target.value {
            Text::Literal(name) => Ok(name.as_str()),
            Text::Expression(e) => Err(Target::Computed(e)),
            Text::Template(_) => Err(Target::Template(target)),
        })
        .collect()
}

impl<'a> Timeline<'a> {
    fn at(&self, index: usize) -> AtStep<'a> {
        AtStep {
            execution: self.execution,
            timeline: self.clone(),
            index,
        }
    }
    /// One site for each hook, control, main operation and nested invocation.
    pub fn operations(&self) -> impl Iterator<Item = AtStep<'a>> + '_ {
        (0..self.order.operations.len()).map(|index| self.at(index))
    }
    pub fn instances(&self, step: StepId) -> impl Iterator<Item = AtStep<'a>> + '_ {
        self.operations().filter(move |op| op.step().key() == step)
    }
    pub fn operation(&self, id: &OperationId) -> Option<AtStep<'a>> {
        self.operations().find(|op| op.id() == *id)
    }
    /// Includes the job-end drain even when there are no post steps.
    pub fn publications(&self) -> impl Iterator<Item = (&Site<'a>, Publication, Match)> {
        self.order.releases.iter().map(|r| {
            let site = &self.order.operations[r.producer].site;
            (
                site,
                r.at,
                r.certainty.and(site.applies(self.execution.scenario())),
            )
        })
    }
    pub(crate) fn site(&self, index: usize) -> &Site<'a> {
        &self.order.operations[index].site
    }
    pub(crate) fn main(&self, step: &Step, parents: &[&Step]) -> Option<AtStep<'a>> {
        self.instances(step.key()).find(|op| {
            op.site().stage == Stage::Main
                && op
                    .site()
                    .callers
                    .iter()
                    .map(|s| s.key())
                    .eq(parents.iter().map(|s| s.key()))
        })
    }
}

impl<'a> AtStep<'a> {
    fn op(&self) -> &Operation<'a> {
        &self.timeline.order.operations[self.index]
    }
    pub fn id(&self) -> OperationId {
        self.site().id()
    }
    pub fn synchronization(&self) -> &[Target<'a>] {
        &self.op().targets
    }
    pub fn publications(&self) -> impl Iterator<Item = (Publication, Match)> + '_ {
        self.timeline
            .order
            .releases
            .iter()
            .filter(|r| r.producer == self.index)
            .map(|r| (r.at, r.certainty.and(self.applies())))
    }

    /// Predicates behind conditional publications, in order. A resolved
    /// target removes both the speculation and its complementary fallback.
    pub fn publication_paths(&self) -> impl Iterator<Item = PublicationPath> + '_ {
        let op = self.op();
        let target = op
            .deferred_by
            .map_or(op.site.step.key(), |i| self.timeline.site(i).step.key());
        let mut uncertain = vec![];
        self.timeline
            .order
            .releases
            .iter()
            .filter(move |r| r.producer == self.index)
            .map(move |r| {
                let condition = match r.at {
                    Publication::Wait(control) | Publication::Cancel(control)
                        if r.certainty == Match::Maybe =>
                    {
                        uncertain.push(control);
                        PublicationCondition::Selected { control, target }
                    }
                    Publication::WaitAll(_) | Publication::ImplicitWait
                        if r.certainty == Match::Maybe =>
                    {
                        PublicationCondition::Unselected {
                            controls: uncertain.clone(),
                            target,
                        }
                    }
                    Publication::GroupEnd(_)
                    | Publication::WaitAll(_)
                    | Publication::ImplicitWait
                    | Publication::Wait(_)
                    | Publication::Cancel(_)
                    | Publication::Completion => PublicationCondition::Unconditional,
                };
                PublicationPath {
                    at: r.at,
                    condition,
                    applies: r.certainty.and(self.applies()),
                }
            })
    }

    /// Output availability depends on whether the producer has published at
    /// least once. A fallback drain closes every possible earlier wait path.
    pub(crate) fn published_before(&self, producer: &OperationId) -> Option<Match> {
        let op = self.timeline.operation(producer)?;
        self.prior()
            .rev()
            .find(|(site, _)| site.id() == *producer)
            .map(|(_, certainty)| {
                if op.op().after <= self.op().before {
                    op.applies()
                } else {
                    certainty
                }
            })
    }

    /// Prior publications in runner order. Repeated explicit waits can
    /// republish the same deferred maps. A dynamic target is conditional.
    pub(crate) fn prior(&self) -> impl DoubleEndedIterator<Item = (&Site<'a>, Match)> {
        self.prior_publications()
            .map(|(site, applies, publication)| {
                (
                    site,
                    publication.map_or(applies, |p| p.certainty.and(applies)),
                )
            })
    }
    /// The last field identifies a deferred environment dictionary.
    pub(crate) fn prior_publications(
        &self,
    ) -> impl DoubleEndedIterator<Item = (&Site<'a>, Match, Option<DeferredPublication>)> {
        let order = &self.timeline.order;
        order.releases[..self.op().before]
            .iter()
            .filter(move |r| {
                let producer = &order.operations[r.producer];
                r.at != Publication::Completion
                    || producer.deferred_by.is_none()
                    || producer.deferred_by == self.op().deferred_by
            })
            .map(|r| {
                let site = &order.operations[r.producer].site;
                let owner = order.operations[r.producer]
                    .deferred_by
                    .unwrap_or(r.producer);
                let publication = (r.at != Publication::Completion).then(|| DeferredPublication {
                    owner,
                    last: r.producer == owner,
                    certainty: r.certainty,
                    joined: order.operations[owner].after <= self.op().before,
                });
                (site, site.applies(self.execution.scenario()), publication)
            })
    }
    /// All earlier operations whose completion is required before this point.
    pub fn dependencies(&self) -> impl Iterator<Item = &Site<'a>> {
        let ops = &self.timeline.order.operations;
        ops.iter()
            .filter(move |op| {
                self.ordered(op, self.op())
                    && op.site.applies(self.execution.scenario()) == Match::Yes
            })
            .map(|op| &op.site)
    }
    fn ordered(&self, producer: &Operation<'_>, observer: &Operation<'_>) -> bool {
        producer
            .deferred_by
            .filter(|id| Some(*id) != observer.deferred_by)
            .map_or(producer.after, |id| {
                self.timeline.order.operations[id].after
            })
            <= observer.before
    }

    fn progress(&self, producer: &Operation<'_>, observer: &Operation<'_>) -> Progress {
        let observations = &self.execution.instance().attempt().observations;
        if observations.is_empty() {
            return Progress::Unobserved;
        }
        let direct = observations
            .get(&(producer.site.id(), observer.site.id()))
            .copied();
        if let Some(progress) = direct {
            return progress;
        }
        // Each observed completion can bridge two otherwise unordered
        // intervals. Walk the supplied edges, including intervening barriers.
        let order = &self.timeline.order;
        if order.observed_order.is_empty() {
            return Progress::Unobserved;
        }
        let mut pending = vec![producer];
        let mut visited = BTreeSet::new();
        while let Some(current) = pending.pop() {
            for &(from, to) in &order.observed_order {
                let source = &order.operations[from];
                let next = &order.operations[to];
                if current.index != from && !self.ordered(current, source) {
                    continue;
                }
                if to == observer.index || self.ordered(next, observer) {
                    return Progress::Finished;
                }
                if visited.insert(to) {
                    pending.push(next);
                }
            }
        }
        Progress::Unobserved
    }

    fn finished_before(&self, producer: &Operation<'_>, observer: &Operation<'_>) -> bool {
        self.ordered(producer, observer)
            || self.progress(producer, observer) == Progress::Finished
            || producer.deferred_by.is_some_and(|id| {
                Some(id) != observer.deferred_by
                    && self.progress(&self.timeline.order.operations[id], observer)
                        == Progress::Finished
            })
    }

    /// Immediate changes happen once per operation, independently of
    /// repeated synchronization. The returned order is declaration order,
    /// not a claim that overlapping writers ran in that order.
    pub(crate) fn resource_sites(&self) -> impl Iterator<Item = (&Site<'a>, Match)> {
        let ops = &self.timeline.order.operations;
        ops.iter().enumerate().filter_map(move |(i, op)| {
            if i == self.index {
                return None;
            }
            let applies = op.site.applies(self.execution.scenario());
            if applies == Match::No {
                return None;
            }
            let boundary = op
                .deferred_by
                .filter(|parent| Some(*parent) != self.op().deferred_by)
                .map_or(op, |id| &ops[id]);
            if self.op().deferred_by == Some(i) {
                return None;
            }
            if self.finished_before(self.op(), op) {
                return None;
            }
            let known = self.finished_before(op, self.op());
            let same_group = self.op().group.is_some()
                && self.op().group == op.group
                && self.op().deferred_by.unwrap_or(self.index) != op.deferred_by.unwrap_or(i);
            let visible = if known {
                applies
            } else if self.progress(op, self.op()) == Progress::Queued
                || (op.deferred_by.is_some()
                    && self.progress(boundary, self.op()) == Progress::Queued)
            {
                return None;
            } else if same_group || i < self.index && boundary.background {
                Match::Maybe
            } else {
                return None;
            };
            Some((&op.site, visible))
        })
    }

    /// True only when the first operation completed before the second
    /// could observe resources. A join orders a producer against readers
    /// after the barrier, not against intervening foreground work.
    pub fn completed_before(&self, first: &OperationId, second: &OperationId) -> bool {
        let Some(a) = self.timeline.operation(first) else {
            return false;
        };
        let Some(b) = self.timeline.operation(second) else {
            return false;
        };
        self.finished_before(a.op(), b.op())
    }
    /// Earlier background operations whose publication barrier is still open.
    pub fn pending(&self) -> impl Iterator<Item = Pending<'_, 'a>> {
        let scenario = self.execution.scenario();
        self.timeline.order.operations[..self.index]
            .iter()
            .enumerate()
            .filter_map(move |(i, op)| {
                if self.op().deferred_by == Some(i)
                    || !op.background
                    || op.after <= self.op().before
                    || self.op().group.is_some() && self.op().group == op.group
                {
                    return None;
                }
                let mut applies = op.site.applies(scenario);
                if applies == Match::No {
                    return None;
                }
                if self.timeline.order.releases[..self.op().before]
                    .iter()
                    .any(|r| r.producer == i)
                {
                    applies = Match::Maybe
                }
                let progress = self.progress(op, self.op());
                Some(Pending {
                    producer: &op.site,
                    progress,
                    applies,
                })
            })
    }

    /// Potential overlap in either direction. A finished but unpublished
    /// producer is still pending, but cannot overlap its observer.
    pub fn concurrent(&self) -> impl Iterator<Item = &Site<'a>> {
        let scenario = self.execution.scenario();
        self.timeline
            .order
            .operations
            .iter()
            .enumerate()
            .filter_map(move |(index, other)| {
                if index == self.index
                    || self.applies() == Match::No
                    || other.site.applies(scenario) == Match::No
                {
                    return None;
                }
                let ops = &self.timeline.order.operations;
                let here = self.op().deferred_by.unwrap_or(self.index);
                let there = other.deferred_by.unwrap_or(index);
                if here == there || !ops[here.min(there)].background {
                    return None;
                }
                if ops[here.max(there)].background
                    && self.execution.instance().attempt().limits.background_slots
                        == Some(std::num::NonZeroU32::MIN)
                {
                    return None;
                }
                if self.finished_before(self.op(), other) || self.finished_before(other, self.op())
                {
                    return None;
                }
                Some(&other.site)
            })
    }
    /// A pending invocation may contain multiple script producers.
    pub(crate) fn pending_producers(&self) -> impl Iterator<Item = Pending<'_, 'a>> + '_ {
        let ops = &self.timeline.order.operations;
        self.pending().flat_map(move |p| {
            let id = p.producer.id();
            let progress = p.progress;
            let applies = p.applies;
            std::iter::once(p).chain(
                ops.iter()
                    .filter(move |op| {
                        op.deferred_by
                            .is_some_and(|parent| ops[parent].site.id() == id)
                    })
                    .map(move |op| Pending {
                        producer: &op.site,
                        progress,
                        applies: applies.and(op.site.applies(self.execution.scenario())),
                    }),
            )
        })
    }
    pub fn pending_effects(&self) -> impl Iterator<Item = Applied<'a>> + '_ {
        self.pending_producers().flat_map(|p| {
            self.changes(p.producer, p.applies).filter(|c| {
                matches!(
                    c.change.operation.value.visibility(),
                    Visibility::JobEnvironment | Visibility::StepContext
                )
            })
        })
    }
    pub fn outcome(&self) -> Option<Outcome> {
        if self.applies() == Match::No {
            return Some(Outcome::skipped());
        }
        self.site().outcome(self.execution.scenario())
    }
    pub fn timeout(&self) -> Option<std::time::Duration> {
        self.execution
            .scenario()
            .attempt(self.site().job.instance.job)
            .timeouts
            .get(&self.id())
            .copied()
    }
}

/// The job observes a background result at a barrier. An expected cancellation
/// does not contribute a cancellation to the job. A prior failure still does.
#[derive(Debug)]
pub struct Joined<'s, 'a> {
    pub producer: &'s Site<'a>,
    pub publication: Publication,
    pub applies: Match,
    pub result: Option<Outcome>,
}

impl Joined<'_, '_> {
    pub fn propagated(&self) -> Option<Status> {
        let result = self.result?.conclusion;
        if matches!(self.publication, Publication::Cancel(_)) && result == Status::Cancelled {
            return Some(Status::Success);
        }
        Some(result)
    }
}

impl<'a> Timeline<'a> {
    /// Published results of background work. This retains repeated explicit
    /// waits, exact target order and conditional synchronization.
    pub fn joins(&self) -> impl Iterator<Item = Joined<'_, 'a>> {
        self.publications()
            .filter_map(|(producer, publication, applies)| {
                if applies == Match::No
                    || publication == Publication::Completion
                    || !producer.callers.is_empty()
                {
                    return None;
                }
                Some(Joined {
                    producer,
                    publication,
                    applies,
                    result: producer.outcome(self.execution.scenario()),
                })
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicationPath {
    pub at: Publication,
    pub applies: Match,
    pub condition: PublicationCondition,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublicationCondition {
    Unconditional,
    Selected {
        control: StepId,
        target: StepId,
    },
    Unselected {
        controls: Vec<StepId>,
        target: StepId,
    },
}

impl Timeline<'_> {
    /// Aggregate of observed background outcomes at the final drain. A
    /// successful cancel control does not suppress a prior producer failure.
    pub fn background_result(&self) -> Option<Status> {
        let mut result = Some(Status::Success);
        // A producer contributes one final outcome irrespective of how
        // many controls re-published its deferred maps.
        for op in self.order.operations.iter().filter(|o| o.background) {
            let applies = op.site.applies(self.execution.scenario());
            if applies == Match::No {
                continue;
            }
            match op
                .site
                .outcome(self.execution.scenario())
                .map(|o| o.conclusion)
            {
                Some(Status::Failure) if applies == Match::Yes => return Some(Status::Failure),
                Some(Status::Cancelled) => {
                    let mut cancelled = Match::No;
                    for join in self.joins().filter(|j| {
                        j.producer.id() == op.site.id()
                            && matches!(j.publication, Publication::Cancel(_))
                    }) {
                        cancelled = join.applies;
                        if cancelled == Match::Yes {
                            break;
                        }
                    }
                    match cancelled {
                        Match::Yes => {}
                        Match::No if applies == Match::Yes => result = Some(Status::Cancelled),
                        Match::Maybe | Match::No => result = None,
                    }
                }
                Some(Status::Failure) | None => result = None,
                Some(Status::Success | Status::Skipped) => {}
            }
        }
        result
    }
}
