use crate::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trust {
    Trusted,
    Untrusted,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Success,
    Failure,
    Cancelled,
    Skipped,
}

/// The raw result and the result propagated after error handling. See
/// [Outcome::continued_failure].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub outcome: Status,
    pub conclusion: Status,
}

impl Outcome {
    pub fn skipped() -> Self {
        Self {
            outcome: Status::Skipped,
            conclusion: Status::Skipped,
        }
    }
    pub fn continued_failure() -> Self {
        Self {
            outcome: Status::Failure,
            conclusion: Status::Success,
        }
    }
}

/// File commands have different visibility. An output belongs to the producing
/// step, a saved state to an action, and an environment write to later steps.
#[derive(Debug)]
pub enum Effect {
    Legacy(LegacyCommand),
    Environment(Entry),
    Output(Entry),
    SaveState(Entry),
    AddPath(Text),
    Summary(Text),
    WriteFile {
        path: FilePath,
        content: Value,
    },
    Checkout(Checkout),
    RemoveFile(FilePath),
    Install(Tool),
    SaveCache(Cache),
    Restore {
        cache: Cache,
        files: std::collections::BTreeMap<FilePath, FileKind>,
    },
    Upload(Artifact),
    Download {
        name: Text,
        files: std::collections::BTreeMap<FilePath, FileKind>,
    },
    CreateArtifact(Artifact),
    External(ExternalResource),
    Command(WorkflowCommand),
    Process {
        process: CommandId,
        event: ProcessEvent,
    },
    Service {
        service: ServiceId,
        state: ServiceState,
    },
    UnknownEnvironment,
    UnknownOutputs,
}

/// One conditional effect at its source occurrence. A command reference connects it to the
/// supplying script when known.
#[derive(Debug)]
pub struct Change {
    pub operation: Located<Effect>,
    pub command: Option<CommandId>,
    pub when: Option<Predicate>,
    pub trust: Trust,
}

impl Change {
    pub fn new(operation: Located<Effect>) -> Self {
        Self {
            operation,
            command: None,
            when: None,
            trust: Trust::Unknown,
        }
    }
}

/// A producer supplies facts once for a declaration. Each scenario selects
/// the relevant alternatives. An explicit empty effect list means no effects.
#[derive(Debug, Default)]
pub struct Facts {
    scripts: std::collections::BTreeMap<(StepId, Stage), ScriptFacts>,
    effects: std::collections::BTreeMap<(StepId, Stage), Vec<Change>>,
    pub policy: TokenPolicy,
    pub provenance: Provenance,
}

impl Facts {
    pub fn set_script(&mut self, step: &Step, stage: Stage, script: ScriptFacts) {
        self.scripts.insert((step.key(), stage), script);
    }
    pub fn script(&self, step: &Step, stage: Stage) -> Option<&ScriptFacts> {
        self.scripts.get(&(step.key(), stage))
    }
    pub fn set_effects(&mut self, step: &Step, changes: Vec<Change>) {
        self.set_stage_effects(step, Stage::Main, changes);
    }

    pub fn effects(&self, step: &Step) -> Option<&[Change]> {
        self.stage_effects(step, Stage::Main)
    }
    pub fn set_stage_effects(&mut self, step: &Step, stage: Stage, changes: Vec<Change>) {
        self.effects.insert((step.key(), stage), changes);
    }
    pub fn stage_effects(&self, step: &Step, stage: Stage) -> Option<&[Change]> {
        self.effects.get(&(step.key(), stage)).map(Vec::as_slice)
    }
}

#[derive(Debug)]
pub struct Dependency<'a> {
    pub reference: &'a Located<Need>,
    /// The dependency in this row. Matrix suppliers in other rows are tracked by [DataFlow].
    pub instance: JobInstance<'a>,
    pub status: Option<Status>,
}

/// A job, selected facts and one partial scenario. All declarations are borrowed.
#[derive(Clone, Copy, Debug)]
pub struct Execution<'a> {
    workflow: &'a Workflow,
    job: &'a Job,
    body: &'a StepJob,
    facts: &'a Facts,
    scenario: &'a Scenario<'a>,
}

impl Workflow {
    pub fn execution<'a>(
        &'a self,
        job: &str,
        facts: &'a Facts,
        scenario: &'a Scenario<'a>,
    ) -> Option<Execution<'a>> {
        self.instance(self.job(job)?.key(), scenario)?
            .execution(facts)
    }
}

impl<'a> Execution<'a> {
    pub(crate) fn new(instance: JobInstance<'a>, body: &'a StepJob, facts: &'a Facts) -> Self {
        Self {
            workflow: instance.workflow,
            job: instance.job,
            scenario: instance.scenario,
            body,
            facts,
        }
    }
    pub fn instance(self) -> JobInstance<'a> {
        JobInstance {
            workflow: self.workflow,
            job: self.job,
            scenario: self.scenario,
        }
    }
    pub fn id(self) -> JobRunId {
        self.instance().run_id()
    }
    pub fn facts(self) -> &'a Facts {
        self.facts
    }
    pub fn workflow(self) -> &'a Workflow {
        self.workflow
    }
    pub fn job(self) -> &'a Job {
        self.job
    }
    pub fn body(self) -> &'a StepJob {
        self.body
    }
    pub fn scenario(self) -> &'a Scenario<'a> {
        self.scenario
    }

    pub fn needs(self, id: JobId) -> Option<Dependency<'a>> {
        let reference = self
            .job
            .needs
            .iter()
            .find(|n| matches!(n.value, Need::Job(key) if key == id))?;
        let instance = self.workflow.instance(id, self.scenario)?;
        let status = self
            .scenario
            .attempt(self.job.key())
            .dependencies
            .get(&id)
            .copied();
        Some(Dependency {
            reference,
            instance,
            status,
        })
    }

    pub fn job_output(self, read: &JobOutputRef) -> Option<(Dependency<'a>, &'a Located<Entry>)> {
        let dependency = self.needs(read.job)?;
        let outputs = dependency.instance.output_candidates(&read.name);
        let [output] = outputs.as_slice() else {
            return None;
        };
        matches!(output.value, Entry::Set { .. }).then_some((dependency, *output))
    }

    pub fn step(self, index: usize) -> Option<AtStep<'a>> {
        self.timeline().main(self.body.steps.get(index)?, &[])
    }
}

/// A declaration with the chain of calls that led to it.
#[derive(Clone, Debug)]
pub struct Site<'a> {
    pub(crate) selection: Option<ActionSelection<'a>>,
    pub(crate) success: Match,
    pub(crate) parent_applies: Match,
    pub(crate) control: Option<Outcome>,
    pub job: JobRunId,
    pub stage: Stage,
    pub step: &'a Step,
    pub callers: Vec<&'a Step>,
}

impl<'a> Site<'a> {
    pub(crate) fn applies(&self, scenario: &Scenario<'_>) -> Match {
        if self.parent_applies == Match::No || matches!(self.step.kind, StepKind::Invalid(_)) {
            return Match::No;
        }
        if let Some(result) = self.outcome(scenario) {
            return self
                .parent_applies
                .and(Some(result.outcome != Status::Skipped).into());
        }
        let guard = match self.guard() {
            Guard::Always => Match::Yes,
            Guard::Success => self.success,
            Guard::Expression {
                expression,
                implicit_success,
            } => {
                let observed = scenario.condition_at(expression, &self.id());
                let condition = if observed != Match::Maybe {
                    observed
                } else if let Expr::Call {
                    function,
                    arguments,
                } = expression.node()
                    && arguments.is_empty()
                {
                    if *function == Function::Always {
                        Match::Yes
                    } else if *function == Function::Success {
                        self.success
                    } else {
                        Match::Maybe
                    }
                } else {
                    Match::Maybe
                };
                if implicit_success {
                    condition.and(self.success)
                } else {
                    condition
                }
            }
        };
        self.parent_applies.and(guard)
    }

    pub fn conditions(&self) -> impl Iterator<Item = &'a Expression> + '_ {
        self.callers
            .iter()
            .copied()
            .chain((self.stage != Stage::Pre).then_some(self.step))
            .filter_map(Step::condition)
            .chain(self.hook().and_then(|h| h.condition.as_ref()))
    }
}

/// A change at a particular invocation. [Applied::value_id] links the operation to [DataFlow].
#[derive(Debug, Clone)]
pub struct Applied<'a> {
    pub producer: Site<'a>,
    pub change: &'a Change,
    pub command: Option<&'a Command>,
    pub applies: Match,
}

/// Inspect one operation at its position in the job timeline. Use [AtStep::site] for lexical
/// and call context, [AtStep::pending] for concurrent work and [AtStep::previous_effects] for
/// visibility.
#[derive(Debug, Clone)]
pub struct AtStep<'a> {
    pub(crate) execution: Execution<'a>,
    pub(crate) timeline: Timeline<'a>,
    pub(crate) index: usize,
}

impl<'a> AtStep<'a> {
    pub fn execution(&self) -> Execution<'a> {
        self.execution
    }
    pub fn site(&self) -> &Site<'a> {
        self.timeline.site(self.index)
    }
    pub fn step(&self) -> &'a Step {
        self.site().step
    }
    pub fn applies(&self) -> Match {
        self.site().applies(self.execution.scenario)
    }

    /// The caller's step-local bindings apply inside the composite only.
    pub fn nested(&self, index: usize) -> Option<Self> {
        let steps = self.site().composite()?;
        let mut callers = self.site().callers.clone();
        callers.push(self.step());
        self.timeline.main(steps.get(index)?, &callers)
    }

    pub fn parallel(&self, index: usize) -> Option<Self> {
        let StepKind::Parallel(g) = &self.step().kind else {
            return None;
        };
        self.timeline
            .main(g.steps().get(index)?, &self.site().callers)
    }
    pub fn effects(&self) -> impl Iterator<Item = Applied<'a>> + '_ {
        self.changes(self.site(), self.applies())
    }

    /// Job-visible effects, including possible direct filesystem writes
    /// from overlapping processes. Action-private state never leaks out.
    pub fn previous_effects(&self) -> impl Iterator<Item = Applied<'a>> + '_ {
        self.prior()
            .flat_map(|(site, m)| self.changes(site, m))
            .filter(|a| match a.change.operation.value.visibility() {
                Visibility::ActionState => {
                    a.producer.step.key() == self.step().key()
                        && a.producer.id().callers == self.id().callers
                }
                Visibility::StepContext => a.producer.id().callers == self.id().callers,
                Visibility::JobEnvironment => true,
                Visibility::RunSummary
                | Visibility::External
                | Visibility::RunnerLog
                | Visibility::Workspace
                | Visibility::JobArtifacts
                | Visibility::JobProcesses => false,
            })
            .chain(self.resource_sites().flat_map(|(site, applies)| {
                self.changes(site, applies).filter(|a| {
                    matches!(
                        a.change.operation.value.visibility(),
                        Visibility::Workspace | Visibility::JobProcesses | Visibility::JobArtifacts
                    )
                })
            }))
    }

    pub(crate) fn changes<'b>(
        &'b self,
        site: &'b Site<'a>,
        applies: Match,
    ) -> impl Iterator<Item = Applied<'a>> + 'b {
        self.observed_changes(site, applies)
            .filter(|effect| effect.applies != Match::No)
    }

    fn observed_changes<'b>(
        &'b self,
        site: &'b Site<'a>,
        applies: Match,
    ) -> impl DoubleEndedIterator<Item = Applied<'a>> + 'b {
        let scenario = self.execution.scenario();
        self.execution
            .facts
            .stage_effects(site.step, site.stage)
            .into_iter()
            .flatten()
            .map(move |change| {
                let applies = applies.and(
                    change
                        .when
                        .as_ref()
                        .map_or(Match::Yes, |p| scenario.matches_at(p, site)),
                );
                let command = change.command.and_then(|id| {
                    self.execution
                        .facts
                        .script(site.step, site.stage)?
                        .command(id)
                });
                let applies = if let Effect::Legacy(
                    LegacyCommand::AddPath { permitted, .. }
                    | LegacyCommand::SetEnv { permitted, .. },
                ) = change.operation.value
                {
                    applies.and(permitted)
                } else if matches!(change.operation.value, Effect::CreateArtifact(_)) {
                    applies.and(self.artifact_files())
                } else {
                    applies
                };
                let applies = if change.command.is_some() {
                    applies.and(command.map_or(Match::Maybe, |c| {
                        c.when
                            .as_ref()
                            .map_or(Match::Yes, |p| scenario.matches_at(p, site))
                    }))
                } else {
                    applies
                };
                Applied {
                    command,
                    producer: site.clone(),
                    change,
                    applies,
                }
            })
    }

    /// Select writes assuming this producer ran. A definite write replaces all
    /// earlier values even when the producer itself was conditional. Keep
    /// disabled writes for the graph to explain an absent value.
    fn output_writes(&self, name: &str) -> Vec<Applied<'a>> {
        let mut writes = Vec::new();
        let mut possible_override = false;
        for mut effect in self.observed_changes(self.site(), Match::Yes).rev() {
            match &effect.change.operation.value {
                Effect::Output(Entry::Set { name: key, .. })
                | Effect::Legacy(LegacyCommand::SetOutput(Entry::Set { name: key, .. })) => {
                    if !key.eq_ignore_ascii_case(name) {
                        continue;
                    }
                }
                Effect::Output(_)
                | Effect::Legacy(LegacyCommand::SetOutput(_))
                | Effect::UnknownOutputs => effect.applies = effect.applies.and(Match::Maybe),
                Effect::Legacy(_)
                | Effect::Environment(_)
                | Effect::SaveState(_)
                | Effect::AddPath(_)
                | Effect::Summary(_)
                | Effect::WriteFile { .. }
                | Effect::Checkout(_)
                | Effect::RemoveFile(_)
                | Effect::Install(_)
                | Effect::SaveCache(_)
                | Effect::Restore { .. }
                | Effect::Upload(_)
                | Effect::Download { .. }
                | Effect::CreateArtifact(_)
                | Effect::External(_)
                | Effect::Command(_)
                | Effect::Process { .. }
                | Effect::Service { .. }
                | Effect::UnknownEnvironment => continue,
            }
            let applies = effect.applies;
            if possible_override {
                effect.applies = applies.and(Match::Maybe);
            }
            writes.push(effect);
            match applies {
                Match::Yes => break,
                Match::Maybe => possible_override = true,
                Match::No => {}
            }
        }
        writes.reverse();
        writes
    }

    /// A read reaches only earlier steps in the same invocation.
    pub fn output(&self, read: &StepOutputRef) -> Option<Output<'a>> {
        let id = OperationId {
            step: read.step,
            stage: Stage::Main,
            ..self.id()
        };
        let applies = self.published_before(&id)?;
        if applies == Match::No {
            return None;
        }
        let op = self.timeline.operation(&id)?;
        let mut output = op.select_output(&read.name);
        output.writes.retain_mut(|effect| {
            effect.applies = applies.and(effect.applies);
            effect.applies != Match::No
        });
        Some(output)
    }

    /// A named composite export supplies the value even when the wrapper's
    /// effect summary is missing or incomplete.
    pub(crate) fn select_output(&self, name: &str) -> Output<'a> {
        let producer = self.site();
        let declaration = if let StepKind::Uses { .. } = &producer.step.kind {
            producer.action().and_then(|action| match &action.runs {
                ActionKind::Composite { outputs, .. } => {
                    output_binding(outputs, name).map(OutputDeclaration::Composite)
                }
                ActionKind::Invalid(_) => None,
                ActionKind::JavaScript { outputs, .. }
                | ActionKind::Plugin { outputs, .. }
                | ActionKind::Docker { outputs, .. } => outputs
                    .iter()
                    .find(|id| id.name.value.eq_ignore_ascii_case(name))
                    .map(OutputDeclaration::Action),
            })
        } else {
            None
        };
        let exported = matches!(declaration, Some(OutputDeclaration::Composite(_)));
        Output {
            producer: producer.clone(),
            declaration,
            writes: if exported {
                Vec::new()
            } else {
                self.output_writes(name)
            },
            unobserved: !exported
                && self.execution.facts.effects(producer.step).is_none()
                && producer.applies(self.execution.scenario) != Match::No,
        }
    }
}

#[derive(Debug)]
pub enum OutputDeclaration<'a> {
    Composite(&'a Located<Entry>),
    Action(&'a ActionOutput),
}

#[derive(Debug)]
pub struct Output<'a> {
    pub producer: Site<'a>,
    pub declaration: Option<OutputDeclaration<'a>>,
    pub writes: Vec<Applied<'a>>,
    pub unobserved: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Workflow,
    Job,
    Step,
}

#[derive(Debug)]
pub enum Shell<'a> {
    Declared(Level, &'a Located<Text>),
    ComputedDefaults(Level, &'a Expression),
    ComputedContainer(&'a Expression),
    ContainerSh(&'a Setting<Container>),
    UndeterminedContainer(&'a Container),
    UnixDefault,
    WindowsDefault,
    Undetermined(&'a Located<RunsOn>),
    MissingCompositeShell,
}

#[derive(Debug)]
pub struct FileSystem<'a> {
    pub(crate) observer: AtStep<'a>,
    pub namespace: Option<&'a Namespace>,
    pub workspace: Option<&'a str>,
    pub working_directory: Option<(Level, &'a Located<Text>)>,
    pub container: Option<&'a Setting<Container>>,
    pub changes: Vec<Applied<'a>>,
}

impl<'a> AtStep<'a> {
    pub(crate) fn setting(
        &self,
        select: fn(&Defaults) -> Option<&Located<Text>>,
    ) -> Option<(Level, &'a Located<Text>)> {
        let StepKind::Run { settings, .. } = &self.step().kind else {
            return None;
        };
        if let Some(value) = select(settings) {
            return Some((Level::Step, value));
        }
        if !self.site().callers.is_empty() {
            return None;
        }
        let (level, setting) = self.run_defaults()?;
        if let Setting::Literal(defaults) = setting {
            select(defaults).map(|value| (level, value))
        } else {
            None
        }
    }

    /// The presence of job defaults replaces workflow defaults as one mapping.
    pub fn run_defaults(&self) -> Option<(Level, &'a Setting<Defaults>)> {
        if !self.site().callers.is_empty() {
            return None;
        }
        self.execution
            .body
            .defaults
            .as_ref()
            .map(|v| (Level::Job, &v.value))
            .or_else(|| {
                self.execution
                    .workflow
                    .defaults
                    .as_ref()
                    .map(|v| (Level::Workflow, &v.value))
            })
    }

    pub fn shell(&self) -> Option<Shell<'a>> {
        let StepKind::Run { .. } = self.step().kind else {
            return None;
        };
        Some(
            if let Some((level, shell)) = self.setting(|d| d.shell.as_ref()) {
                // A composite has to declare a shell. An empty value selects
                // the platform default without consulting the caller's defaults.
                if !self.site().callers.is_empty()
                    && matches!(&shell.value, Text::Literal(s) if s.is_empty())
                {
                    return Some(self.platform_shell());
                }
                Shell::Declared(level, shell)
            } else if let Some((level, Setting::Expression(expr))) = self.run_defaults() {
                Shell::ComputedDefaults(level, expr)
            } else if !self.site().callers.is_empty() {
                Shell::MissingCompositeShell
            } else {
                self.platform_shell()
            },
        )
    }

    fn platform_shell(&self) -> Shell<'a> {
        match self.job_host() {
            ProcessHost::JobContainer(container) => Shell::ContainerSh(container),
            ProcessHost::Undetermined => match &self.execution.body.container {
                Some(Setting::Expression(expr)) => Shell::ComputedContainer(expr),
                Some(Setting::Literal(container)) => Shell::UndeterminedContainer(container),
                None => Shell::Undetermined(&self.execution.body.runs_on),
            },
            ProcessHost::Runner => match self.execution.scenario.runner.os {
                Some(Os::Windows) => Shell::WindowsDefault,
                Some(Os::MacOs | Os::Linux) => Shell::UnixDefault,
                None => Shell::Undetermined(&self.execution.body.runs_on),
            },
            ProcessHost::DockerAction(_) => unreachable!("a run step uses the job host"),
        }
    }

    pub fn filesystem(&self) -> FileSystem<'a> {
        let process = self.process();
        FileSystem {
            observer: self.clone(),
            workspace: process.workspace(),
            namespace: process.namespace(),
            working_directory: self.setting(|d| d.working_directory.as_ref()),
            container: match process.host {
                ProcessHost::JobContainer(c) => Some(c),
                ProcessHost::Runner | ProcessHost::DockerAction(_) | ProcessHost::Undetermined => {
                    None
                }
            },
            changes: self
                .previous_effects()
                .filter(|e| {
                    matches!(
                        e.change.operation.value,
                        Effect::Checkout(_)
                            | Effect::WriteFile { .. }
                            | Effect::Install(_)
                            | Effect::AddPath(_)
                            | Effect::Legacy(LegacyCommand::AddPath { .. })
                            | Effect::RemoveFile(_)
                            | Effect::Download { .. }
                            | Effect::Restore { .. }
                    )
                })
                .collect(),
        }
    }
}
