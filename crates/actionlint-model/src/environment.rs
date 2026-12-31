use crate::*;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;

/// A deferred dictionary retains the spelling of the first write that ran,
/// even on a case-sensitive host. Each alternative requires all earlier
/// writes in this sequence to have been skipped.
#[derive(Clone, Debug)]
pub struct DeferredKey<'a> {
    pub name: &'a str,
    pub first: Applied<'a>,
}

#[derive(Clone, Debug)]
pub struct DeferredBinding<'a> {
    pub value: Applied<'a>,
    spellings: Arc<[DeferredKey<'a>]>,
    count: usize,
    opaque: Arc<[Origin<'a>]>,
    opaque_count: usize,
    superseded: bool,
    /// Reaching this first possible release without a later override
    /// guarantees the value whenever the observer has joined the producer.
    guaranteed_fallback: bool,
}

impl<'a> DeferredBinding<'a> {
    pub fn spellings(&self) -> &[DeferredKey<'a>] {
        &self.spellings[..self.count]
    }
    /// Earlier writes with an unknown key can supply another spelling of
    /// the same dictionary entry, but cannot change its final value.
    pub fn opaque_spellings(&self) -> &[Origin<'a>] {
        &self.opaque[..self.opaque_count]
    }
    fn matches(&self, scenario: &Scenario<'_>, name: &str) -> Match {
        let key = self.spellings()[0].name;
        if !key.eq_ignore_ascii_case(name) {
            return Match::No;
        }
        let opaque = !self.opaque_spellings().is_empty();
        let mut some = opaque;
        let mut all = !opaque
            || scenario.runner.os == Some(Os::Windows)
            || !key.bytes().any(|b| b.is_ascii_alphabetic());
        for key in self.spellings() {
            let matched = scenario.matches_name(key.name, name);
            some |= matched != Match::No;
            all &= matched == Match::Yes;
        }
        if all {
            Match::Yes
        } else if some {
            Match::Maybe
        } else {
            Match::No
        }
    }
}

#[derive(Clone, Debug)]
pub enum Origin<'a> {
    Workflow(&'a Workflow, &'a Located<Entry>),
    Job(&'a Job, &'a Located<Entry>),
    Step(OperationId, &'a Located<Entry>),
    StepMapping(OperationId, &'a Expression),
    Deferred(DeferredBinding<'a>),
    Container(&'a Container, &'a Located<Entry>),
    Write(Applied<'a>),
    Unobserved(Site<'a>),
    Computed(DeclarationOwner, &'a Expression),
    Runtime(Runtime),
    Supplied(&'a RuntimeVariable),
    Action(OperationId, &'a Action, &'a Located<Entry>),
    Input(OperationId, &'a Located<Entry>),
    InputExpression(OperationId, &'a Expression),
    InputDefault(OperationId, &'a Input<ActionInput>),
}

impl<'a> Origin<'a> {
    pub fn operation(&self) -> Option<OperationId> {
        match self {
            Self::Action(id, ..)
            | Self::Input(id, _)
            | Self::InputDefault(id, _)
            | Self::Step(id, _)
            | Self::StepMapping(id, _)
            | Self::InputExpression(id, _) => Some(id.clone()),
            Self::Deferred(binding) => Some(binding.value.producer.id()),
            Self::Write(effect) => Some(effect.producer.id()),
            Self::Unobserved(site) => Some(site.id()),
            Self::Workflow(..)
            | Self::Job(..)
            | Self::Container(..)
            | Self::Computed(..)
            | Self::Runtime(_)
            | Self::Supplied(_) => None,
        }
    }

    pub fn span(&self) -> Option<&'a Span> {
        match self {
            Self::Workflow(_, entry)
            | Self::Job(_, entry)
            | Self::Step(_, entry)
            | Self::Container(_, entry) => Some(&entry.span),
            Self::Deferred(binding) => Some(&binding.value.change.operation.span),
            Self::StepMapping(_, expr) | Self::InputExpression(_, expr) => Some(expr.source()),
            Self::Write(effect) => Some(&effect.change.operation.span),
            Self::Unobserved(site) => Some(&site.step.span),
            Self::Computed(_, expr) => Some(expr.source()),
            Self::Runtime(_) => None,
            Self::Supplied(v) => v.source.as_ref(),
            Self::Input(_, entry) | Self::Action(_, _, entry) => Some(&entry.span),
            Self::InputDefault(_, input) => Some(&input.id.span),
        }
    }
}

/// Runtime contributions exist in the process even if YAML has no env map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runtime {
    Actions,
    Runner,
    Event,
    Debug,
    OperatingSystem,
    Image,
    Container,
    Configuration,
    File(RunnerFile),
    Endpoint(Credential),
}

/// An observed or possible export. Store image and OS variables in the
/// relevant namespace, and context or endpoint exports in the job attempt.
#[derive(Debug)]
pub struct RuntimeVariable {
    pub name: String,
    pub value: Option<String>,
    pub provider: Runtime,
    pub source: Option<Span>,
    pub when: Option<Predicate>,
}
impl RuntimeVariable {
    pub fn new(name: impl Into<String>, provider: Runtime) -> Self {
        Self {
            name: name.into(),
            provider,
            value: None,
            source: None,
            when: None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EnvValue<'a> {
    Declared(&'a Value),
    Runtime(&'a str),
    Default(&'a Text),
    Credential(Credential),
    Unknown,
}

/// A named candidate or a source of additional names. Unknown names can
/// override earlier candidates. The origin retains the expression or write.
#[derive(Clone, Debug)]
pub struct Contribution<'a> {
    pub name: Option<Cow<'a, str>>,
    pub value: EnvValue<'a>,
    pub origin: Origin<'a>,
    pub applies: Match,
}

impl<'a> Contribution<'a> {
    fn from_entry(entry: &'a Entry, origin: Origin<'a>, applies: Match) -> Self {
        let name = match entry {
            Entry::Set { name, .. } => Some(Cow::Borrowed(name.as_str())),
            Entry::Computed { .. } | Entry::Insert(_) | Entry::InsertMapping(_) => None,
        };
        let value = entry.value().map_or(EnvValue::Unknown, EnvValue::Declared);
        Self {
            name,
            value,
            origin,
            applies,
        }
    }
}

/// Contributions to a single operation in one phase. [Environment::get] retains possible
/// overrides and the declarations they can shadow.
#[derive(Debug)]
pub struct Environment<'a> {
    scenario: &'a Scenario<'a>,
    layers: Vec<Contribution<'a>>,
    // Each unnamed deferred layer shares its dictionary's last definite writes.
    opaque_layers: BTreeMap<usize, Arc<BTreeMap<String, usize>>>,
}

/// All contributions relevant to one requested spelling. A possible override may coexist with
/// a guaranteed fallback.
#[derive(Debug)]
pub struct Variable<'a> {
    pub name: String,
    /// Highest precedence first, ending at the first unconditional binding.
    pub candidates: Vec<Contribution<'a>>,
    /// Older entries behind a definite binding. Their origins remain inspectable.
    pub shadowed: Vec<Contribution<'a>>,
}

impl Variable<'_> {
    pub fn always_set(&self) -> bool {
        self.candidates
            .iter()
            .any(|candidate| candidate.applies == Match::Yes)
    }
}

impl<'a> Environment<'a> {
    /// All sources in application order, including shadowed declarations.
    pub fn layers(&self) -> &[Contribution<'a>] {
        &self.layers
    }
    pub fn additional_sources(&self) -> impl Iterator<Item = &Contribution<'a>> {
        self.layers.iter().filter(|c| c.name.is_none())
    }

    pub fn variables(&self) -> impl Iterator<Item = Variable<'a>> + '_ {
        let mut names = Vec::new();
        self.layers.iter().rev().filter_map(move |entry| {
            let name = entry.name.as_deref()?;
            if names
                .iter()
                .any(|&seen| self.scenario.matches_name(seen, name) == Match::Yes)
            {
                return None;
            }
            names.push(name);
            Some(self.get(name))
        })
    }

    pub fn get(&self, name: &str) -> Variable<'a> {
        let mut candidates: Vec<Contribution<'a>> = Vec::new();
        let mut deferred = BTreeMap::<ValueAt, usize>::new();
        let mut shadowed = vec![];
        let mut hidden = false;
        for (index, entry) in self.layers.iter().enumerate().rev() {
            if name.eq_ignore_ascii_case("NODE_OPTIONS")
                && matches!(
                    &entry.origin,
                    Origin::Unobserved(_) | Origin::Write(_) | Origin::Deferred(_)
                )
            {
                continue;
            }
            let mut selected = entry.clone();
            let mut superseded = false;
            let matches = match entry.name.as_deref() {
                Some(_) if let Origin::Deferred(binding) = &entry.origin => {
                    superseded = binding.superseded;
                    let alternatives = binding.matches(self.scenario, name);
                    if alternatives == Match::No {
                        continue;
                    }
                    selected.name = binding
                        .spellings()
                        .iter()
                        .find(|k| self.scenario.matches_name(k.name, name) != Match::No)
                        .map(|k| Cow::Borrowed(k.name))
                        .or_else(|| Some(Cow::Owned(name.to_owned())));
                    alternatives
                }
                Some(key) => self.scenario.matches_name(key, name),
                None => {
                    if let Some(keys) = self.opaque_layers.get(&index)
                        && let Some(&known) = keys.get(&name.to_ascii_lowercase())
                        && let Origin::Deferred(binding) = &self.layers[known].origin
                    {
                        if binding.matches(self.scenario, name) == Match::No {
                            continue;
                        }
                        superseded = index < known;
                    }
                    let prefix = match &entry.origin {
                        Origin::Input(..) | Origin::InputExpression(..) => Some("INPUT_"),
                        Origin::Write(e)
                            if matches!(
                                e.change.operation.value,
                                Effect::SaveState(_) | Effect::Legacy(LegacyCommand::SaveState(_))
                            ) =>
                        {
                            Some("STATE_")
                        }
                        Origin::Workflow(..)
                        | Origin::Job(..)
                        | Origin::Step(..)
                        | Origin::StepMapping(..)
                        | Origin::Deferred(..)
                        | Origin::Container(..)
                        | Origin::Write(_)
                        | Origin::Unobserved(_)
                        | Origin::Computed(..)
                        | Origin::Runtime(_)
                        | Origin::Supplied(_)
                        | Origin::Action(..)
                        | Origin::InputDefault(..) => None,
                    };
                    if let Some(prefix) = prefix
                        && name
                            .get(..prefix.len())
                            .is_none_or(|key| self.scenario.matches_name(key, prefix) == Match::No)
                    {
                        continue;
                    }
                    Match::Maybe
                }
            };
            let applies = entry.applies.and(matches);
            if applies == Match::No {
                continue;
            }
            if hidden || superseded {
                shadowed.push(Contribution {
                    applies,
                    ..selected
                });
                continue;
            }
            if let Origin::Deferred(binding) = &entry.origin {
                let key = binding.value.value_id();
                if let Some(&prior) = deferred.get(&key) {
                    if (binding.guaranteed_fallback && matches == Match::Yes)
                        || applies == Match::Yes
                    {
                        // A conditional intervening write can override this
                        // value. Keep the guaranteed fallback last.
                        let mut fallback = candidates.remove(prior);
                        fallback.applies = Match::Yes;
                        candidates.push(fallback);
                        hidden = true;
                    }
                    continue;
                }
                deferred.insert(key, candidates.len());
            }
            candidates.push(Contribution {
                applies,
                ..selected
            });
            if applies == Match::Yes {
                hidden = true;
            }
        }
        Variable {
            name: name.into(),
            candidates,
            shadowed,
        }
    }

    fn computed(&mut self, owner: DeclarationOwner, expr: &'a Expression) {
        self.layers.push(Contribution {
            name: None,
            value: EnvValue::Unknown,
            origin: Origin::Computed(owner, expr),
            applies: Match::Maybe,
        });
    }
    fn extend(
        &mut self,
        mapping: &'a Option<Setting<Mapping>>,
        owner: DeclarationOwner,
        source: impl Fn(&'a Located<Entry>) -> Origin<'a>,
    ) {
        match mapping {
            Some(Setting::Expression(expr)) => self.computed(owner, expr),
            Some(Setting::Literal(map)) => self
                .layers
                .extend(entries(map).map(|entry| {
                    Contribution::from_entry(&entry.value, source(entry), Match::Yes)
                })),
            None => {}
        }
    }

    fn runtime(
        &mut self,
        name: &'static str,
        value: Option<&'a str>,
        origin: Runtime,
        applies: Match,
    ) {
        if applies == Match::No {
            return;
        }
        self.layers.push(Contribution {
            name: Some(Cow::Borrowed(name)),
            value: value.map_or(EnvValue::Unknown, EnvValue::Runtime),
            origin: Origin::Runtime(origin),
            applies,
        });
    }
}

/// Bindings available when evaluating this step's own env mapping, when
/// evaluating its later fields, or inside the launched process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    BeforeStepEnv,
    Expression,
    Process,
}

impl<'a> AtStep<'a> {
    pub fn environment(&self, phase: Phase) -> Environment<'a> {
        let execution = self.execution();
        let scenario = execution.scenario();
        let mut env = Environment {
            scenario,
            layers: vec![],
            opaque_layers: BTreeMap::new(),
        };
        if phase == Phase::Process {
            if self.step().options().is_none() || self.site().composite().is_some() {
                return env;
            }
            let process = self.process();
            env.runtime("CI", Some("true"), Runtime::Actions, Match::Yes);
            let start = env.layers.len();
            let uncertain = matches!(process.host, ProcessHost::Undetermined);
            let candidate = if uncertain {
                self.job_process()
            } else {
                process
            };
            let namespace = if matches!(candidate.host, ProcessHost::Undetermined) {
                scenario.runner.profile.map(|r| &r.namespace)
            } else {
                candidate.namespace()
            };
            if let Some(namespace) = namespace {
                env.supplied(self, &namespace.environment);
            }
            match candidate.host {
                ProcessHost::JobContainer(_) | ProcessHost::Undetermined => {
                    match &execution.body().container {
                        Some(Setting::Literal(container)) => env.extend(
                            &container.env,
                            DeclarationOwner::Job(execution.job().key()),
                            |e| Origin::Container(container, e),
                        ),
                        Some(Setting::Expression(expr)) => {
                            env.computed(DeclarationOwner::Job(execution.job().key()), expr)
                        }
                        None => {}
                    }
                }
                ProcessHost::DockerAction(_) => {
                    if let Some(target) = self.site().action()
                        && let ActionKind::Docker { env: map, .. } = &target.runs
                    {
                        env.layers.extend(entries(map).map(|e| {
                            Contribution::from_entry(
                                &e.value,
                                Origin::Action(self.id(), target, e),
                                Match::Yes,
                            )
                        }));
                    }
                }
                ProcessHost::Runner => {}
            }
            if uncertain {
                for layer in &mut env.layers[start..] {
                    layer.applies = layer.applies.and(Match::Maybe);
                }
            }
        }
        env.extend(
            &execution.workflow().env,
            DeclarationOwner::Workflow(execution.workflow().key()),
            |e| Origin::Workflow(execution.workflow(), e),
        );
        env.extend(
            &execution.body().env,
            DeclarationOwner::Job(execution.job().key()),
            |e| Origin::Job(execution.job(), e),
        );
        let mut released = BTreeSet::new();
        let mut start = env.layers.len();
        for (site, applies, dictionary) in self.prior_publications() {
            if applies != Match::No
                && execution
                    .facts()
                    .stage_effects(site.step, site.stage)
                    .is_none()
                && site.step.options().is_some()
                && site.composite().is_none()
            {
                env.layers.push(Contribution {
                    name: None,
                    value: EnvValue::Unknown,
                    origin: Origin::Unobserved(site.clone()),
                    applies,
                });
            }
            for effect in self.changes(site, applies) {
                let applies = effect.applies;
                let change = effect.change;
                let origin = Origin::Write(effect);
                if let Effect::Environment(entry)
                | Effect::Legacy(LegacyCommand::SetEnv { entry, .. }) = &change.operation.value
                {
                    let contribution = Contribution::from_entry(entry, origin, applies);
                    if let Some(name) = contribution.name.as_deref()
                        && name.eq_ignore_ascii_case("NODE_OPTIONS")
                    {
                        continue;
                    }
                    env.layers.push(contribution);
                } else if matches!(change.operation.value, Effect::UnknownEnvironment) {
                    env.layers.push(Contribution {
                        name: None,
                        value: EnvValue::Unknown,
                        origin,
                        applies,
                    });
                }
            }
            if let Some(publication) = dictionary {
                if !publication.last {
                    continue;
                }
                // First fold each dictionary using the writes' own conditions.
                // A computed target qualifies the publication as a whole.
                let first = released.insert(publication.owner);
                env.bind_deferred(start..env.layers.len());
                for layer in &mut env.layers[start..] {
                    if let Origin::Deferred(binding) = &mut layer.origin {
                        binding.guaranteed_fallback =
                            first && publication.joined && layer.applies == Match::Yes;
                    }
                    layer.applies = layer.applies.and(publication.certainty);
                }
            }
            start = env.layers.len();
        }
        let mut operation = OperationId {
            job: self.site().job,
            stage: Stage::Main,
            step: self.step().key(),
            callers: Vec::new(),
        };
        for step in self.site().callers.iter().copied() {
            operation.step = step.key();
            env.step_mapping(step, &operation);
            operation.callers.push(step.key());
        }
        if phase != Phase::BeforeStepEnv {
            env.step_mapping(self.step(), &self.id());
        }
        if phase == Phase::Process {
            env.exports(self);
        }
        env
    }
}

impl<'a> Environment<'a> {
    fn step_mapping(&mut self, step: &'a Step, operation: &OperationId) {
        let Some(mapping) = step.options().and_then(|o| o.env.as_ref()) else {
            return;
        };
        match mapping {
            Setting::Literal(map) => self.layers.extend(entries(map).map(|entry| {
                Contribution::from_entry(
                    &entry.value,
                    Origin::Step(operation.clone(), entry),
                    Match::Yes,
                )
            })),
            Setting::Expression(expr) => self.layers.push(Contribution {
                name: None,
                value: EnvValue::Unknown,
                origin: Origin::StepMapping(operation.clone(), expr),
                applies: Match::Maybe,
            }),
        }
    }

    fn bind_deferred(&mut self, writes: std::ops::Range<usize>) {
        let mut keys = BTreeMap::<_, Vec<usize>>::new();
        let mut unnamed = Vec::new();
        let mut definite = BTreeMap::new();
        for i in writes {
            let layer = &self.layers[i];
            if let Some(name) = &layer.name {
                let key = name.to_ascii_lowercase();
                if layer.applies == Match::Yes {
                    definite.insert(key.clone(), i);
                }
                keys.entry(key).or_default().push(i);
            } else {
                unnamed.push(i);
            }
        }
        let definite = Arc::new(definite);
        let opaque: Arc<[_]> = unnamed
            .iter()
            .map(|&i| {
                self.opaque_layers.insert(i, definite.clone());
                self.layers[i].origin.clone()
            })
            .collect();
        for indices in keys.values() {
            self.bind_deferred_key(indices, &unnamed, &opaque);
        }
    }

    fn bind_deferred_key(
        &mut self,
        writes: &[usize],
        unnamed: &[usize],
        opaque: &Arc<[Origin<'a>]>,
    ) {
        // One shared sequence per key. A definite write stops the search for
        // the first spelling, but may itself be replaced by a later write.
        let mut alternatives = vec![];
        for &i in writes {
            let layer = &self.layers[i];
            let (Origin::Write(write), Some(Cow::Borrowed(name))) = (&layer.origin, &layer.name)
            else {
                unreachable!()
            };
            alternatives.push(DeferredKey {
                name,
                first: write.clone(),
            });
            if layer.applies == Match::Yes {
                break;
            }
        }
        let spellings: Arc<[_]> = alternatives.into();
        let mut superseded = false;
        for (index, &i) in writes.iter().enumerate().rev() {
            let layer = &mut self.layers[i];
            let Origin::Write(write) = &layer.origin else {
                unreachable!()
            };
            let count = (index + 1).min(spellings.len());
            layer.name = Some(Cow::Borrowed(spellings[count - 1].name));
            layer.origin = Origin::Deferred(DeferredBinding {
                value: write.clone(),
                spellings: spellings.clone(),
                count,
                opaque: opaque.clone(),
                opaque_count: unnamed.partition_point(|&j| j < writes[count - 1]),
                superseded,
                guaranteed_fallback: false,
            });
            superseded |= layer.applies == Match::Yes;
        }
    }

    fn supplied(&mut self, step: &AtStep<'a>, variables: &'a [RuntimeVariable]) {
        for v in variables {
            let applies = v
                .when
                .as_ref()
                .map_or(Match::Yes, |p| self.scenario.matches_at(p, step.site()));
            if applies != Match::No {
                self.layers.push(Contribution {
                    name: Some(Cow::Borrowed(&v.name)),
                    value: v
                        .value
                        .as_deref()
                        .map_or(EnvValue::Unknown, EnvValue::Runtime),
                    origin: Origin::Supplied(v),
                    applies,
                });
            }
        }
    }

    fn inputs(
        &mut self,
        step: &AtStep<'a>,
        inputs: &'a Setting<Mapping>,
        defaults: &'a [Input<ActionInput>],
    ) {
        let exported =
            |key: &str| Cow::Owned(format!("INPUT_{}", key.replace(' ', "_").to_uppercase()));
        for input in defaults {
            let name = &input.id.value;
            if inputs
                .literal()
                .and_then(|map| binding(map, name))
                .is_none()
            {
                self.layers.push(Contribution {
                    name: Some(exported(name)),
                    origin: Origin::InputDefault(step.id(), input),
                    value: input
                        .kind
                        .default
                        .as_ref()
                        .map_or(EnvValue::Runtime(""), |v| EnvValue::Default(&v.value)),
                    applies: Match::Yes,
                });
            }
        }
        if let Setting::Expression(expr) = inputs {
            self.layers.push(Contribution {
                name: None,
                value: EnvValue::Unknown,
                origin: Origin::InputExpression(step.id(), expr),
                applies: Match::Maybe,
            });
        }
        for input in inputs.literal().into_iter().flat_map(entries) {
            let mut variable =
                Contribution::from_entry(&input.value, Origin::Input(step.id(), input), Match::Yes);
            variable.name = variable.name.as_deref().map(exported);
            self.layers.push(variable);
        }
    }

    fn action_endpoints(&mut self, step: &AtStep<'a>) {
        let applies = step.credentials().actions_runtime.present();
        if applies == Match::No {
            return;
        }
        self.runtime(
            "ACTIONS_RUNTIME_URL",
            None,
            Runtime::Endpoint(Credential::ActionsRuntime),
            applies,
        );
        self.layers.push(Contribution {
            name: Some(Cow::Borrowed("ACTIONS_RUNTIME_TOKEN")),
            value: EnvValue::Credential(Credential::ActionsRuntime),
            origin: Origin::Runtime(Runtime::Endpoint(Credential::ActionsRuntime)),
            applies,
        });
    }

    fn exports(&mut self, step: &AtStep<'a>) {
        let runner = self.scenario.runner;
        for effect in step.previous_effects() {
            if let Effect::SaveState(entry) | Effect::Legacy(LegacyCommand::SaveState(entry)) =
                &effect.change.operation.value
            {
                let mut variable =
                    Contribution::from_entry(entry, Origin::Write(effect.clone()), effect.applies);
                variable.name = variable
                    .name
                    .as_deref()
                    .map(|s| Cow::Owned(format!("STATE_{s}")));
                self.layers.push(variable);
            }
        }
        match &step.step().kind {
            StepKind::Docker { inputs, .. } => {
                self.inputs(step, inputs, &[]);
                self.action_endpoints(step);
            }
            StepKind::Uses { action, .. } => {
                let target = step.site().action();
                if matches!(step.process().host, ProcessHost::DockerAction(_))
                    || matches!(target.map(|a| &a.runs), Some(ActionKind::JavaScript { .. }))
                {
                    self.inputs(step, &action.inputs, target.map_or(&[], |a| &a.inputs));
                    self.action_endpoints(step);
                }
                if let ActionRef::Repository(reference) = &action.uses.value {
                    let revision = match &reference.revision {
                        RevisionRequest::Named(name) => Some(name.as_str()),
                        RevisionRequest::Pinned(commit) => Some(commit.0.as_str()),
                        RevisionRequest::DefaultBranch => None,
                    };
                    self.runtime("GITHUB_ACTION_REF", revision, Runtime::Actions, Match::Yes);
                    self.runtime(
                        "GITHUB_ACTION_REPOSITORY",
                        None,
                        Runtime::Actions,
                        Match::Yes,
                    );
                }
            }
            StepKind::Run { .. }
            | StepKind::Parallel(_)
            | StepKind::Wait(_)
            | StepKind::WaitAll(_)
            | StepKind::Cancel(_)
            | StepKind::Invalid(_) => {}
        }
        if !step.site().callers.is_empty() {
            self.runtime("GITHUB_ACTION_PATH", None, Runtime::Actions, Match::Yes);
        }
        self.runtime("GITHUB_ACTIONS", Some("true"), Runtime::Actions, Match::Yes);
        self.runtime(
            "GITHUB_WORKSPACE",
            step.process().workspace(),
            Runtime::Actions,
            Match::Yes,
        );
        self.runtime(
            "GITHUB_JOB",
            Some(&step.execution().job().id.value),
            Runtime::Actions,
            Match::Yes,
        );
        self.runtime(
            "RUNNER_OS",
            runner.os.map(Os::runner_name),
            Runtime::Runner,
            Match::Yes,
        );
        self.runtime(
            "RUNNER_ARCH",
            runner.arch.map(Architecture::runner_name),
            Runtime::Runner,
            Match::Yes,
        );
        self.runtime("RUNNER_NAME", None, Runtime::Runner, Match::Yes);
        let host = matches!(step.process().host, ProcessHost::Runner)
            .then_some(runner.profile)
            .flatten();
        self.runtime(
            "RUNNER_TOOL_CACHE",
            host.and_then(|p| p.tool_cache.as_deref()),
            Runtime::Runner,
            Match::Yes,
        );
        self.runtime(
            "RUNNER_TEMP",
            host.and_then(|p| p.temp.as_deref()),
            Runtime::Runner,
            Match::Yes,
        );
        self.runtime(
            "RUNNER_DEBUG",
            Some("1"),
            Runtime::Debug,
            self.scenario.debug.into(),
        );
        if let Some(hosting) = runner.hosting {
            self.runtime(
                "RUNNER_ENVIRONMENT",
                Some(match hosting {
                    Hosting::GitHub => "github-hosted",
                    Hosting::SelfHosted => "self-hosted",
                }),
                Runtime::Runner,
                Match::Maybe,
            );
        }
        if let Some(event) = self.scenario.event {
            self.runtime(
                "GITHUB_EVENT_NAME",
                Some(event.kind.name()),
                Runtime::Event,
                Match::Yes,
            );
            if let Some(actor) = event.actor {
                self.runtime("GITHUB_ACTOR", Some(actor), Runtime::Event, Match::Yes);
            }
            if let Some(commit) = event.commit {
                self.runtime("GITHUB_SHA", Some(&commit.0), Runtime::Event, Match::Yes);
            }
            if let Some(git_ref) = &event.git_ref {
                self.runtime("GITHUB_REF", None, Runtime::Event, Match::Yes);
                if let GitRef::Branch(name) | GitRef::Tag(name) = git_ref {
                    self.runtime("GITHUB_REF_NAME", Some(name), Runtime::Event, Match::Yes);
                }
            }
            if matches!(
                event.kind,
                EventKind::PullRequest | EventKind::PullRequestTarget
            ) {
                self.runtime("GITHUB_HEAD_REF", None, Runtime::Event, Match::Yes);
                self.runtime("GITHUB_BASE_REF", None, Runtime::Event, Match::Yes);
            }
        }
        for (name, file) in [
            ("GITHUB_ENV", RunnerFile::Environment),
            ("GITHUB_PATH", RunnerFile::Path),
            ("GITHUB_OUTPUT", RunnerFile::Output),
            ("GITHUB_STATE", RunnerFile::State),
            ("GITHUB_STEP_SUMMARY", RunnerFile::StepSummary),
            ("GITHUB_ARTIFACTS", RunnerFile::Artifacts),
            ("GITHUB_ARTIFACTS_LIST", RunnerFile::ArtifactsList),
        ] {
            let present = if matches!(file, RunnerFile::Artifacts | RunnerFile::ArtifactsList) {
                step.artifact_files()
            } else {
                Match::Yes
            };
            self.runtime(name, None, Runtime::File(file), present);
        }
        let oidc = step.credentials().oidc.present();
        if oidc != Match::No {
            self.runtime(
                "ACTIONS_ID_TOKEN_REQUEST_URL",
                None,
                Runtime::Endpoint(Credential::OidcRequest),
                oidc,
            );
            self.layers.push(Contribution {
                name: Some(Cow::Borrowed("ACTIONS_ID_TOKEN_REQUEST_TOKEN")),
                value: EnvValue::Credential(Credential::OidcRequest),
                origin: Origin::Runtime(Runtime::Endpoint(Credential::OidcRequest)),
                applies: oidc,
            });
        }
        self.supplied(step, &step.execution().instance().attempt().runtime);
    }
}
